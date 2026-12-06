# Barrel CLI

[![CI](https://github.com/barrelsystems/cli/actions/workflows/ci.yml/badge.svg)](https://github.com/barrelsystems/cli/actions/workflows/ci.yml)
[![License: Apache 2.0](https://img.shields.io/badge/License-Apache_2.0-blue.svg)](LICENSE)

Registers a release with Barrel for a desktop-app artifact your own pipeline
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
signing, and hosting; `barrel` only ever makes one HTTP call to tell Barrel
that a release exists.

## Trust model

Your signing-key custody line stays exactly where it already is. Barrel's
servers never hold a signing key and never host a binary or a manifest —
`barrel` only sends metadata and a checksum of a file that stays wherever
you already put it.


## Install

Install the early-access beta:

```sh
npm install -g @barrel-kit/cli@0.1.0-beta.1
```

Or run without a global installation:

```sh
npx @barrel-kit/cli@0.1.0-beta.1 --help
```

Both use the native executable; Node is needed only for the npm installation path.
For Homebrew during early access:

```sh
brew install barrelsystems/tap/barrel
```

The formula is named `barrel`, with no beta suffix. It lives in our first-party
tap; the short, setup-free `brew install barrel` requires official catalog acceptance.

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
otherwise a permission-restricted local file — that `barrel release create`
then uses automatically; no `BARREL_SERVICE_TOKEN` needed for manual, local
use. `barrel logout` clears local sign-in and attempts server revocation.
If Barrel is unreachable, it warns that remote revocation was not confirmed;
revoke the session from account settings to invalidate any copied bearer.

CI/automation should keep using `BARREL_SERVICE_TOKEN` directly —
`barrel login` is for a developer's own interactive use, not a CI secret.
Set `BARREL_SESSION_FILE` to a path to force file-based session storage and
skip the OS keychain entirely (useful in containers with no keychain
backend).

## Quick start

```sh
export BARREL_SERVICE_TOKEN=brl_service_...

barrel release create \
  --artifact ./dist/MyApp-1.2.3.dmg \
  --platform sparkle \
  --arch arm64 \
  --format dmg \
  --version 1.2.3 \
  --channel stable \
  --project-id proj_abc123 \
  --url https://cdn.example.com/MyApp-1.2.3.dmg
```

Add `--dry-run` to validate everything (config, service token, artifact,
checksum, payload shape) without calling the API. Add `--output json` to get
machine-readable output for scripting.

## Configuration

| Setting | Default | Purpose |
| --- | --- | --- |
| `BARREL_SERVICE_TOKEN` | Required unless signed in | CI/automation credential. Never read from `barrel.jsonc`. |
| `projectId` (`barrel.jsonc`) | None | Default `--project-id`, flag-overridable. |
| `defaultChannel` (`barrel.jsonc`) | None | Default `--channel`, flag-overridable. |

Commit a `barrel.jsonc` next to where you run `barrel` to avoid repeating
flags that don't change release to release:

```jsonc
{
  "projectId": "proj_abc123",
  "defaultChannel": "stable"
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
