use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

const SERVICE: &str = "barrel-cli";
const ACCOUNT: &str = "session-token";
const KEYRING_TIMEOUT: Duration = Duration::from_secs(3);

/// Stores the revocable session id and bearer together as opaque JSON.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct StoredSession {
    pub id: String,
    pub key: String,
}

impl StoredSession {
    #[must_use]
    pub fn encode(&self) -> String {
        serde_json::to_string(self).expect("StoredSession always serializes")
    }

    #[must_use]
    pub fn decode(raw: &str) -> Option<Self> {
        serde_json::from_str(raw).ok()
    }
}

#[derive(Debug, thiserror::Error)]
pub enum SessionStoreError {
    #[error("could not determine a config directory to store the session in")]
    NoConfigDir,
    #[error("failed to write the session file at {path}: {source}")]
    Write {
        path: String,
        #[source]
        source: std::io::Error,
    },
}

/// Where `barrel login`'s session token lives between invocations. A trait
/// (not three free functions) so `login.rs`'s tests can inject an in-memory
/// fake instead of touching the real OS keychain or `~/.config/barrel`.
pub trait SessionStore {
    fn store(&self, token: &str) -> Result<(), SessionStoreError>;
    fn load(&self) -> Option<String>;
    fn clear(&self) -> Result<(), SessionStoreError>;
}

pub struct KeychainSessionStore;

impl SessionStore for KeychainSessionStore {
    /// An existing fallback file is authoritative, including an empty logout marker.
    /// Keychain timeouts cannot later replace the selected file-backed identity.
    fn store(&self, token: &str) -> Result<(), SessionStoreError> {
        if let Some(path) = session_file_override() {
            return write_fallback_file_at(&path, token);
        }

        store_preferred_session(&fallback_path()?, token, keyring_set)
    }

    fn load(&self) -> Option<String> {
        if let Some(path) = session_file_override() {
            return read_fallback_file_at(&path);
        }

        load_preferred_session(&fallback_path().ok()?, keyring_get)
    }

    fn clear(&self) -> Result<(), SessionStoreError> {
        if let Some(path) = session_file_override() {
            return match std::fs::remove_file(&path) {
                Ok(()) => Ok(()),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(source) => Err(SessionStoreError::Write {
                    path: path.display().to_string(),
                    source,
                }),
            };
        }

        // Persist local sign-out before touching a keychain that can time out.
        write_fallback_file_at(&fallback_path()?, "")?;
        let _ = keyring_delete();
        Ok(())
    }
}

fn store_preferred_session(
    path: &Path,
    token: &str,
    set_keychain: impl FnOnce(&str) -> bool,
) -> Result<(), SessionStoreError> {
    let has_file = path
        .try_exists()
        .map_err(|source| SessionStoreError::Write {
            path: path.display().to_string(),
            source,
        })?;

    if has_file || !set_keychain(token) {
        return write_fallback_file_at(path, token);
    }

    Ok(())
}

fn load_preferred_session(
    path: &Path,
    get_keychain: impl FnOnce() -> Option<String>,
) -> Option<String> {
    match std::fs::read_to_string(path) {
        Ok(content) => {
            let token = content.trim();
            (!token.is_empty()).then(|| token.to_owned())
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => get_keychain(),
        Err(_) => None,
    }
}

fn session_file_override() -> Option<PathBuf> {
    std::env::var_os("BARREL_SESSION_FILE").map(PathBuf::from)
}

/// Keychain access can hang indefinitely waiting on a secret-service prompt
/// that will never appear -- bound it in a thread rather than letting
/// `barrel login`/`release publish` hang forever on a headless machine.
fn with_timeout<T: Send + 'static>(operation: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = sender.send(operation());
    });
    receiver.recv_timeout(KEYRING_TIMEOUT).ok()
}

fn entry() -> Result<keyring::Entry, keyring::Error> {
    keyring::Entry::new(SERVICE, ACCOUNT)
}

fn keyring_set(token: &str) -> bool {
    let token = token.to_owned();
    with_timeout(move || entry().and_then(|entry| entry.set_password(&token)))
        .is_some_and(|result| result.is_ok())
}

fn keyring_get() -> Option<String> {
    with_timeout(|| entry().and_then(|entry| entry.get_password())).and_then(Result::ok)
}

fn keyring_delete() -> Option<()> {
    with_timeout(|| entry().and_then(|entry| entry.delete_credential())).and_then(Result::ok)
}

fn fallback_path() -> Result<PathBuf, SessionStoreError> {
    let base = std::env::var_os("APPDATA")
        .or_else(|| std::env::var_os("XDG_CONFIG_HOME"))
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
        .ok_or(SessionStoreError::NoConfigDir)?;

    Ok(base.join("barrel").join("session"))
}

fn write_fallback_file_at(path: &Path, token: &str) -> Result<(), SessionStoreError> {
    let write = || -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }

        static NEXT_FILE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let sequence = NEXT_FILE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let temporary = path.with_extension(format!("session-{}-{sequence}", std::process::id()));
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);

        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }

        let mut file = options.open(&temporary)?;
        let result = (|| {
            file.write_all(token.as_bytes())?;
            file.sync_all()?;
            drop(file);
            std::fs::rename(&temporary, path)
        })();

        if result.is_err() {
            let _ = std::fs::remove_file(&temporary);
        }

        result
    };

    write().map_err(|source| SessionStoreError::Write {
        path: path.display().to_string(),
        source,
    })
}

/// Read errors (missing file, bad permissions, anything) collapse to `None`
/// -- `load()`'s contract is "is a session usable", not "report storage bugs".
fn read_fallback_file_at(path: &Path) -> Option<String> {
    let content = std::fs::read_to_string(path).ok()?;
    let token = content.trim();
    (!token.is_empty()).then(|| token.to_owned())
}

#[cfg(test)]
pub mod fake {
    use super::{SessionStore, SessionStoreError};
    use std::cell::RefCell;

    #[derive(Default)]
    pub struct FakeSessionStore {
        pub token: RefCell<Option<String>>,
    }

    impl SessionStore for FakeSessionStore {
        fn store(&self, token: &str) -> Result<(), SessionStoreError> {
            *self.token.borrow_mut() = Some(token.to_string());
            Ok(())
        }

        fn load(&self) -> Option<String> {
            self.token.borrow().clone()
        }

        fn clear(&self) -> Result<(), SessionStoreError> {
            *self.token.borrow_mut() = None;
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session_path(dir: &tempfile::TempDir) -> PathBuf {
        dir.path().join("barrel").join("session")
    }

    #[test]
    fn fallback_identity_overrides_an_old_keychain_after_failed_replacement() {
        let dir = tempfile::tempdir().unwrap();
        let path = session_path(&dir);
        store_preferred_session(&path, "new-session", |_| false).unwrap();

        assert_eq!(
            load_preferred_session(&path, || Some("old-session".into())),
            Some("new-session".into())
        );
        store_preferred_session(&path, "newer-session", |_| {
            panic!("fallback remains authoritative")
        })
        .unwrap();
        assert_eq!(
            load_preferred_session(&path, || Some("late-keychain-write".into())),
            Some("newer-session".into())
        );
    }

    #[test]
    fn logout_marker_prevents_a_failed_or_late_keychain_delete_from_reviving_login() {
        let dir = tempfile::tempdir().unwrap();
        let path = session_path(&dir);
        write_fallback_file_at(&path, "").unwrap();

        assert_eq!(
            load_preferred_session(&path, || Some("still-live-session".into())),
            None
        );
    }

    #[test]
    fn fallback_round_trips_a_token_when_nothing_is_stored_yet() {
        let dir = tempfile::tempdir().unwrap();
        let path = session_path(&dir);

        assert!(read_fallback_file_at(&path).is_none());
        write_fallback_file_at(&path, "brl_session_abc").unwrap();
        assert_eq!(
            read_fallback_file_at(&path),
            Some("brl_session_abc".to_string())
        );
    }

    #[test]
    fn fallback_file_is_restricted_to_the_owner_on_unix() {
        let dir = tempfile::tempdir().unwrap();
        let path = session_path(&dir);
        write_fallback_file_at(&path, "brl_session_abc").unwrap();

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
        #[cfg(not(unix))]
        {
            assert!(path.exists());
        }
    }

    #[test]
    fn empty_or_whitespace_only_fallback_file_reads_as_no_token() {
        let dir = tempfile::tempdir().unwrap();
        let path = session_path(&dir);
        write_fallback_file_at(&path, "   \n").unwrap();

        assert!(read_fallback_file_at(&path).is_none());
    }

    #[test]
    fn reading_a_fallback_file_that_was_never_written_is_none_not_an_error() {
        let dir = tempfile::tempdir().unwrap();
        assert!(read_fallback_file_at(&session_path(&dir)).is_none());
    }

    #[test]
    fn stored_session_round_trips_through_encode_and_decode() {
        let stored = StoredSession {
            id: "sess_1".to_string(),
            key: "brl_session_abc".to_string(),
        };

        assert_eq!(StoredSession::decode(&stored.encode()), Some(stored));
    }

    #[test]
    fn decoding_a_legacy_bare_token_is_none_not_an_error() {
        assert_eq!(StoredSession::decode("brl_session_abc"), None);
    }
}
