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
    /// Sign in via your browser; stores a long-lived session for release commands.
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
    /// Register an already-built, already-signed, already-hosted release's notes and
    /// artifacts. Run this last, after your build tool has finished uploading.
    Publish(Box<ReleasePublishArgs>),
    /// Re-register an existing release's version/notes/artifacts on another channel.
    Promote(ReleasePromoteArgs),
    /// Delete a release outright -- its episodes and artifacts cascade with it.
    /// No undo, including while it's still the channel's current candidate.
    Delete(ReleaseDeleteArgs),
}

#[derive(Args, Debug)]
pub struct ReleasePublishArgs {
    /// JSON artifact array from a file, or - for stdin.
    #[arg(long, conflicts_with_all = ["artifact", "platform", "arch", "format", "url", "signature", "signature_source"])]
    pub artifacts: Option<PathBuf>,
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
    /// Defaults to barrel.jsonc's "framework" project file (package.json for electron,
    /// tauri.conf.json/Cargo.toml for tauri, Info.plist for sparkle) when omitted.
    #[arg(long)]
    pub version: Option<String>,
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
    /// A signature your own tooling already produced (e.g. Tauri's `.sig`/Sparkle's EdDSA
    /// signature) -- registered verbatim instead of the sha512 checksum computed from
    /// --artifact, since Barrel can't verify a signature it didn't generate the key for.
    /// Requires --signature-source too; omit both for the default checksum.
    #[arg(long, conflicts_with = "artifacts", requires = "signature_source")]
    pub signature: Option<String>,
    /// Names what produced --signature (e.g. "tauri", "sparkle").
    #[arg(
        long = "signature-source",
        conflicts_with = "artifacts",
        requires = "signature"
    )]
    pub signature_source: Option<String>,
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
pub struct ReleasePromoteArgs {
    pub release_id: String,
    /// The release's version/notes/artifacts are copied here unchanged; must differ from the source's own channel.
    #[arg(long = "to-channel")]
    pub to_channel: String,
    /// Falls back to `barrel.jsonc`'s `projectId` when omitted.
    #[arg(long = "project-id")]
    pub project_id: Option<String>,
    /// Overrides the auto-generated idempotency key passed on the resulting `create` request.
    #[arg(long = "idempotency-key")]
    pub idempotency_key: Option<String>,
    /// Path to `barrel.jsonc`. Defaults to `./barrel.jsonc`.
    #[arg(long, default_value = "barrel.jsonc")]
    pub config: PathBuf,
    /// Read the source release and print the proposed new release without actually registering it.
    #[arg(long = "dry-run")]
    pub dry_run: bool,
}

#[derive(Args, Debug)]
pub struct ReleaseDeleteArgs {
    pub release_id: String,
    /// Falls back to `barrel.jsonc`'s `projectId` when omitted.
    #[arg(long = "project-id")]
    pub project_id: Option<String>,
    /// Path to `barrel.jsonc`. Defaults to `./barrel.jsonc`.
    #[arg(long, default_value = "barrel.jsonc")]
    pub config: PathBuf,
    /// Show what deleting would mean -- whether it's the channel's current candidate, and
    /// which release (if any) would take over -- without actually deleting it.
    #[arg(long = "dry-run")]
    pub dry_run: bool,
    /// Must be passed explicitly: there is no interactive confirmation prompt, and deleting
    /// has no undo.
    #[arg(long)]
    pub yes: bool,
}

#[cfg(test)]
mod tests {
    use super::Cli;
    use clap::Parser;

    #[test]
    fn unsupported_release_controls_are_rejected() {
        for command in ["initiate", "rollout", "hold", "lift"] {
            assert!(Cli::try_parse_from(["barrel", "release", command]).is_err());
        }
    }

    #[test]
    fn publish_rejects_rollout_even_with_a_valid_percentage() {
        assert!(
            Cli::try_parse_from([
                "barrel",
                "release",
                "publish",
                "--artifacts",
                "-",
                "--rollout",
                "100",
            ])
            .is_err()
        );
    }

    #[test]
    fn promote_rejects_rollout_even_with_a_valid_percentage() {
        assert!(
            Cli::try_parse_from([
                "barrel",
                "release",
                "promote",
                "release-id",
                "--to-channel",
                "stable",
                "--rollout",
                "100",
            ])
            .is_err()
        );
    }
}
