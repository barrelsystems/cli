# Barrel CLI

[![CI](https://github.com/barrelsystems/cli/actions/workflows/ci.yml/badge.svg)](https://github.com/barrelsystems/cli/actions/workflows/ci.yml)
[![License: Apache 2.0](https://img.shields.io/badge/License-Apache_2.0-blue.svg)](LICENSE)

Registers a release with Barrel for desktop-app artifacts your own pipeline
has already built, signed, and hosted.

## What it does

Once you've built, signed, and hosted a release artifact through your own
existing pipeline (electron-builder, Tauri, Sparkle, or anything else),
Barrel has no way to know a release happened unless you tell it. One real
command, `barrel release create`, closes that gap: it computes the artifact's
checksum and calls Barrel's release-creation API with that checksum plus the
release's metadata — platform, architecture, format, version, channel,
artifact URL — nothing else.

It never signs anything, never writes an update manifest, and never uploads
or hosts anything. Your own pipeline stays the sole owner of building,
signing, and hosting; release creation registers all supplied artifacts in one request. Rollout commands
change which installations Barrel selects for an update.

## Trust model

Your signing-key custody line stays exactly where it already is. Barrel's
servers never hold a signing key and never host a binary or a manifest —
`barrel` only sends metadata and a checksum of a file that stays wherever
you already put it.


## Install

Install the early-access beta on macOS with Homebrew:

```sh
brew install barrelsystems/tap/barrel
```

The formula is named `barrel`, with no beta suffix. It lives in our first-party
tap; the short, setup-free `brew install barrel` requires official catalog acceptance.

For macOS or Linux without Homebrew:

```sh
curl -fsSL https://barrel.codes/install.sh | sh
```

For Windows x64, run in PowerShell:

```powershell
irm https://barrel.codes/install.ps1 | iex
```

The standalone installers verify the archive against its pinned SHA-256 hash
before extraction or execution. macOS/Linux uses `sha256sum` or `shasum`;
Windows uses PowerShell's `Get-FileHash`. Missing verification tools, hash
mismatches and failed downloads stop installation and preserve an existing CLI.
Neither Node nor Rust is required.

The executable is installed into `~/.local/bin` on macOS/Linux or
`%LOCALAPPDATA%\Barrel\bin` on Windows. If needed, add that directory to your
shell's `PATH`; the installer leaves shell profiles and persistent environment
settings untouched. Set `BARREL_INSTALL_DIR` to choose another directory.
Download and inspect either script before running it if preferred.

Or use your JavaScript package manager:

```sh
npm install -g @barrel-kit/cli@0.1.0-beta.1
pnpm add -g @barrel-kit/cli@0.1.0-beta.1
bun add -g @barrel-kit/cli@0.1.0-beta.1
```

Run without a global installation using npm, pnpm, Yarn or Bun:

```sh
npx @barrel-kit/cli@0.1.0-beta.1 --help
pnpm dlx @barrel-kit/cli@0.1.0-beta.1 --help
yarn dlx @barrel-kit/cli@0.1.0-beta.1 --help
bunx @barrel-kit/cli@0.1.0-beta.1 --help
```

These wrappers use the same native executable. Package managers may delay newly
published versions under their dependency-age policies; retain those protections.

Versioned `.tar.gz` archives for macOS (Apple Silicon/Intel) and Linux (x64/ARM64),
and `.zip` archives for Windows x64, are attached to
[GitHub Releases](https://github.com/barrelsystems/cli/releases).
Verify an archive against its accompanying SHA-256 checksum, extract it, and add
the executable's directory to `PATH`. Linux archives target GNU/glibc, not Alpine/musl.
Native Windows/Linux installation compatibility is still being verified during early access.

To build from source instead:

```sh
git clone https://github.com/barrelsystems/cli
cd cli
cargo install --path .
```

The CLI is not published on crates.io. Every installation path provides `barrel`.

## Update notices

Interactive text commands check the public release feed at most once per day,
including failed checks. The optional lookup never delays command completion.
Set `BARREL_NO_UPDATE_CHECK=1` to disable it entirely. CI, JSON output, redirected
output and noninteractive terminals do not perform the check.

A beta installation can suggest newer betas or stable releases; stable installations
never suggest prereleases. The notice links to the exact release. Update through
your original package manager or replace a downloaded executable yourself;
Barrel never replaces its own binary.

## Authentication

Run `barrel login` once per machine to sign in interactively through your
browser. It stores a long-lived session — the OS keychain where available,
otherwise a permission-restricted local file — that release commands
then use automatically; no `BARREL_SERVICE_TOKEN` needed for manual, local
use. `barrel logout` clears local sign-in and attempts server revocation.
If Barrel is unreachable, it warns that remote revocation was not confirmed;
revoke the session from account settings to invalidate any copied bearer.

A signed-in local session takes precedence over `BARREL_SERVICE_TOKEN`.
Use a clean CI runner without a stored personal session.

CI/automation should keep using `BARREL_SERVICE_TOKEN` directly —
`barrel login` is for a developer's own interactive use, not a CI secret.
Set `BARREL_SESSION_FILE` to a path to force file-based session storage and
skip the OS keychain entirely (useful in containers with no keychain
backend).

## Local quick start

```sh
barrel login

barrel release create \
  --artifact ./dist/MyApp-1.2.3.dmg \
  --platform sparkle \
  --arch arm64 \
  --format dmg \
  --version 1.2.3 \
  --channel 01234567-89ab-7def-8123-456789abcdee \
  --project-id 01234567-89ab-7def-8123-456789abcdef \
  --url https://cdn.example.com/MyApp-1.2.3.dmg \
  --release-notes "Bug fixes and improvements"
```

Add `--dry-run` to validate everything (config, service token, artifact,
checksum, payload shape) without calling the API. Add `--output json` to get
machine-readable output for scripting.

## Multiple artifacts

Register every platform/architecture build for a version together. Supply a JSON
array through `--artifacts <file>` instead of the single-artifact flags:

```json
[
  {
    "path": "./MyApp-arm64.zip",
    "url": "https://cdn.example.com/MyApp-arm64.zip",
    "platform": "electron",
    "architecture": "arm64",
    "format": "zip"
  },
  {
    "path": "./MyApp-x64.zip",
    "url": "https://cdn.example.com/MyApp-x64.zip",
    "platform": "electron",
    "architecture": "x64",
    "format": "zip"
  }
]
```

```sh
barrel release create --version 1.2.3 \
  --artifacts ./dist/artifacts.json --ramp 25
```

File paths inside the array resolve relative to the JSON file. Your pipeline or
plugin supplies that file; its name is not prescribed. The CLI calculates every
checksum and file size before submitting one release. Empty arrays, unknown
fields, duplicate platform/architecture pairs, and mixing `--artifacts` with
single-artifact flags are rejected. A failed artifact prevents registration of
the whole release. One artifact per platform/architecture pair is supported.

### CI

Store a project-scoped Service Token in your CI secret store and expose it as
`BARREL_SERVICE_TOKEN`. Never put it in a manifest or committed configuration.
After the build matrix has built, signed, hosted and collected all artifacts,
run one registration job:

```sh
# BARREL_SERVICE_TOKEN is injected by the CI secret store.
barrel release create --version "$RELEASE_VERSION" --artifacts ./dist/artifacts.json \
  --project-id "$BARREL_PROJECT_ID" --channel "$BARREL_CHANNEL_ID" \
  --ramp 25 --release-notes-file ./CHANGELOG-release.md \
  --idempotency-key "$RELEASE_REGISTRATION_KEY" --output json
```

Keep the registration key stable when retrying the same job and payload within
24 hours; a changed payload requires a new key. Version, channel and ramp are
release-level values. Architecture, format, URL and path belong to each artifact.
`--dry-run` prints the prepared payload without a registration request. JSON output
contains one result document; diagnostics go to stderr and errors use nonzero exit codes.

### Framework plugins and stdin

Use `--artifacts -` to stream the same JSON array to stdin without a temporary
file. Relative paths then resolve against the CLI process's working directory.
Plugins should send absolute paths and spawn the executable without a shell:

```js
import { spawn } from "node:child_process";

const child = spawn("barrel", [
  "release", "create", "--version", version,
  "--artifacts", "-", "--ramp", "25", "--output", "json",
], { stdio: ["pipe", "inherit", "inherit"] });

child.on("error", reportFailure);
child.stdin.on("error", reportFailure);
child.on("close", (code) => {
  if (code !== 0) reportFailure(new Error("Release registration failed"));
});
child.stdin.end(JSON.stringify(artifacts));
```

Here `version`, `artifacts` and `reportFailure` belong to the plugin. Project/channel
defaults come from `barrel.jsonc`, or pass their flags explicitly. Authentication
is inherited from the environment or the developer's local sign-in. The stdin
document is limited to 1 MiB; the artifact files themselves are streamed for hashing.

## Rollout controls

`--ramp` sets the initial percentage atomically during creation; its default is
100. It determines selection by Barrel, not a guarantee of download or installation.

```sh
barrel release ramp <release-id> --percentage 50
barrel release hold <release-id>
barrel release hold <release-id> --reason "Investigating update failures"
barrel release lift <release-id>
```

These commands work with an owner session or a Service Token for the project.
Service Tokens need `release:manage` for these commands; newly issued tokens
include it. Replace an older creation-only token if it needs rollout access.
Use `--project-id` or the configuration default. Hold stops new selections; Lift
resumes at the existing percentage. Lowering the percentage does not recall
installations already selected for an update.

By default a command reads the configuration version once before changing it.
If another actor changes it meanwhile, the server rejects the stale write instead
of overwriting it. Automation can pass `--expected-version <n>` explicitly, and
`--idempotency-key <key>` to replay a particular action. Keep that version and key
for retries of the same action. Controls do not retry automatically.
`--dry-run` performs no writes; it reads the current version unless supplied.
`--output json` is available for all controls. There are no interactive confirmations.

## Configuration

| Setting | Default | Purpose |
| --- | --- | --- |
| `BARREL_SERVICE_TOKEN` | Required unless signed in | CI/automation credential. Never read from `barrel.jsonc`. |
| `projectId` (`barrel.jsonc`) | None | Default `--project-id`, flag-overridable. |
| `defaultChannel` (`barrel.jsonc`) | None | Default `--channel`, flag-overridable. |

Commit a `barrel.jsonc` next to where you run `barrel` to avoid repeating
flags that don't change release to release. Project and channel values are the
IDs from your console, not their display names:

```jsonc
{
  "projectId": "01234567-89ab-7def-8123-456789abcdef",
  "defaultChannel": "01234567-89ab-7def-8123-456789abcdee"
}
```

## Server retry instructions

Release creation retries network failures and server errors up to three attempts.
For server errors, a valid `Retry-After` delay or HTTP date is a minimum wait.
Waits longer than 30 seconds return an error with the retry instruction so the
caller can reschedule the command. Client errors, including HTTP 429, are not
retried automatically; their retry instruction is included in the error output.

## Exit codes

| Code | Meaning |
| --- | --- |
| `0` | Success |
| `1` | Generic/unexpected error |
| `2` | Config or validation error |
| `3` | API/network error |

## License

[Apache-2.0](LICENSE). Third-party dependency licenses are listed in
[THIRD_PARTY_LICENSES.md](THIRD_PARTY_LICENSES.md).

See [CONTRIBUTING.md](CONTRIBUTING.md) to contribute, and
[CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md) for community standards.
