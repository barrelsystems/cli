# Barrel CLI

[![CI](https://github.com/barrelsystems/cli/actions/workflows/ci.yml/badge.svg)](https://github.com/barrelsystems/cli/actions/workflows/ci.yml)
[![License: Apache 2.0](https://img.shields.io/badge/License-Apache_2.0-blue.svg)](LICENSE)

Register desktop releases and inspect their metadata in Barrel. Keep building,
signing and hosting with your existing tools. The CLI reads your local artifacts
and sends metadata; it does not upload files or change your updater feed.

[Documentation](https://barrel.codes/docs/tools/cli/) · [First release](https://barrel.codes/docs/release-intelligence/first-release/)

## Install

macOS:

```sh
brew install barrelsystems/tap/barrel
```

Linux or macOS without Homebrew:

```sh
curl -fsSL https://barrel.codes/install.sh | sh
```

Windows x64, in PowerShell:

```powershell
irm https://barrel.codes/install.ps1 | iex
```

Or install the early-access beta through npm:

```sh
npm install --global @barrel-kit/cli@0.1.0-beta.1
```

The same package works with pnpm, Yarn and Bun. Standalone installers verify the
archive checksum before installation. [Native downloads](https://github.com/barrelsystems/cli/releases)
are also available; native Windows and Linux compatibility verification remains
in progress. Linux archives require GNU/glibc.

## Register a release

Sign in locally with `barrel login`. In CI, set `BARREL_SERVICE_TOKEN` from your
secret store and use a runner without a saved personal session.

After your pipeline has built, signed and uploaded the artifact:

```sh
barrel release publish \
  --artifact ./dist/MyApp-1.2.3.dmg \
  --platform sparkle --arch arm64 --format dmg \
  --version 1.2.3 \
  --project-id "$BARREL_PROJECT_ID" --channel "$BARREL_CHANNEL_ID" \
  --url https://cdn.example.com/MyApp-1.2.3.dmg \
  --release-notes "Bug fixes and improvements"
```

Open the registered release in the [console](https://console.barrel.codes).
Add `--dry-run` to inspect the request first or `--output json` for automation.
For several builds of one version, use `--artifacts <file>` or stream the JSON
array through `--artifacts -`.

## Learn more

- [Configuration, CI, installation options and command behavior](https://barrel.codes/docs/tools/cli/)
- [Multiple artifacts, signatures and release notes](https://barrel.codes/docs/release-intelligence/first-release/)
- Run `barrel --help` or `barrel release publish --help` for flags.
- [Report a problem](https://github.com/barrelsystems/cli/issues)

## Contribute

See [CONTRIBUTING.md](CONTRIBUTING.md) and [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md).
Licensed under [Apache-2.0](LICENSE); dependency licenses are in
[THIRD_PARTY_LICENSES.md](THIRD_PARTY_LICENSES.md).
