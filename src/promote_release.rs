use crate::RunError;
use crate::api_client::{self, ReleaseApiClient};
use crate::cli::{OutputFormat, ReleasePromoteArgs};
use crate::config::BarrelConfig;
use crate::publish_release::{DryRunPreview, generate_idempotency_key};
use crate::terminal::Terminal;

/// Reads an existing release and registers its version/notes/artifacts as a
/// new release on a different channel. Shares no code with `create_release`
/// beyond the `create` endpoint itself -- reading the source and building
/// the resulting payload is simple enough that a separate core abstraction
/// would only add indirection for one call site.
pub fn promote_release(
    api: &dyn ReleaseApiClient,
    config: &BarrelConfig,
    bearer_token: String,
    args: ReleasePromoteArgs,
    output: OutputFormat,
    terminal: Terminal,
) -> Result<(), RunError> {
    let project_id = args
        .project_id
        .clone()
        .or_else(|| config.project_id.clone())
        .ok_or_else(|| {
            RunError::Config("no --project-id given and barrel.jsonc has no projectId".to_string())
        })?;

    let source = terminal.task("Read source release", || {
        api.release_details(&project_id, &args.release_id, &bearer_token)
    })?;

    let artifacts = source
        .artifacts
        .into_iter()
        .map(api_client::StoredReleaseArtifact::into_input)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| RunError::Config(e.to_string()))?;

    let idempotency_key = args
        .idempotency_key
        .clone()
        .unwrap_or_else(generate_idempotency_key);
    let dry_run = args.dry_run;

    let request = api_client::CreateReleaseRequest {
        project_id,
        bearer_token,
        idempotency_key: Some(idempotency_key),
        payload: api_client::CreateReleasePayload {
            channel_id: args.to_channel,
            version: source.version,
            release_notes: source.release_notes,
            artifacts,
        },
    };

    if dry_run {
        let preview = DryRunPreview {
            project_id: &request.project_id,
            dry_run: true,
            payload: &request.payload,
        };
        println!("{}", render_dry_run(&preview, output)?);
        return Ok(());
    }

    let release = terminal.task("Register promoted release", || api.create_release(&request))?;
    println!("{}", render_success(&release, &args.release_id, output)?);
    Ok(())
}

fn render_dry_run(preview: &DryRunPreview, output: OutputFormat) -> Result<String, RunError> {
    match output {
        OutputFormat::Json => Ok(serde_json::to_string(preview)?),
        OutputFormat::Text => Ok(format!(
            "Dry run: would register version {} on channel {} for project {} \
             ({} artifact(s)). Nothing was sent.\n\
             Your target channel's real update feed is untouched -- you're still \
             responsible for publishing the artifact there yourself.\n\
             Next: drop --dry-run to actually register this release.",
            preview.payload.version,
            preview.payload.channel_id,
            preview.project_id,
            preview.payload.artifacts.len()
        )),
    }
}

fn render_success(
    release: &api_client::Release,
    source_release_id: &str,
    output: OutputFormat,
) -> Result<String, RunError> {
    match output {
        OutputFormat::Json => Ok(serde_json::to_string(release)?),
        OutputFormat::Text => Ok(format!(
            "Promoted release {source_release_id} to channel {} as {} ({})\n\
             This only updates Barrel's release registration -- you're still \
             responsible for publishing the artifact to that channel's real update feed.",
            release.channel_id, release.version, release.id
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api_client::fake::FakeReleaseApiClient;
    use crate::terminal;

    fn promote_release(
        api: &dyn ReleaseApiClient,
        config: &BarrelConfig,
        bearer_token: String,
        args: ReleasePromoteArgs,
        output: OutputFormat,
    ) -> Result<(), RunError> {
        let terminal = terminal::Terminal::detect(terminal::Options {
            output,
            no_color: true,
            no_motion: true,
        });
        super::promote_release(api, config, bearer_token, args, output, terminal)
    }

    fn args() -> ReleasePromoteArgs {
        ReleasePromoteArgs {
            release_id: "rel_source".to_string(),
            to_channel: "beta".to_string(),
            project_id: Some("proj_123".to_string()),
            idempotency_key: Some("idem_abc".to_string()),
            config: std::path::PathBuf::from("nonexistent-barrel.jsonc"),
            dry_run: false,
        }
    }

    fn sample_details() -> api_client::ReleaseDetails {
        api_client::ReleaseDetails {
            version: "1.2.3".to_string(),
            release_notes: "Bug fixes".to_string(),
            artifacts: vec![
                api_client::StoredReleaseArtifact {
                    filename: "MyApp.dmg".to_string(),
                    platform: "sparkle".to_string(),
                    architecture: "arm64".to_string(),
                    format: "dmg".to_string(),
                    size_bytes: 42,
                    url: "https://cdn.example.test/MyApp.dmg".to_string(),
                    integrity_kind: "checksum".to_string(),
                    checksum_algorithm: Some("sha512".to_string()),
                    checksum_value: Some("abc".to_string()),
                    digest_source: None,
                    digest_value: None,
                },
                api_client::StoredReleaseArtifact {
                    filename: "MyApp.zip".to_string(),
                    platform: "sparkle".to_string(),
                    architecture: "arm64".to_string(),
                    format: "zip".to_string(),
                    size_bytes: 99,
                    url: "https://cdn.example.test/MyApp.zip".to_string(),
                    integrity_kind: "vendorDigest".to_string(),
                    checksum_algorithm: None,
                    checksum_value: None,
                    digest_source: Some("sparkle".to_string()),
                    digest_value: Some("edsig".to_string()),
                },
            ],
        }
    }

    #[test]
    fn promote_copies_the_source_release_s_version_notes_and_artifacts_onto_the_target_channel() {
        let api = FakeReleaseApiClient {
            details_respond_with: Some(sample_details()),
            ..Default::default()
        };

        promote_release(
            &api,
            &BarrelConfig::default(),
            "brl_session_test".to_string(),
            args(),
            OutputFormat::Text,
        )
        .unwrap();

        let requests = api.requests.borrow();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].payload.channel_id, "beta");
        assert_eq!(requests[0].payload.version, "1.2.3");
        assert_eq!(requests[0].payload.release_notes, "Bug fixes");
        assert_eq!(requests[0].payload.artifacts.len(), 2);
        assert_eq!(
            requests[0].payload.artifacts[0].integrity,
            api_client::ArtifactIntegrity::Checksum {
                algorithm: "sha512".to_string(),
                value: "abc".to_string(),
            }
        );
        assert_eq!(
            requests[0].payload.artifacts[1].integrity,
            api_client::ArtifactIntegrity::VendorDigest {
                source: "sparkle".to_string(),
                value: "edsig".to_string(),
            }
        );
    }

    #[test]
    fn dry_run_reads_the_source_but_never_calls_create() {
        let api = FakeReleaseApiClient {
            details_respond_with: Some(sample_details()),
            ..Default::default()
        };
        let mut input = args();
        input.dry_run = true;

        promote_release(
            &api,
            &BarrelConfig::default(),
            "brl_session_test".to_string(),
            input,
            OutputFormat::Text,
        )
        .unwrap();

        assert_eq!(api.details_requests.borrow().len(), 1);
        assert_eq!(api.requests.borrow().len(), 0);
    }

    #[test]
    fn promote_fails_without_calling_create_when_no_project_id_is_available() {
        let api = FakeReleaseApiClient {
            details_respond_with: Some(sample_details()),
            ..Default::default()
        };
        let mut input = args();
        input.project_id = None;

        let result = promote_release(
            &api,
            &BarrelConfig::default(),
            "brl_session_test".to_string(),
            input,
            OutputFormat::Text,
        );

        assert!(result.is_err());
        assert_eq!(api.details_requests.borrow().len(), 0);
        assert_eq!(api.requests.borrow().len(), 0);
    }

    #[test]
    fn render_success_text_names_the_target_channel_and_states_the_manifest_caveat() {
        let release = api_client::Release {
            channel_key: Some("stable".into()),
            id: "rel_new".to_string(),
            channel_id: "beta".to_string(),
            version: "1.2.3".to_string(),
            release_notes: "Bug fixes".to_string(),
            created_at: "2026-01-01T00:00:00.000Z".to_string(),
        };

        let rendered = render_success(&release, "rel_source", OutputFormat::Text).unwrap();
        assert!(rendered.contains("beta"));
        assert!(rendered.contains("responsible for publishing the artifact"));
    }
}
