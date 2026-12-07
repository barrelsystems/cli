pub mod api_client;
mod artifact;
pub mod checksum;
pub mod cli;
mod command_hint;
pub mod config;
mod device_auth;
pub mod exit_code;
mod http_client;
pub mod login;
mod release;
mod release_control;
mod session;
mod terminal;
mod update_notice;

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
barrel registers a release with Barrel for an artifact you've already built, signed, and hosted.

Quickstart:
  barrel release create --artifact <path> --platform <platform> --arch <arch>
    --format <format> --version <version> --url <url> --project-id <id> --channel <channel>

Run `barrel --help` for the full command reference.";

fn run_inner(cli: Cli, terminal: terminal::Terminal) -> Result<(), RunError> {
    let output = cli.output;
    match cli.command {
        None => {
            if output == OutputFormat::Json {
                println!(
                    "{}",
                    serde_json::json!({"name": "barrel", "version": env!("CARGO_PKG_VERSION"), "commands": ["release create", "release ramp", "release hold", "release lift", "login", "logout"]})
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
            ReleaseCommands::Create(args) => {
                let config =
                    config::load(&args.config).map_err(|e| RunError::Config(e.to_string()))?;
                let bearer_token = resolve_bearer_token(&session::KeychainSessionStore)?;

                let api = api_client::HttpReleaseApiClient::new(api_base_url());
                terminal.heading(
                    "Release",
                    &format!(
                        "{} / {}",
                        args.version,
                        args.channel
                            .as_deref()
                            .or(config.default_channel.as_deref())
                            .unwrap_or("channel not set")
                    ),
                );
                terminal.note("Your artifact stays at its existing URL.\n");
                release::create_release(&api, &config, bearer_token, args, output, terminal)
            }
            ReleaseCommands::Ramp(args) => run_release_control(
                args.control,
                release_control::Change::Ramp(args.percentage),
                output,
                terminal,
            ),
            ReleaseCommands::Hold(args) => run_release_control(
                args.control,
                release_control::Change::Hold(args.reason),
                output,
                terminal,
            ),
            ReleaseCommands::Lift(args) => {
                run_release_control(args, release_control::Change::Lift, output, terminal)
            }
        },
    }
}

fn run_release_control(
    args: cli::ReleaseControlArgs,
    change: release_control::Change,
    output: OutputFormat,
    terminal: terminal::Terminal,
) -> Result<(), RunError> {
    let config = config::load(&args.config).map_err(|error| RunError::Config(error.to_string()))?;
    let bearer_token = resolve_bearer_token(&session::KeychainSessionStore)?;
    let api = api_client::HttpReleaseApiClient::new(api_base_url());

    release_control::run(
        &api,
        &config,
        bearer_token,
        release_control::Options {
            args,
            change,
            output,
            terminal,
        },
    )
}
