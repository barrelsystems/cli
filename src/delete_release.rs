use crate::RunError;
use crate::api_client::{self, ReleaseApiClient};
use crate::cli::{OutputFormat, ReleaseDeleteArgs};
use crate::config::BarrelConfig;
use crate::terminal::Terminal;
use serde::Serialize;

#[derive(Serialize)]
struct DeleteOutcome<'a> {
    #[serde(rename = "releaseId")]
    release_id: &'a str,
    deleted: bool,
    preview: &'a api_client::DeleteReleasePreview,
}

/// Always previews before deleting, same "read first, then confirm, then act" shape the
/// console/MCP surfaces already use -- `--dry-run` stops after the preview; otherwise `--yes`
/// is required, since there's no interactive prompt and deleting has no undo.
pub fn delete_release(
    api: &dyn ReleaseApiClient,
    config: &BarrelConfig,
    bearer_token: String,
    args: ReleaseDeleteArgs,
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

    let preview = terminal.task("Preview delete", || {
        api.delete_preview(&project_id, &args.release_id, &bearer_token)
    })?;

    if args.dry_run {
        println!(
            "{}",
            render_preview(&preview, &args.release_id, false, output)?
        );
        return Ok(());
    }

    if !args.yes {
        println!(
            "{}",
            render_preview(&preview, &args.release_id, false, output)?
        );
        return Err(RunError::Config(
            "this would actually delete the release -- re-run with --yes to confirm".to_string(),
        ));
    }

    terminal.task("Delete release", || {
        api.delete_release(&project_id, &args.release_id, &bearer_token)
    })?;

    println!(
        "{}",
        render_preview(&preview, &args.release_id, true, output)?
    );
    Ok(())
}

fn render_preview(
    preview: &api_client::DeleteReleasePreview,
    release_id: &str,
    deleted: bool,
    output: OutputFormat,
) -> Result<String, RunError> {
    match output {
        OutputFormat::Json => Ok(serde_json::to_string(&DeleteOutcome {
            release_id,
            deleted,
            preview,
        })?),
        OutputFormat::Text => {
            let consequence = describe_consequence(preview);

            Ok(if deleted {
                format!("Deleted release {release_id}.\n{consequence}")
            } else {
                format!(
                    "{consequence}\nNext: re-run with --yes to actually delete release {release_id}, \
                     or without --dry-run if you were only previewing."
                )
            })
        }
    }
}

fn describe_consequence(preview: &api_client::DeleteReleasePreview) -> String {
    let consequence = if !preview.is_current_candidate {
        "Deleting this release leaves the latest registered version unchanged.".to_string()
    } else {
        match &preview.next_candidate {
            None => {
                "Deleting this release leaves the channel with no registered releases.".to_string()
            }
            Some(next) => format!(
                "After deletion, {} is the latest registered version.",
                next.version
            ),
        }
    };

    format!("{consequence} Your native update feed is unchanged.")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api_client::fake::FakeReleaseApiClient;
    use crate::terminal;

    fn delete_release(
        api: &dyn ReleaseApiClient,
        config: &BarrelConfig,
        bearer_token: String,
        args: ReleaseDeleteArgs,
        output: OutputFormat,
    ) -> Result<(), RunError> {
        let terminal = terminal::Terminal::detect(terminal::Options {
            output,
            no_color: true,
            no_motion: true,
        });
        super::delete_release(api, config, bearer_token, args, output, terminal)
    }

    fn args() -> ReleaseDeleteArgs {
        ReleaseDeleteArgs {
            release_id: "rel_target".to_string(),
            project_id: Some("proj_123".to_string()),
            config: std::path::PathBuf::from("nonexistent-barrel.jsonc"),
            dry_run: false,
            yes: false,
        }
    }

    #[test]
    fn dry_run_previews_without_deleting() {
        let api = FakeReleaseApiClient::default();
        let mut input = args();
        input.dry_run = true;

        delete_release(
            &api,
            &BarrelConfig::default(),
            "brl_session_test".to_string(),
            input,
            OutputFormat::Text,
        )
        .unwrap();

        assert_eq!(api.delete_preview_requests.borrow().len(), 1);
        assert_eq!(api.delete_requests.borrow().len(), 0);
    }

    #[test]
    fn without_yes_previews_and_refuses_to_delete() {
        let api = FakeReleaseApiClient::default();

        let result = delete_release(
            &api,
            &BarrelConfig::default(),
            "brl_session_test".to_string(),
            args(),
            OutputFormat::Text,
        );

        assert!(result.is_err());
        assert_eq!(api.delete_preview_requests.borrow().len(), 1);
        assert_eq!(api.delete_requests.borrow().len(), 0);
    }

    #[test]
    fn with_yes_previews_then_actually_deletes() {
        let api = FakeReleaseApiClient::default();
        let mut input = args();
        input.yes = true;

        delete_release(
            &api,
            &BarrelConfig::default(),
            "brl_session_test".to_string(),
            input,
            OutputFormat::Text,
        )
        .unwrap();

        assert_eq!(api.delete_preview_requests.borrow().len(), 1);
        assert_eq!(api.delete_requests.borrow().len(), 1);
    }

    #[test]
    fn delete_fails_without_calling_anything_when_no_project_id_is_available() {
        let api = FakeReleaseApiClient::default();
        let mut input = args();
        input.project_id = None;
        input.yes = true;

        let result = delete_release(
            &api,
            &BarrelConfig::default(),
            "brl_session_test".to_string(),
            input,
            OutputFormat::Text,
        );

        assert!(result.is_err());
        assert_eq!(api.delete_preview_requests.borrow().len(), 0);
        assert_eq!(api.delete_requests.borrow().len(), 0);
    }

    #[test]
    fn describes_the_next_registered_version() {
        let consequence = describe_consequence(&api_client::DeleteReleasePreview {
            is_current_candidate: true,
            next_candidate: Some(api_client::NextCandidateAfterDelete {
                id: "rel_next".to_string(),
                version: "1.2.2".to_string(),
            }),
        });

        assert!(consequence.contains("1.2.2"));
        assert!(consequence.contains("native update feed is unchanged"));
    }

    #[test]
    fn describes_a_clean_reset_when_no_next_candidate_exists() {
        let consequence = describe_consequence(&api_client::DeleteReleasePreview {
            is_current_candidate: true,
            next_candidate: None,
        });

        assert!(consequence.contains("no registered releases"));
    }

    #[test]
    fn describes_no_change_when_not_the_current_candidate() {
        let consequence = describe_consequence(&api_client::DeleteReleasePreview {
            is_current_candidate: false,
            next_candidate: None,
        });

        assert!(consequence.contains("unchanged"));
    }
}
