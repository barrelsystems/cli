pub mod api_client;
mod artifact;
pub mod checksum;
pub mod cli;
mod command_hint;
pub mod config;
mod delete_release;
mod device_auth;
pub mod exit_code;
mod http_client;
pub mod login;
mod promote_release;
mod publish_release;
mod session;
mod terminal;
mod update_notice;
mod version_resolution;

pub use command_hint::command_hint;

use cli::{Cli, Commands, OutputFormat, ReleaseCommands};
use exit_code::ExitCode;

/// The real backend base URL. Overridable via `BARREL_API_BASE_URL` for
/// local/staging use -- never hardcoded as the only option, since this CLI
/// is a public repo that must also work against non-production backends.
const DEFAULT_API_BASE_URL: &str = "https://terminal.barrel.codes";

#[must_use]
pub fn run(cli: Cli) -> ExitCode {
    let terminal = terminal::Terminal::detect(terminal::Options {
        output: cli.output,
        no_color: cli.no_color,
        no_motion: cli.no_motion,
    });
    let update_notice = update_notice::UpdateNotice::start(terminal);
    let result = match run_inner(cli, terminal) {
        Ok(()) => ExitCode::Success,
        Err(err) => {
            eprintln!("error: {err:#}");
            err.exit_code()
        }
    };
    update_notice.print();
    result
}

#[derive(Debug, thiserror::Error)]
pub enum RunError {
    #[error("{0}")]
    Config(String),
    #[error(transparent)]
    Api(#[from] api_client::ApiClientError),
    #[error(transparent)]
    Login(#[from] login::LoginError),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error("failed to serialize output as JSON: {0}")]
    Json(#[from] serde_json::Error),
}

impl RunError {
    const fn exit_code(&self) -> ExitCode {
        match self {
            Self::Config(_) => ExitCode::ConfigValidation,
            Self::Api(_) => ExitCode::ApiNetwork,
            Self::Login(err) => err.exit_code(),
            Self::Io(_) | Self::Json(_) => ExitCode::Generic,
        }
    }
}

/// Session auth, if signed in, otherwise the env-var service token --
/// never both, and a session is checked first so a developer who has run
/// `barrel login` doesn't also need `BARREL_SERVICE_TOKEN` set.
fn resolve_bearer_token(store: &dyn session::SessionStore) -> Result<String, RunError> {
    if let Some(stored) = store
        .load()
        .as_deref()
        .and_then(session::StoredSession::decode)
    {
        return Ok(stored.key);
    }
    config::read_service_token().map_err(|_| {
        RunError::Config(format!(
            "not signed in and {} is not set -- run `barrel login` or set this environment variable",
            config::SERVICE_TOKEN_ENV_VAR
        ))
    })
}

fn api_base_url() -> String {
    std::env::var("BARREL_API_BASE_URL").unwrap_or_else(|_| DEFAULT_API_BASE_URL.to_string())
}

const QUICKSTART: &str = "\
barrel registers a release with Barrel after you have
built, signed, and hosted the artifact.

Quickstart:
  <build your artifact>
  barrel release publish --artifact <path> --platform <platform> --arch <arch>
    --format <format> --version <version> --url <url> --project-id <id> --channel <channel>

Run `barrel --help` for the full command reference.";

fn run_inner(cli: Cli, terminal: terminal::Terminal) -> Result<(), RunError> {
    let output = cli.output;
    match cli.command {
        None => {
            if output == OutputFormat::Json {
                println!(
                    "{}",
                    serde_json::json!({"name": "barrel", "version": env!("CARGO_PKG_VERSION"), "commands": ["release publish", "release promote", "release delete", "login", "logout"]})
                );
            } else {
                terminal.introduction("Release control", concat!("v", env!("CARGO_PKG_VERSION")));
                println!("{QUICKSTART}");
            }

            Ok(())
        }
        Some(Commands::Login) => {
            let api = device_auth::HttpDeviceAuthApiClient::new(api_base_url());
            let store = session::KeychainSessionStore;
            login::run(&api, &store, terminal, output)?;
            Ok(())
        }
        Some(Commands::Logout) => {
            let api = device_auth::HttpDeviceAuthApiClient::new(api_base_url());
            let store = session::KeychainSessionStore;
            login::logout(&api, &store, output)?;
            Ok(())
        }
        Some(Commands::Release(cmd)) => match cmd.command {
            ReleaseCommands::Publish(args) => {
                let config =
                    config::load(&args.config).map_err(|e| RunError::Config(e.to_string()))?;
                let bearer_token = resolve_bearer_token(&session::KeychainSessionStore)?;

                let api = api_client::HttpReleaseApiClient::new(api_base_url());
                terminal.heading(
                    "Publish",
                    &format!(
                        "{} / {}",
                        args.version
                            .as_deref()
                            .unwrap_or("version from project file"),
                        args.channel
                            .as_deref()
                            .or(config.default_channel.as_deref())
                            .unwrap_or("channel not set")
                    ),
                );
                terminal.note("Your artifact stays at its existing URL.\n");
                publish_release::publish_release(
                    &api,
                    &config,
                    bearer_token,
                    *args,
                    output,
                    terminal,
                )
            }
            ReleaseCommands::Promote(args) => {
                let config =
                    config::load(&args.config).map_err(|e| RunError::Config(e.to_string()))?;
                let bearer_token = resolve_bearer_token(&session::KeychainSessionStore)?;

                let api = api_client::HttpReleaseApiClient::new(api_base_url());
                terminal.heading(
                    "Promote release",
                    &format!("{} → {}", args.release_id, args.to_channel),
                );
                terminal.note(
                    "This registers release metadata only -- you're still \
                     responsible for publishing the artifact to the target channel's real update feed.\n",
                );
                promote_release::promote_release(
                    &api,
                    &config,
                    bearer_token,
                    args,
                    output,
                    terminal,
                )
            }
            ReleaseCommands::Delete(args) => {
                let config =
                    config::load(&args.config).map_err(|e| RunError::Config(e.to_string()))?;
                let bearer_token = resolve_bearer_token(&session::KeychainSessionStore)?;

                let api = api_client::HttpReleaseApiClient::new(api_base_url());
                terminal.heading("Delete release", &args.release_id);
                delete_release::delete_release(&api, &config, bearer_token, args, output, terminal)
            }
        },
    }
}
