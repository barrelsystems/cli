#!/usr/bin/env bash
set -euo pipefail

manifest=${1:?Usage: build-installers.sh manifest output-directory}
output=${2:?Usage: build-installers.sh manifest output-directory}
scripts=$(cd "$(dirname "$0")" && pwd)
temporary=$(mktemp -d)
trap 'rm -rf "$temporary"' EXIT
version=$(jq -er '.announcement_tag | capture("^v(?<version>[0-9]+\\.[0-9]+\\.[0-9]+(-[a-zA-Z0-9.]+)?)$").version' "$manifest")

for target in aarch64-apple-darwin x86_64-apple-darwin aarch64-unknown-linux-gnu x86_64-unknown-linux-gnu x86_64-pc-windows-msvc; do
    extension=tar.gz
    [[ "$target" != *windows* ]] || extension=zip
    archive="barrel-cli-$target.$extension"
    hash=$(jq -er --arg archive "$archive" --arg target "$target" \
        '.artifacts[$archive] | select(.kind == "executable-zip" and .target_triples == [$target]) | .checksums.sha256 | select(type == "string" and test("^[a-f0-9]{64}$"))' "$manifest")

    case "$target" in
        aarch64-apple-darwin) platform='Darwin-arm64' ;;
        x86_64-apple-darwin) platform='Darwin-x86_64' ;;
        aarch64-unknown-linux-gnu) platform='Linux-aarch64|Linux-arm64' ;;
        x86_64-unknown-linux-gnu) platform='Linux-x86_64' ;;
        x86_64-pc-windows-msvc) windows_hash=$hash; continue ;;
    esac

    printf '        %s) archive=%s; expected=%s ;;\n' "$platform" "$archive" "$hash" >> "$temporary/archives"
done

awk -v version="$version" -v archives="$temporary/archives" '
    $0 == "@UNIX_ARCHIVES@" { while ((getline entry < archives) > 0) print entry; next }
    { gsub(/@VERSION@/, version); print }
' "$scripts/install.sh.in" > "$temporary/barrel-cli-installer.sh"
sed -e "s/@VERSION@/$version/g" -e "s/@WINDOWS_SHA256@/$windows_hash/g" \
    "$scripts/install.ps1.in" > "$temporary/barrel-cli-installer.ps1"
mkdir -p "$output"

for installer in barrel-cli-installer.sh barrel-cli-installer.ps1; do
    cp "$temporary/$installer" "$output/$installer"
    (cd "$output" && openssl dgst -sha256 -r "$installer") > "$output/$installer.sha256"
done
