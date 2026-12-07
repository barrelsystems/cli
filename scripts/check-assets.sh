#!/usr/bin/env bash
set -euo pipefail

directory=${1:?Usage: check-assets.sh directory tag}
tag=${2:?Usage: check-assets.sh directory tag}
manifest="$directory/dist-manifest.json"
temporary=$(mktemp -d)
trap 'rm -rf "$temporary"' EXIT
jq -e --arg tag "$tag" '.announcement_tag == $tag and (.releases | length == 1)' "$manifest" > /dev/null
metadata=$(cargo metadata --format-version=1 --no-deps)
version=$(jq -er '.packages[0].version' <<< "$metadata")
name=$(jq -er '.packages[0].name' <<< "$metadata")
[[ "$tag" == "v$version" ]] || { echo 'Tag differs from Cargo package version' >&2; exit 1; }

# Recompute from the checkout: an incomplete build manifest cannot redefine required targets.
dist manifest --artifacts=all --tag "$tag" --output-format=json --no-local-paths > "$temporary/plan.json"
jq -r '[.artifacts[] | select(.kind == "executable-zip") | .target_triples[]] | unique[]' "$temporary/plan.json" > "$temporary/planned-targets"
jq -r '[.artifacts[] | select(.kind == "executable-zip") | .target_triples[]] | unique[]' "$manifest" > "$temporary/built-targets"
cmp "$temporary/planned-targets" "$temporary/built-targets" || { echo 'Native target matrix differs from configuration' >&2; exit 1; }
jq -er '.artifacts | keys[]' "$temporary/plan.json" > "$temporary/expected"
printf '%s\n' dist-manifest.json barrel-cli-installer.sh barrel-cli-installer.ps1 barrel-cli-installer.sh.sha256 barrel-cli-installer.ps1.sha256 >> "$temporary/expected"

while IFS= read -r archive; do
  [[ "$archive" == "$(basename "$archive")" ]] || { echo 'Invalid artifact path' >&2; exit 1; }
  actual=$(openssl dgst -sha256 -r "$directory/$archive" | cut -d ' ' -f 1)
  read -r recorded _ < "$directory/$archive.sha256"
  [[ "$actual" == "$recorded" ]] || { echo "Checksum mismatch: $archive" >&2; exit 1; }
done < <(jq -r '.artifacts | to_entries[] | select(.value.kind == "executable-zip" or .value.kind == "source-tarball") | .key' "$manifest")

tar -xOzf "$directory/$name-npm-package.tar.gz" package/package.json > "$temporary/package.json"
jq -e --arg version "$version" '.name == "@barrel-kit/cli" and .version == $version' "$temporary/package.json" > /dev/null
[[ $(grep -c 'sha256 "' "$directory/barrel.rb") -eq 4 ]] || { echo 'Homebrew formula is missing target checksums' >&2; exit 1; }

for installer in barrel-cli-installer.sh barrel-cli-installer.ps1; do
  actual=$(openssl dgst -sha256 -r "$directory/$installer" | cut -d ' ' -f 1)
  read -r recorded _ < "$directory/$installer.sha256"
  [[ "$actual" == "$recorded" ]] || { echo "Checksum mismatch: $installer" >&2; exit 1; }
done

while IFS= read -r target; do

  rm -f "$directory/$target-dist-manifest.json"
done < <(jq -r '[.artifacts[] | select(.kind == "executable-zip") | .target_triples[]] | unique[]' "$manifest")

find "$directory" -mindepth 1 -maxdepth 1 -exec basename '{}' \; | LC_ALL=C sort > "$temporary/actual"
LC_ALL=C sort -o "$temporary/expected" "$temporary/expected"
cmp "$temporary/expected" "$temporary/actual" || { echo 'Release contains missing or unexpected assets' >&2; exit 1; }
