use crate::config::Framework;
use std::path::{Path, PathBuf};

/// Read the version from the framework configuration unless explicitly overridden.
#[derive(Debug, thiserror::Error)]
pub enum VersionResolutionError {
    #[error(
        "no --version given and barrel.jsonc has no \"framework\" set -- pass --version \
         explicitly, or set \"framework\" to \"electron\", \"tauri\", or \"sparkle\" in barrel.jsonc"
    )]
    NoFrameworkConfigured,
    #[error("no --version given and {path} does not exist -- pass --version explicitly")]
    MissingVersionFile { path: String },
    #[error("{path} exists but has no readable version field")]
    MissingVersionField { path: String },
    #[error("failed to read {path}: {source}")]
    Read {
        path: String,
        #[source]
        source: std::io::Error,
    },
    #[error("failed to parse {path} as JSON: {source}")]
    Parse {
        path: String,
        #[source]
        source: serde_json::Error,
    },
}

pub fn resolve_version(
    explicit: Option<String>,
    framework: Option<Framework>,
    project_root: &Path,
) -> Result<String, VersionResolutionError> {
    if let Some(version) = explicit {
        return Ok(version);
    }

    match framework.ok_or(VersionResolutionError::NoFrameworkConfigured)? {
        Framework::Electron => read_json_version(&project_root.join("package.json")),
        Framework::Tauri => read_tauri_version(project_root),
        Framework::Sparkle => read_plist_version(&find_info_plist(project_root)?),
    }
}

fn read_file(path: &Path) -> Result<String, VersionResolutionError> {
    if !path.exists() {
        return Err(VersionResolutionError::MissingVersionFile {
            path: path.display().to_string(),
        });
    }

    std::fs::read_to_string(path).map_err(|source| VersionResolutionError::Read {
        path: path.display().to_string(),
        source,
    })
}

fn read_json_version(path: &Path) -> Result<String, VersionResolutionError> {
    let contents = read_file(path)?;

    let value: serde_json::Value =
        serde_json::from_str(&contents).map_err(|source| VersionResolutionError::Parse {
            path: path.display().to_string(),
            source,
        })?;

    value
        .get("version")
        .and_then(|v| v.as_str())
        .map(str::to_string)
        .ok_or_else(|| VersionResolutionError::MissingVersionField {
            path: path.display().to_string(),
        })
}

/// `tauri.conf.json`'s own `version` field, falling back to `src-tauri/Cargo.toml`'s
/// `[package] version` when omitted -- Tauri itself documents this exact fallback.
/// Narrow, hand-rolled line scanning rather than a full TOML parser: the only
/// thing read from this file is one well-known scalar, not arbitrary structure.
fn read_tauri_version(project_root: &Path) -> Result<String, VersionResolutionError> {
    let conf_path = project_root.join("src-tauri/tauri.conf.json");

    if conf_path.exists() {
        let contents = read_file(&conf_path)?;
        let value: serde_json::Value =
            serde_json::from_str(&contents).map_err(|source| VersionResolutionError::Parse {
                path: conf_path.display().to_string(),
                source,
            })?;

        if let Some(version) = value.get("version").and_then(|v| v.as_str()) {
            return Ok(version.to_string());
        }
    }

    let cargo_path = project_root.join("src-tauri/Cargo.toml");
    let contents = read_file(&cargo_path)?;

    contents
        .lines()
        .map(str::trim)
        .find(|line| line.starts_with("version"))
        .and_then(|line| line.split('=').nth(1))
        .map(|value| value.trim().trim_matches('"').to_string())
        .ok_or_else(|| VersionResolutionError::MissingVersionField {
            path: cargo_path.display().to_string(),
        })
}

/// Sparkle apps are Mac-only, but `barrel` itself isn't -- this can't shell
/// out to `PlistBuddy`. Narrow, hand-rolled scanning for one well-known
/// scalar, same reasoning as the Tauri/Cargo.toml fallback above.
fn find_info_plist(project_root: &Path) -> Result<PathBuf, VersionResolutionError> {
    let direct = project_root.join("Info.plist");

    if direct.exists() {
        return Ok(direct);
    }

    let entries =
        std::fs::read_dir(project_root).map_err(|source| VersionResolutionError::Read {
            path: project_root.display().to_string(),
            source,
        })?;

    for entry in entries.flatten() {
        let path = entry.path();

        if path.extension().and_then(|e| e.to_str()) == Some("xcodeproj") {
            continue;
        }

        let candidate = path.join("Info.plist");

        if candidate.exists() {
            return Ok(candidate);
        }
    }

    Err(VersionResolutionError::MissingVersionFile {
        path: direct.display().to_string(),
    })
}

fn read_plist_version(path: &Path) -> Result<String, VersionResolutionError> {
    let contents = read_file(path)?;
    const KEY: &str = "<key>CFBundleShortVersionString</key>";

    let after_key = contents
        .find(KEY)
        .map(|index| &contents[index + KEY.len()..])
        .ok_or_else(|| VersionResolutionError::MissingVersionField {
            path: path.display().to_string(),
        })?;

    let open =
        after_key
            .find("<string>")
            .ok_or_else(|| VersionResolutionError::MissingVersionField {
                path: path.display().to_string(),
            })?
            + "<string>".len();
    let close = after_key[open..].find("</string>").ok_or_else(|| {
        VersionResolutionError::MissingVersionField {
            path: path.display().to_string(),
        }
    })?;

    Ok(after_key[open..open + close].trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn write(dir: &Path, relative: &str, contents: &str) {
        let path = dir.join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut file = std::fs::File::create(path).unwrap();
        file.write_all(contents.as_bytes()).unwrap();
    }

    #[test]
    fn explicit_version_wins_even_with_a_framework_configured() {
        let dir = tempfile::tempdir().unwrap();

        let version = resolve_version(
            Some("9.9.9".to_string()),
            Some(Framework::Electron),
            dir.path(),
        )
        .unwrap();

        assert_eq!(version, "9.9.9");
    }

    #[test]
    fn no_version_and_no_framework_is_a_clear_error() {
        let dir = tempfile::tempdir().unwrap();

        let result = resolve_version(None, None, dir.path());

        assert!(matches!(
            result,
            Err(VersionResolutionError::NoFrameworkConfigured)
        ));
    }

    #[test]
    fn reads_electron_version_from_package_json() {
        let dir = tempfile::tempdir().unwrap();
        write(
            dir.path(),
            "package.json",
            r#"{"name": "app", "version": "1.2.3"}"#,
        );

        let version = resolve_version(None, Some(Framework::Electron), dir.path()).unwrap();

        assert_eq!(version, "1.2.3");
    }

    #[test]
    fn reads_tauri_version_from_tauri_conf_json_first() {
        let dir = tempfile::tempdir().unwrap();
        write(
            dir.path(),
            "src-tauri/tauri.conf.json",
            r#"{"version": "2.0.0"}"#,
        );
        write(
            dir.path(),
            "src-tauri/Cargo.toml",
            "[package]\nversion = \"9.9.9\"\n",
        );

        let version = resolve_version(None, Some(Framework::Tauri), dir.path()).unwrap();

        assert_eq!(version, "2.0.0");
    }

    #[test]
    fn falls_back_to_cargo_toml_when_tauri_conf_json_omits_version() {
        let dir = tempfile::tempdir().unwrap();
        write(
            dir.path(),
            "src-tauri/tauri.conf.json",
            r#"{"productName": "App"}"#,
        );
        write(
            dir.path(),
            "src-tauri/Cargo.toml",
            "[package]\nname = \"app\"\nversion = \"3.4.5\"\nedition = \"2021\"\n",
        );

        let version = resolve_version(None, Some(Framework::Tauri), dir.path()).unwrap();

        assert_eq!(version, "3.4.5");
    }

    #[test]
    fn reads_sparkle_version_from_info_plist() {
        let dir = tempfile::tempdir().unwrap();
        write(
            dir.path(),
            "Info.plist",
            "<?xml version=\"1.0\"?><plist><dict>\n\
             <key>CFBundleIdentifier</key><string>com.example.app</string>\n\
             <key>CFBundleShortVersionString</key><string>4.5.6</string>\n\
             </dict></plist>",
        );

        let version = resolve_version(None, Some(Framework::Sparkle), dir.path()).unwrap();

        assert_eq!(version, "4.5.6");
    }

    #[test]
    fn finds_info_plist_inside_a_target_source_directory() {
        let dir = tempfile::tempdir().unwrap();
        write(
            dir.path(),
            "MyApp/Info.plist",
            "<plist><dict><key>CFBundleShortVersionString</key><string>7.8.9</string></dict></plist>",
        );

        let version = resolve_version(None, Some(Framework::Sparkle), dir.path()).unwrap();

        assert_eq!(version, "7.8.9");
    }

    #[test]
    fn missing_version_file_is_a_clear_error_not_a_panic() {
        let dir = tempfile::tempdir().unwrap();

        let result = resolve_version(None, Some(Framework::Electron), dir.path());

        assert!(matches!(
            result,
            Err(VersionResolutionError::MissingVersionFile { .. })
        ));
    }
}
