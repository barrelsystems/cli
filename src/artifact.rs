use crate::api_client::{ArtifactIntegrity, ReleaseArtifactInput};
use crate::cli::ReleasePublishArgs;
use crate::{RunError, checksum};
use serde::Deserialize;
use std::collections::HashSet;
use std::io::{self, IsTerminal, Read};
use std::path::{Path, PathBuf};

const MAX_MANIFEST_BYTES: u64 = 1024 * 1024;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Artifact {
    path: PathBuf,
    url: String,
    platform: String,
    architecture: String,
    format: String,
    /// A signature your own tooling already produced (e.g. Tauri's
    /// `.sig`/Sparkle's EdDSA signature) -- registered verbatim as a vendor
    /// digest instead of the sha512 checksum computed from `path`, since
    /// Barrel can't verify a signature it didn't generate the key for.
    /// Requires `signature_source` too; omit both for the default checksum.
    #[serde(default)]
    signature: Option<String>,
    /// Names what produced `signature` (e.g. `"tauri"`, `"sparkle"`) --
    /// never inferred from `platform`, since a future platform's own vendor
    /// digest scheme isn't yet known here.
    #[serde(default)]
    signature_source: Option<String>,
}

fn parse(reader: impl Read, base: &Path) -> Result<Vec<Artifact>, RunError> {
    let mut bytes = Vec::new();
    reader
        .take(MAX_MANIFEST_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| RunError::Config(format!("Cannot read artifacts: {error}")))?;

    if bytes.len() as u64 > MAX_MANIFEST_BYTES {
        return Err(RunError::Config("Artifact JSON exceeds 1 MiB".into()));
    }

    let mut artifacts: Vec<Artifact> = serde_json::from_slice(&bytes)
        .map_err(|error| RunError::Config(format!("Invalid artifact JSON: {error}")))?;

    for artifact in &mut artifacts {
        artifact.path = base.join(&artifact.path);
    }

    Ok(artifacts)
}

fn required<T: Clone>(value: &Option<T>, name: &str) -> Result<T, RunError> {
    value
        .clone()
        .ok_or_else(|| RunError::Config(format!("Missing --{name}")))
}

pub(crate) fn prepare(args: &ReleasePublishArgs) -> Result<Vec<ReleaseArtifactInput>, RunError> {
    let artifacts = if let Some(path) = &args.artifacts {
        if path == Path::new("-") {
            if io::stdin().is_terminal() {
                return Err(RunError::Config(
                    "--artifacts - expects JSON piped to stdin".into(),
                ));
            }

            parse(io::stdin().lock(), Path::new("."))?
        } else {
            let file = std::fs::File::open(path)
                .map_err(|error| RunError::Config(format!("Cannot open artifact JSON: {error}")))?;
            parse(file, path.parent().unwrap_or_else(|| Path::new(".")))?
        }
    } else {
        vec![Artifact {
            path: required(&args.artifact, "artifact")?,
            platform: required(&args.platform, "platform")?,
            architecture: required(&args.arch, "arch")?,
            format: required(&args.format, "format")?,
            url: required(&args.url, "url")?,
            signature: args.signature.clone(),
            signature_source: args.signature_source.clone(),
        }]
    };

    validate(&artifacts)?;
    artifacts.into_iter().map(prepare_artifact).collect()
}

fn validate(artifacts: &[Artifact]) -> Result<(), RunError> {
    if artifacts.is_empty() {
        return Err(RunError::Config("Provide at least one artifact".into()));
    }

    let mut targets = HashSet::new();

    for artifact in artifacts {
        if [&artifact.platform, &artifact.architecture, &artifact.format]
            .iter()
            .any(|value| value.trim().is_empty())
        {
            return Err(RunError::Config(
                "Artifact platform, architecture and format must not be blank".into(),
            ));
        }

        if !targets.insert((&artifact.platform, &artifact.architecture)) {
            return Err(RunError::Config(format!(
                "Duplicate artifact target: {}/{}",
                artifact.platform, artifact.architecture
            )));
        }

        let url = reqwest::Url::parse(&artifact.url)
            .map_err(|_| RunError::Config("Artifact URL must be an absolute HTTP(S) URL".into()))?;

        if !matches!(url.scheme(), "http" | "https")
            || url.host_str().is_none()
            || !url.username().is_empty()
            || url.password().is_some()
        {
            return Err(RunError::Config(
                "Artifact URL must be HTTP(S) without embedded credentials".into(),
            ));
        }

        let metadata = std::fs::metadata(&artifact.path).map_err(|error| {
            RunError::Config(format!(
                "Cannot read artifact {}: {error}",
                artifact.path.display()
            ))
        })?;

        if metadata.len() > i32::MAX as u64 {
            return Err(RunError::Config(
                "Artifact exceeds the current 2 GiB registration size limit".into(),
            ));
        }

        if !metadata.is_file() {
            return Err(RunError::Config(format!(
                "Artifact is not a file: {}",
                artifact.path.display()
            )));
        }

        if artifact.signature.is_some() != artifact.signature_source.is_some() {
            return Err(RunError::Config(
                "--signature and --signature-source must be given together, or not at all".into(),
            ));
        }
    }

    Ok(())
}

fn prepare_artifact(artifact: Artifact) -> Result<ReleaseArtifactInput, RunError> {
    let filename = artifact
        .path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| RunError::Config("Artifact filename must be valid UTF-8".into()))?
        .to_owned();
    let size_bytes = checksum::file_size(&artifact.path)?;

    // A signature Barrel didn't generate the key for can't be verified the
    // way a checksum can -- registered verbatim as a vendor digest instead.
    let integrity = match (artifact.signature, artifact.signature_source) {
        (Some(value), Some(source)) => ArtifactIntegrity::VendorDigest { source, value },
        _ => ArtifactIntegrity::Checksum {
            algorithm: checksum::ALGORITHM.into(),
            value: checksum::sha512_base64(&artifact.path)?,
        },
    };

    Ok(ReleaseArtifactInput {
        filename,
        platform: artifact.platform,
        architecture: artifact.architecture,
        format: artifact.format,
        url: artifact.url,
        size_bytes,
        integrity,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn fake_artifact() -> (tempfile::NamedTempFile, Artifact) {
        let mut file = tempfile::Builder::new().suffix(".dmg").tempfile().unwrap();
        file.write_all(b"fake artifact bytes").unwrap();

        let artifact = Artifact {
            path: file.path().to_path_buf(),
            url: "https://cdn.example.test/App.dmg".to_string(),
            platform: "tauri".to_string(),
            architecture: "arm64".to_string(),
            format: "dmg".to_string(),
            signature: None,
            signature_source: None,
        };

        (file, artifact)
    }

    #[test]
    fn a_signature_and_source_together_register_as_a_vendor_digest_not_a_checksum() {
        let (_file, mut artifact) = fake_artifact();
        artifact.signature = Some("ed25519-signature-bytes".to_string());
        artifact.signature_source = Some("tauri".to_string());

        let input = prepare_artifact(artifact).unwrap();

        assert_eq!(
            input.integrity,
            ArtifactIntegrity::VendorDigest {
                source: "tauri".to_string(),
                value: "ed25519-signature-bytes".to_string(),
            }
        );
    }

    #[test]
    fn omitting_both_signature_fields_still_computes_the_default_checksum() {
        let (_file, artifact) = fake_artifact();

        let input = prepare_artifact(artifact).unwrap();

        assert!(matches!(
            input.integrity,
            ArtifactIntegrity::Checksum { .. }
        ));
    }

    #[test]
    fn a_signature_without_its_source_fails_validation_in_bulk_mode() {
        let (_file, mut artifact) = fake_artifact();
        artifact.signature = Some("ed25519-signature-bytes".to_string());

        assert!(validate(&[artifact]).is_err());
    }

    #[test]
    fn resolves_paths_and_rejects_invalid_documents() {
        let parsed = parse(br#"[{"path":"app.zip","url":"https://example.com/app.zip","platform":"electron","architecture":"arm64","format":"zip"}]"#.as_slice(), Path::new("build")).unwrap();
        assert_eq!(parsed[0].path, Path::new("build/app.zip"));
        assert!(parse(b"not json".as_slice(), Path::new(".")).is_err());
        assert!(
            parse(
                br#"[{"path":"app.zip","typo":true}]"#.as_slice(),
                Path::new(".")
            )
            .is_err()
        );
        assert!(
            parse(
                vec![b' '; MAX_MANIFEST_BYTES as usize + 1].as_slice(),
                Path::new(".")
            )
            .is_err()
        );
        assert!(validate(&[]).is_err());
    }
}
