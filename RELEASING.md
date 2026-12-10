# Releasing

## Preparation

Release workflows use the repository toolchain plus Bash, GitHub CLI, jq, tar and OpenSSL.
Run `shellcheck scripts/*.sh` and `bash scripts/test-release.sh` before publication.

1. Update the package version, SDK reporting version where applicable, and changelog in a reviewed PR.
2. Keep product/package names unchanged for prereleases; keep prerelease identifiers in version metadata.
3. Run the repository CI and package checks. Record actual native-install coverage without treating an untested platform as verified.
4. Merge the reviewed changes. Select that exact commit for an immutable `v<version>` tag.
5. Obtain explicit publication approval before pushing the tag. The tag starts the release workflow.

## Repository setup

Configure a `release` GitHub environment with the intended reviewers and permitted
version tags before the first release. A workflow environment name alone does not
require approval. Ensure the selected reviewer policy works for the maintainers.
Enable immutable GitHub Releases before publishing. Publishing actions have
separate permissions from ordinary PR checks.

Each SDK and the CLI versions independently. Release only packages affected by a
change; compatibility follows the supported API/protocol, not matching version
numbers across repositories. The shared beta launch version does not establish
a lockstep release train.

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
generate npm and Homebrew installers from those exact artifacts. First-party
standalone installers are generated from the resulting manifest. Publication
approvals and registry authentication stay in the Release workflow.

The native matrix covers macOS ARM64/x64, Windows x64 MSVC and Linux ARM64/x64 GNU.
Linux runners use Ubuntu 22.04; record the resulting glibc minimum from complete
build manifests rather than assuming compatibility with every Linux distribution.
Alpine/musl and Windows ARM64 are not advertised as verified targets.
Native desktop install/relaunch testing is distinct from CI executable smoke checks.

The Rust package has `publish = false`: no CLI crate is published on crates.io.
The npm package is `@barrel-kit/cli`; its generated installer downloads the native
executable. Its wrapper also works with lifecycle scripts disabled.

Configure npm trusted publishing for `barrelsystems/cli`, `release.yml`, environment
`release`, after completing package bootstrap as the npm organization owner.
Supported releases, including early access, use npm’s `latest` dist-tag so
versionless installation selects the current CLI. Prerelease identity stays in
the package version.

Create the public `barrelsystems/homebrew-tap` repository before publication.
`HOMEBREW_TAP_TOKEN` must be limited to contents writes on that tap, not the product
repositories. The workflow installs the generated formula before pushing it.
The formula/executable remain `barrel` during beta. Official Homebrew catalog
acceptance is separate; our tap does not promise setup-free `brew install barrel`.

Before release, run `cargo test`, `cargo clippy --all-targets -- -D warnings`,
`dist build --artifacts=local --target <target>`, and the Distribution workflow.
No paid publisher-signing identity is required by this pipeline. Test the actual
installation experience before claiming Gatekeeper/SmartScreen behavior.

## First-party installer URLs

The public `/install.sh` and `/install.ps1` endpoints serve the first-party
installers maintained in `scripts/install.sh.in` and `scripts/install.ps1.in`.
`build-installers.sh` pins their version and every archive's SHA-256 from the
release manifest. Missing or malformed identities stop generation. It never
rebuilds native binaries or changes an existing release.

Both installers require verification before extraction or execution. Unix uses
`sha256sum` or `shasum`; Windows uses `Get-FileHash`. Replacement is staged beside
the installed executable. Failed downloads, verification and staging preserve
the existing installation. Shell profiles and persistent PATH settings are not
modified. The installed CLI continues to own Barrel's logo, color and motion.

For an existing published version, download its `dist-manifest.json`, verify its
identity against the immutable release, then run:

```sh
bash scripts/build-installers.sh ./dist-manifest.json ./installers
```

Update the website's two public scripts together in a reviewed change, comparing
them byte-for-byte with the generated outputs. Future releases attach both
scripts and their checksums to GitHub Releases. Do not add assets to an already
immutable release or move its tag. Updating the endpoints does not republish
packages or change native binaries.

The Distribution workflow tests generated installers on all five native targets
in disposable directories. Tests cover installation, modified archives, failed
and interrupted downloads, existing-binary preservation and verification-tool
failure. Unix additionally exercises the shasum fallback. Test downloads use
mocks; installers only fetch their pinned public HTTPS release URLs.

After the website deploys, manually run **Verify published installation** with
the expected published version. It exercises the real domain endpoints on every
native target and the public tap on macOS, without publishing or changing a tag.
The separate Homebrew job uses a disposable runner's normal installation path.
