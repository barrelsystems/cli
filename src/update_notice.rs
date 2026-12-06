use crate::terminal::Terminal;
use semver::Version;
use serde::{Deserialize, Serialize};
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const RELEASES_URL: &str = "https://api.github.com/repos/barrelsystems/cli/releases";
const DOWNLOADS_URL: &str = "https://github.com/barrelsystems/cli/releases";
const CHECK_INTERVAL: u64 = 24 * 60 * 60;
const MAX_RESPONSE_BYTES: u64 = 1024 * 1024;

#[derive(Default, Deserialize, Serialize)]
struct Cache {
    checked_at: u64,
    version: Option<String>,
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
}

pub(crate) struct UpdateNotice {
    cached: Option<Version>,
    refreshed: Option<Receiver<Option<Version>>>,
}

impl UpdateNotice {
    pub(crate) fn start(terminal: Terminal) -> Self {
        let mut notice = Self {
            cached: None,
            refreshed: None,
        };

        if !terminal.interactive() || std::env::var_os("BARREL_NO_UPDATE_CHECK").is_some() {
            return notice;
        }

        let Some(path) = cache_path() else {
            return notice;
        };
        let Ok(current) = Version::parse(env!("CARGO_PKG_VERSION")) else {
            return notice;
        };
        let now = timestamp();
        let cache = File::open(&path)
            .ok()
            .and_then(|file| read_cache(file).ok())
            .unwrap_or_default();
        notice.cached = cached_version(&cache, &current);

        if !due(&cache, now) {
            return notice;
        }

        let (send, receive) = mpsc::channel();
        // The process never joins this optional lookup or waits for it before exiting.
        if std::thread::Builder::new()
            .name("update-notice".into())
            .spawn(move || {
                let _ = send.send(refresh(&path, &current, now, fetch_releases));
            })
            .is_ok()
        {
            notice.refreshed = Some(receive);
        }

        notice
    }

    pub(crate) fn print(self) {
        let latest = self
            .refreshed
            .and_then(|receive| receive.try_recv().ok())
            .unwrap_or(self.cached);

        if let Some(version) = latest {
            let _ = writeln!(
                std::io::stderr().lock(),
                "\n  Barrel {version} is available · {DOWNLOADS_URL}/tag/v{version}"
            );
        }
    }
}

fn cache_path() -> Option<PathBuf> {
    let base = if cfg!(target_os = "windows") {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
    } else {
        std::env::var_os("XDG_CACHE_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".cache")))
    }?;

    Some(base.join("barrel").join("update-check.json"))
}

fn timestamp() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn due(cache: &Cache, now: u64) -> bool {
    cache.checked_at == 0 || now.saturating_sub(cache.checked_at) >= CHECK_INTERVAL
}

fn read_cache(file: File) -> Result<Cache, serde_json::Error> {
    serde_json::from_reader(file.take(4096))
}

fn write_cache(file: &mut File, cache: &Cache) -> Option<()> {
    file.rewind().ok()?;
    file.set_len(0).ok()?;
    serde_json::to_writer(&mut *file, cache).ok()?;
    file.sync_data().ok()
}

fn cached_version(cache: &Cache, current: &Version) -> Option<Version> {
    let version = Version::parse(cache.version.as_deref()?).ok()?;
    eligible(&version, current).then_some(version)
}

fn eligible(candidate: &Version, current: &Version) -> bool {
    candidate.cmp_precedence(current).is_gt()
        && (candidate.pre.is_empty()
            || (!current.pre.is_empty()
                && candidate.pre.as_str().split('.').next()
                    == current.pre.as_str().split('.').next()))
}

fn latest_version(releases: &[Release], current: &Version) -> Option<Version> {
    releases
        .iter()
        .filter(|release| !release.draft)
        .filter_map(|release| {
            let version = Version::parse(release.tag_name.strip_prefix('v')?).ok()?;
            // Honor both GitHub's channel metadata and the version's prerelease identifier.
            if release.prerelease && (current.pre.is_empty() || version.pre.is_empty()) {
                return None;
            }

            eligible(&version, current).then_some(version)
        })
        .max_by(Version::cmp_precedence)
}

fn refresh(
    path: &Path,
    current: &Version,
    now: u64,
    fetch: impl FnOnce(&Version) -> Result<Option<Version>, Box<dyn std::error::Error>>,
) -> Option<Version> {
    std::fs::create_dir_all(path.parent()?).ok()?;
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);

    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }

    let mut file = options.open(path).ok()?;
    // The OS lock bounds parallel invocations and is released even if the process exits.
    file.try_lock().ok()?;
    let mut cache = file
        .try_clone()
        .ok()
        .and_then(|file| read_cache(file).ok())
        .unwrap_or_default();

    if !due(&cache, now) {
        return cached_version(&cache, current);
    }

    // Record attempts before the request, so offline failures and early exit stay bounded.
    cache.checked_at = now;
    write_cache(&mut file, &cache)?;

    if let Ok(version) = fetch(current) {
        cache.version = version.map(|version| version.to_string());
        write_cache(&mut file, &cache)?;
    }

    cached_version(&cache, current)
}

fn fetch_releases(current: &Version) -> Result<Option<Version>, Box<dyn std::error::Error>> {
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_millis(1500))
        .connect_timeout(Duration::from_millis(750))
        .redirect(reqwest::redirect::Policy::none())
        .user_agent(concat!("barrel/", env!("CARGO_PKG_VERSION")))
        .build()?;
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    let mut best = None;

    // Bound release-feed traversal; /latest excludes the beta releases we need to see.
    for page in 1..=3 {
        let remaining = deadline.saturating_duration_since(std::time::Instant::now());

        if remaining.is_zero() {
            break;
        }

        let response = client
            .get(RELEASES_URL)
            .query(&[("per_page", 100), ("page", page)])
            .header(reqwest::header::ACCEPT, "application/vnd.github+json")
            .timeout(remaining)
            .send()?
            .error_for_status()?;
        let releases: Vec<Release> = serde_json::from_reader(response.take(MAX_RESPONSE_BYTES))?;

        if let Some(version) = latest_version(&releases, current)
            && best
                .as_ref()
                .is_none_or(|prior| version.cmp_precedence(prior).is_gt())
        {
            best = Some(version);
        }

        if releases.len() < 100 {
            break;
        }
    }

    Ok(best)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(tag: &str) -> Release {
        Release {
            tag_name: tag.into(),
            draft: false,
            prerelease: tag.contains('-'),
        }
    }

    #[test]
    fn orders_semver_and_separates_release_channels() {
        let releases = vec![
            release("v0.1.0-beta.2"),
            release("v0.1.0-beta.10"),
            release("v0.1.0-alpha.99"),
            release("invalid"),
        ];
        let beta = Version::parse("0.1.0-beta.1").unwrap();
        assert_eq!(
            latest_version(&releases, &beta).unwrap().to_string(),
            "0.1.0-beta.10"
        );
        assert!(latest_version(&releases, &Version::parse("0.0.9").unwrap()).is_none());

        let stable = vec![release("v0.1.0"), release("v0.1.0-beta.10")];
        assert_eq!(
            latest_version(&stable, &beta).unwrap(),
            Version::parse("0.1.0").unwrap()
        );
        assert!(!eligible(
            &Version::parse("0.1.0+new").unwrap(),
            &Version::parse("0.1.0").unwrap()
        ));
    }

    #[test]
    fn ignores_drafts_even_when_the_version_is_newer() {
        let mut draft = release("v9.0.0");
        draft.draft = true;
        assert!(latest_version(&[draft], &Version::parse("0.1.0").unwrap()).is_none());
    }

    #[test]
    fn failed_checks_are_cached_for_a_day() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("cache.json");
        let current = Version::parse("0.1.0-beta.1").unwrap();
        assert!(refresh(&path, &current, 100, |_| Err("offline".into())).is_none());
        assert!(refresh(&path, &current, 101, |_| panic!("must use cache")).is_none());
        let next = Version::parse("0.1.0-beta.2").unwrap();
        assert_eq!(
            refresh(&path, &current, 100 + CHECK_INTERVAL, |_| Ok(Some(
                next.clone()
            ))),
            Some(next)
        );
    }

    #[test]
    fn corrupt_cache_is_replaced_and_future_clock_does_not_repeat_requests() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("cache.json");
        std::fs::write(&path, b"invalid").unwrap();
        let current = Version::parse("0.1.0").unwrap();
        assert!(refresh(&path, &current, 200, |_| Ok(None)).is_none());
        assert!(refresh(&path, &current, 100, |_| panic!("clock moved backwards")).is_none());
    }

    #[test]
    fn parallel_invocations_do_not_duplicate_the_request() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("cache.json");
        let current = Version::parse("0.1.0").unwrap();
        refresh(&path, &current, 100, |_| {
            assert!(refresh(&path, &current, 100, |_| panic!("already locked")).is_none());
            Ok(None)
        });
    }
}
