use crate::RunError;
use crate::api_client::{DirectivePayload, DirectiveRequest, HttpReleaseApiClient};
use crate::cli::{OutputFormat, ReleaseControlArgs};
use crate::config::BarrelConfig;
use crate::terminal::Terminal;

pub(crate) enum Change {
    Ramp(u8),
    Hold(Option<String>),
    Lift,
}

impl Change {
    fn action(&self) -> &'static str {
        match self {
            Self::Ramp(_) => "ramp",
            Self::Hold(_) => "hold",
            Self::Lift => "lift",
        }
    }

    fn payload(self, expected_version: u64) -> DirectivePayload {
        DirectivePayload {
            expected_version,
            ramp_percentage: match self {
                Self::Ramp(value) => Some(value),
                _ => None,
            },
            reason: match self {
                Self::Hold(reason) => reason,
                _ => None,
            },
        }
    }
}

pub(crate) struct Options {
    pub args: ReleaseControlArgs,
    pub change: Change,
    pub output: OutputFormat,
    pub terminal: Terminal,
}

pub(crate) fn run(
    api: &HttpReleaseApiClient,
    config: &BarrelConfig,
    bearer_token: String,
    options: Options,
) -> Result<(), RunError> {
    let args = options.args;
    let project_id = args
        .project_id
        .or_else(|| config.project_id.clone())
        .ok_or_else(|| {
            RunError::Config("Provide --project-id or projectId in barrel.jsonc".into())
        })?;

    for (name, id) in [("project", &project_id), ("release", &args.release_id)] {
        uuid::Uuid::parse_str(id).map_err(|_| RunError::Config(format!("Invalid {name} ID")))?;
    }

    let action = options.change.action();
    // Read once, then let the server reject concurrent changes rather than overwriting them.
    let expected_version = match args.expected_version {
        Some(version) => version,
        None => {
            options
                .terminal
                .task("Read rollout configuration", || {
                    api.directive(&project_id, &args.release_id, &bearer_token)
                })?
                .version
        }
    };
    let idempotency_key = args
        .idempotency_key
        .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    let payload = options.change.payload(expected_version);

    if args.dry_run {
        match options.output {
            OutputFormat::Json => println!(
                "{}",
                serde_json::json!({"dryRun":true,"projectId":project_id,"releaseId":args.release_id,"action":action,"payload":payload})
            ),
            OutputFormat::Text => println!(
                "Dry run: would {action} release {} at configuration version {expected_version}. Nothing was changed.",
                args.release_id
            ),
        }

        return Ok(());
    }

    let result = options.terminal.task("Update rollout configuration", || {
        api.change_directive(&DirectiveRequest {
            project_id: &project_id,
            release_id: &args.release_id,
            bearer_token: &bearer_token,
            action,
            idempotency_key: &idempotency_key,
            payload,
        })
    })?;

    match options.output {
        OutputFormat::Json => println!("{}", serde_json::to_string(&result)?),
        OutputFormat::Text => println!(
            "Applied {action} to release {} (configuration version {}).",
            args.release_id, result.version
        ),
    }

    Ok(())
}
