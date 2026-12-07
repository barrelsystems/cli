use crate::api_client::{ArtifactIntegrity, ReleaseArtifactInput};
use crate::cli::ReleaseCreateArgs;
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

pub(crate) fn prepare(args: &ReleaseCreateArgs) -> Result<Vec<ReleaseArtifactInput>, RunError> {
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
    let value = checksum::sha512_base64(&artifact.path)?;
    let size_bytes = checksum::file_size(&artifact.path)?;

    Ok(ReleaseArtifactInput {
        filename,
        platform: artifact.platform,
        architecture: artifact.architecture,
        format: artifact.format,
        url: artifact.url,
        size_bytes,
        integrity: ArtifactIntegrity::Checksum {
            algorithm: checksum::ALGORITHM.into(),
            value,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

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
