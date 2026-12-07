# Releasing

## Preparation

Release workflows use the repository toolchain plus Bash, GitHub CLI, jq, tar and OpenSSL.
Run `shellcheck scripts/*.sh` and `bash scripts/test-release.sh` before publication.

1. Update the package version, SDK reporting version where applicable, and changelog in a reviewed PR.
2. Keep product/package names unchanged for prereleases; use versions such as `0.1.0-beta.1`.
3. Run the repository CI and package checks. Record actual native-install coverage without treating an untested platform as verified.
4. Merge the reviewed changes. Select that exact commit for an immutable `v<version>` tag.
5. Obtain explicit publication approval before pushing the tag. The tag starts the release workflow.

## Repository setup

Configure a `release` GitHub environment with the intended reviewers and permitted
version tags before the first release. A workflow environment name alone does not
require approval. Ensure the selected reviewer policy works for the maintainers.
Enable immutable GitHub Releases before publishing. Publishing actions have
separate permissions from ordinary PR checks.

## Recovery

Rerun failed jobs from the original run so the built artifacts remain unchanged.
Registry and GitHub checks compare existing payload integrity before treating a
retry as successful. Authentication/network failures stop the workflow; they do
not mean a version is available. Draft releases may receive missing assets, but
published payloads are never replaced. A wrong published payload needs a new
version. Never delete and recreate a version tag to reuse a version number.

Validate the actual public installation commands after publication. Registry
publication and GitHub Releases are separate operations; a successful destination
must not be overwritten because a later destination failed.

## Native downloads and installers

`dist-workspace.toml` configures cargo-dist 0.34.0. The Distribution workflow uses
its documented local/global artifact stages to build five target archives, then
generate npm and Homebrew installers from those exact artifacts. Publication
approvals and registry authentication stay in the Release workflow.

The native matrix covers macOS ARM64/x64, Windows x64 MSVC and Linux ARM64/x64 GNU.
Linux runners use Ubuntu 22.04; record the resulting glibc minimum from complete
build manifests rather than assuming compatibility with every Linux distribution.
Alpine/musl and Windows ARM64 are not advertised as verified targets.
Native desktop install/relaunch testing is distinct from CI executable smoke checks.

The Rust package has `publish = false`: no CLI crate is published on crates.io.
The npm package is `@barrel-kit/cli`; its generated installer downloads the native
executable. With lifecycle scripts disabled, follow the generated wrapper's
instructions or use a native download.

Configure npm trusted publishing for `barrelsystems/cli`, `release.yml`, environment
`release`, after completing package bootstrap as the npm organization owner.
Prereleases use `beta`; stable versions use `latest`.

Create the public `barrelsystems/homebrew-tap` repository before publication.
`HOMEBREW_TAP_TOKEN` must be limited to contents writes on that tap, not the product
repositories. The workflow installs the generated formula before pushing it.
The formula/executable remain `barrel` during beta. Official Homebrew catalog
acceptance is separate; our tap does not promise setup-free `brew install barrel`.

Before release, run `cargo test`, `cargo clippy --all-targets -- -D warnings`,
`dist build --artifacts=local --target <target>`, and the Distribution workflow.
No paid publisher-signing identity is required by this pipeline. Test the actual
installation experience before claiming Gatekeeper/SmartScreen behavior.
