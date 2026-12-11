# Changelog

## 0.1.0-beta.2

- Register and inspect externally distributed releases without rollout or eligibility controls.
- Promote release registrations between channels and delete registrations from the CLI.
- Harden npm/Homebrew publication and add checksum-verified shell and PowerShell installers.

## 0.1.0-beta.1

Initial early-access beta. APIs and supported installation paths may change
before the stable release. See the README for setup and platform requirements.

Release registration supports multiple artifacts from JSON files or stdin and an
atomic initial ramp percentage. Ramp, Hold and Lift commands work from local
sessions and project-scoped CI credentials.
