use clap::{Args, Parser, Subcommand, ValueEnum};
use std::path::PathBuf;

#[derive(Parser, Debug)]
#[command(
    name = "barrel",
    version,
    about = "Register and track desktop app releases with Barrel."
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Option<Commands>,
    /// "text" for humans, "json" for scripts/CI/agents to parse.
    #[arg(long, value_enum, global = true, default_value = "text")]
    pub output: OutputFormat,
    /// Keep status output static, without terminal animation.
    #[arg(long, global = true)]
    pub no_motion: bool,
    /// Disable decorative colors, including in help output.
    #[arg(long, global = true)]
    pub no_color: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum OutputFormat {
    Text,
    Json,
}

#[derive(Subcommand, Debug)]
pub enum Commands {
    /// Release-related commands.
    Release(Box<ReleaseCmd>),
    /// Sign in via your browser; stores a long-lived session for `release create` to use.
    Login,
    /// Clear the local session and attempt server revocation; warns if unreachable.
    Logout,
}

#[derive(Args, Debug)]
pub struct ReleaseCmd {
    #[command(subcommand)]
    pub command: ReleaseCommands,
}

#[derive(Subcommand, Debug)]
pub enum ReleaseCommands {
    /// Register a release with Barrel's API for an already-built, already-signed, already-hosted artifact.
    Create(ReleaseCreateArgs),
    /// Change the percentage eligible for new update selections.
    Ramp(ReleaseRampArgs),
    /// Pause new update selections.
    Hold(ReleaseHoldArgs),
    /// Resume new update selections at the existing ramp percentage.
    Lift(ReleaseControlArgs),
}

#[derive(Args, Debug)]
pub struct ReleaseCreateArgs {
    /// JSON artifact array from a file, or - for stdin.
    #[arg(long, conflicts_with_all = ["artifact", "platform", "arch", "format", "url"])]
    pub artifacts: Option<PathBuf>,
    /// Initial selection percentage, saved atomically with the release.
    #[arg(long, default_value_t = 100, value_parser = clap::value_parser!(u8).range(0..=100))]
    pub ramp: u8,
    /// Path to the artifact to checksum and register. Must already be signed and hosted.
    #[arg(
        long,
        required_unless_present = "artifacts",
        conflicts_with = "artifacts"
    )]
    pub artifact: Option<PathBuf>,
    /// e.g. "electron", "tauri", "sparkle".
    #[arg(
        long,
        required_unless_present = "artifacts",
        conflicts_with = "artifacts"
    )]
    pub platform: Option<String>,
    /// e.g. "x64", "arm64".
    #[arg(
        long,
        required_unless_present = "artifacts",
        conflicts_with = "artifacts"
    )]
    pub arch: Option<String>,
    /// e.g. "zip", "dmg", "nsis", "`AppImage`".
    #[arg(
        long,
        required_unless_present = "artifacts",
        conflicts_with = "artifacts"
    )]
    pub format: Option<String>,
    #[arg(long)]
    pub version: String,
    /// Falls back to `barrel.jsonc`'s `defaultChannel` when omitted.
    #[arg(long)]
    pub channel: Option<String>,
    /// Falls back to `barrel.jsonc`'s `projectId` when omitted.
    #[arg(long = "project-id")]
    pub project_id: Option<String>,
    /// Where the developer's own CI/CD already hosts this artifact. Barrel never uploads it.
    #[arg(
        long,
        required_unless_present = "artifacts",
        conflicts_with = "artifacts"
    )]
    pub url: Option<String>,
    #[arg(long = "release-notes", conflicts_with = "release_notes_file")]
    pub release_notes: Option<String>,
    #[arg(long = "release-notes-file", conflicts_with = "release_notes")]
    pub release_notes_file: Option<PathBuf>,
    /// Overrides the auto-generated idempotency key passed on the request.
    #[arg(long = "idempotency-key")]
    pub idempotency_key: Option<String>,
    /// Path to `barrel.jsonc`. Defaults to `./barrel.jsonc`.
    #[arg(long, default_value = "barrel.jsonc")]
    pub config: PathBuf,
    /// Validate everything (config, service token, artifact, checksum, payload
    /// shape) without actually calling Barrel's API.
    #[arg(long = "dry-run")]
    pub dry_run: bool,
}

#[derive(Args, Debug)]
pub struct ReleaseControlArgs {
    pub release_id: String,
    /// Falls back to barrel.jsonc's projectId.
    #[arg(long = "project-id")]
    pub project_id: Option<String>,
    #[arg(long, default_value = "barrel.jsonc")]
    pub config: PathBuf,
    /// Reject changes if another actor changed this configuration version.
    #[arg(long, value_parser = clap::value_parser!(u64).range(1..))]
    pub expected_version: Option<u64>,
    /// Reuse this key to replay the same change safely.
    #[arg(long)]
    pub idempotency_key: Option<String>,
    /// Read current configuration and print the proposed change without writing.
    #[arg(long)]
    pub dry_run: bool,
}

#[derive(Args, Debug)]
pub struct ReleaseRampArgs {
    #[command(flatten)]
    pub control: ReleaseControlArgs,
    #[arg(long, value_parser = clap::value_parser!(u8).range(0..=100))]
    pub percentage: u8,
}

#[derive(Args, Debug)]
pub struct ReleaseHoldArgs {
    #[command(flatten)]
    pub control: ReleaseControlArgs,
    /// Optional explanation for pausing new selections.
    #[arg(long)]
    pub reason: Option<String>,
}
