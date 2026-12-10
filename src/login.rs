use crate::cli::OutputFormat;
use crate::device_auth::{DeviceAuthApiClient, PollOutcome};
use crate::exit_code::ExitCode;
use crate::session::{SessionStore, SessionStoreError, StoredSession};
use crate::terminal::Terminal;
use std::thread;
use std::time::{Duration, Instant};

/// How often `barrel login` checks whether the browser approval has
/// resolved, and how long it waits before giving up and asking the
/// developer to run the command again.
const POLL_INTERVAL: Duration = Duration::from_secs(3);
const POLL_TIMEOUT: Duration = Duration::from_secs(10 * 60);

/// Overridable the same way `BARREL_API_BASE_URL` overrides the API host --
/// the start response carries no ready-made verification URL, so the CLI
/// builds one itself from the console's own device-approval route.
const DEFAULT_CONSOLE_BASE_URL: &str = "https://console.barrel.codes";

fn verification_url(user_code: &str) -> String {
    let base = std::env::var("BARREL_CONSOLE_BASE_URL")
        .unwrap_or_else(|_| DEFAULT_CONSOLE_BASE_URL.to_string());
    format!("{}/device?code={user_code}", base.trim_end_matches('/'))
}

#[derive(Debug, thiserror::Error)]
pub enum LoginError {
    #[error(transparent)]
    Api(#[from] crate::device_auth::DeviceAuthApiError),
    #[error("sign-in was denied in the browser")]
    Denied,
    #[error("sign-in code expired before it was approved -- run `barrel login` again")]
    Expired,
    #[error("timed out waiting for browser approval -- run `barrel login` again")]
    TimedOut,
    #[error("failed to store the session locally: {0}")]
    Store(#[from] SessionStoreError),
}

impl LoginError {
    pub(crate) const fn exit_code(&self) -> ExitCode {
        match self {
            Self::Api(_) => ExitCode::ApiNetwork,
            Self::Denied | Self::Expired | Self::TimedOut | Self::Store(_) => ExitCode::Generic,
        }
    }
}

pub fn run(
    api: &dyn DeviceAuthApiClient,
    store: &dyn SessionStore,
    terminal: Terminal,
    output: OutputFormat,
) -> Result<(), LoginError> {
    let authorization = api.start()?;
    let url = verification_url(&authorization.user_code);

    terminal.introduction("Sign in", "Waiting for browser approval");
    if terminal.interactive() {
        open_browser(&url);
        terminal.note(&format!("Opened {url} in your browser.\n"));
    } else {
        eprintln!("Open {url} to finish signing in.");
    }

    let stored = terminal.task("Waiting for approval", || {
        poll_until_resolved(api, &authorization.id)
    })?;

    store.store(&stored.encode())?;

    match output {
        OutputFormat::Json => {
            println!(r#"{{"signedIn":true}}"#);
        }
        OutputFormat::Text => {
            println!("\nSigned in. `barrel release publish` will use this session automatically.");
        }
    }

    Ok(())
}

pub fn logout(
    api: &dyn DeviceAuthApiClient,
    store: &dyn SessionStore,
    output: OutputFormat,
) -> Result<(), LoginError> {
    let raw = store.load();
    let stored = raw.as_deref().and_then(StoredSession::decode);
    let revoke_error = stored
        .as_ref()
        .and_then(|session| api.revoke(&session.id, &session.key).err());

    store.clear()?;

    if let Some(err) = &revoke_error {
        eprintln!("warning: could not reach Barrel to revoke the session remotely: {err}");
    }

    let revoked_remotely = stored.is_some() && revoke_error.is_none();
    match output {
        OutputFormat::Json => {
            println!(r#"{{"signedOut":true,"revokedRemotely":{revoked_remotely}}}"#);
        }
        OutputFormat::Text => {
            if raw.is_none() {
                println!("Not signed in -- nothing to do.");
            } else {
                println!("Signed out.");
            }
        }
    }

    Ok(())
}

fn poll_until_resolved(
    api: &dyn DeviceAuthApiClient,
    device_authorization_id: &str,
) -> Result<StoredSession, LoginError> {
    let deadline = Instant::now() + POLL_TIMEOUT;
    loop {
        match api.poll(device_authorization_id)? {
            PollOutcome::Complete { session_id, key } => {
                return Ok(StoredSession {
                    id: session_id,
                    key,
                });
            }
            PollOutcome::Denied => return Err(LoginError::Denied),
            PollOutcome::Expired => return Err(LoginError::Expired),
            PollOutcome::Pending => {
                if Instant::now() >= deadline {
                    return Err(LoginError::TimedOut);
                }
                thread::sleep(POLL_INTERVAL);
            }
        }
    }
}

/// No portable stdlib way to open a URL -- shells out to each platform's own
/// opener rather than adding a crate for something this narrow. A failure
/// here is never fatal: the verification URI is always printed too.
fn open_browser(url: &str) {
    #[cfg(target_os = "macos")]
    let result = std::process::Command::new("open").arg(url).status();
    #[cfg(target_os = "windows")]
    let result = std::process::Command::new("cmd")
        .args(["/c", "start", "", url])
        .status();
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let result = std::process::Command::new("xdg-open").arg(url).status();

    let _ = result;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::device_auth::DeviceAuthorization;
    use crate::device_auth::fake::FakeDeviceAuthApiClient;
    use crate::session::fake::FakeSessionStore;
    use crate::terminal;

    fn test_terminal(output: OutputFormat) -> Terminal {
        terminal::Terminal::detect(terminal::Options {
            output,
            no_color: true,
            no_motion: true,
        })
    }

    #[test]
    fn run_stores_the_session_once_the_poll_reports_complete() {
        let api = FakeDeviceAuthApiClient {
            poll_sequence: vec![
                PollOutcome::Pending,
                PollOutcome::Complete {
                    session_id: "sess_abc".to_string(),
                    key: "brl_session_abc".to_string(),
                },
            ]
            .into(),
            ..Default::default()
        };
        let store = FakeSessionStore::default();

        run(
            &api,
            &store,
            test_terminal(OutputFormat::Json),
            OutputFormat::Json,
        )
        .unwrap();

        assert_eq!(
            store.load().as_deref().and_then(StoredSession::decode),
            Some(StoredSession {
                id: "sess_abc".to_string(),
                key: "brl_session_abc".to_string(),
            })
        );
    }

    #[test]
    fn run_fails_without_storing_anything_when_the_browser_denies() {
        let api = FakeDeviceAuthApiClient {
            poll_sequence: vec![PollOutcome::Denied].into(),
            ..Default::default()
        };
        let store = FakeSessionStore::default();

        let result = run(
            &api,
            &store,
            test_terminal(OutputFormat::Text),
            OutputFormat::Text,
        );

        assert!(matches!(result, Err(LoginError::Denied)));
        assert_eq!(store.load(), None);
    }

    #[test]
    fn run_fails_when_the_code_expires_before_approval() {
        let api = FakeDeviceAuthApiClient {
            poll_sequence: vec![PollOutcome::Expired].into(),
            ..Default::default()
        };
        let store = FakeSessionStore::default();

        let result = run(
            &api,
            &store,
            test_terminal(OutputFormat::Text),
            OutputFormat::Text,
        );

        assert!(matches!(result, Err(LoginError::Expired)));
    }

    #[test]
    fn run_asks_start_for_a_device_authorization_and_stores_whatever_it_resolves_with() {
        let api = FakeDeviceAuthApiClient {
            start_result: Some(DeviceAuthorization {
                id: "da_1".to_string(),
                user_code: "XYZ".to_string(),
            }),
            poll_sequence: vec![PollOutcome::Complete {
                session_id: "sess_xyz".to_string(),
                key: "brl_session_xyz".to_string(),
            }]
            .into(),
            ..Default::default()
        };
        let store = FakeSessionStore::default();

        run(
            &api,
            &store,
            test_terminal(OutputFormat::Json),
            OutputFormat::Json,
        )
        .unwrap();

        assert_eq!(
            store.load().as_deref().and_then(StoredSession::decode),
            Some(StoredSession {
                id: "sess_xyz".to_string(),
                key: "brl_session_xyz".to_string(),
            })
        );
    }

    #[test]
    fn logout_clears_the_local_session_even_when_remote_revoke_fails() {
        let api = FakeDeviceAuthApiClient {
            revoke_fails: true,
            ..Default::default()
        };
        let store = FakeSessionStore::default();
        store
            .store(
                &StoredSession {
                    id: "sess_to_revoke".to_string(),
                    key: "brl_session_to_revoke".to_string(),
                }
                .encode(),
            )
            .unwrap();

        logout(&api, &store, OutputFormat::Text).unwrap();

        assert_eq!(store.load(), None);
        assert_eq!(
            api.revoked_with.borrow().as_slice(),
            [(
                "sess_to_revoke".to_string(),
                "brl_session_to_revoke".to_string()
            )]
        );
    }

    #[test]
    fn logout_with_no_stored_session_never_calls_revoke() {
        let api = FakeDeviceAuthApiClient::default();
        let store = FakeSessionStore::default();

        logout(&api, &store, OutputFormat::Text).unwrap();

        assert!(api.revoked_with.borrow().is_empty());
    }
}
