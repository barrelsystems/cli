#!/usr/bin/env bash
set -euo pipefail

assets=$(cd "${1:?Usage: test-installers.sh directory}" && pwd)
scripts=$(cd "$(dirname "$0")" && pwd)
temporary=$(mktemp -d)
trap 'rm -rf "$temporary"' EXIT
version=$(cargo metadata --format-version=1 --no-deps | jq -er '.packages[0].version')

if [[ -f "$assets/dist-manifest.json" ]]; then
  bash "$scripts/build-installers.sh" "$assets/dist-manifest.json" "$temporary/generated"
  cmp "$assets/barrel-cli-installer.sh" "$temporary/generated/barrel-cli-installer.sh"
  cmp "$assets/barrel-cli-installer.ps1" "$temporary/generated/barrel-cli-installer.ps1"
  jq 'del(.artifacts[].checksums)' "$assets/dist-manifest.json" > "$temporary/missing-hashes.json"

  if bash "$scripts/build-installers.sh" "$temporary/missing-hashes.json" "$temporary/invalid"; then
    echo 'Installer generation accepted missing archive hashes' >&2
    exit 1
  fi

  [[ ! -e "$temporary/invalid" ]]
fi

export BARREL_NO_UPDATE_CHECK=1
export BARREL_INSTALL_DIR="$temporary/installed"
export BARREL_TEST_ASSETS="$assets"
export BARREL_TEST_MODE=valid
mkdir "$temporary/scratch" "$temporary/bin"
export TMPDIR="$temporary/scratch"

case "$(uname -s)" in
  MINGW*|MSYS*|CYGWIN*)
    export BARREL_TEST_VERSION="$version"
    BARREL_INSTALL_DIR=$(cygpath -am "$temporary/installed")
    BARREL_TEST_ASSETS=$(cygpath -am "$assets")
    TEMP=$(cygpath -am "$temporary/scratch")
    export TEMP TMP="$TEMP"
    powershell.exe -NoProfile -File "$scripts/test-installers.ps1"
    exit
    ;;
esac

cat > "$temporary/bin/curl" <<'MOCK'
#!/bin/sh
set -eu
url=''
output=''

while [ "$#" -gt 0 ]; do
  case "$1" in
    https://github.com/barrelsystems/cli/releases/download/*) url=$1 ;;
    -o) shift; output=$1 ;;
  esac
  shift
done

[ -n "$url" ] && [ -n "$output" ]

case "$BARREL_TEST_MODE" in
  missing) exit 22 ;;
  interrupted) printf incomplete > "$output"; exit 18 ;;
  *) cp "$BARREL_TEST_ASSETS/${url##*/}" "$output" ;;
esac
MOCK
chmod +x "$temporary/bin/curl"
export PATH="$temporary/bin:$PATH"
installer="$assets/barrel-cli-installer.sh"
sh "$installer"
[[ $("$BARREL_INSTALL_DIR/barrel" --version) == "barrel $version" ]]
"$BARREL_INSTALL_DIR/barrel" --help > /dev/null
cp "$BARREL_INSTALL_DIR/barrel" "$temporary/original"

for mode in missing interrupted; do
  export BARREL_TEST_MODE="$mode"

  if sh "$installer" > "$temporary/output" 2>&1; then
    echo "Installer accepted $mode download" >&2
    exit 1
  fi

  cmp "$temporary/original" "$BARREL_INSTALL_DIR/barrel"
  [[ -z $(ls -A "$temporary/scratch") ]]
done

mkdir "$temporary/corrupt" "$temporary/payload"

for archive in "$assets"/barrel-cli-*.tar.gz; do
  root=$(basename "$archive" .tar.gz)
  mkdir -p "$temporary/payload/$root"
  printf test > "$temporary/payload/$root/barrel"
  tar -czf "$temporary/corrupt/$(basename "$archive")" -C "$temporary/payload" "$root"
done

export BARREL_TEST_MODE=valid
export BARREL_TEST_ASSETS="$temporary/corrupt"

if sh "$installer" > "$temporary/output" 2>&1; then
  echo 'Installer accepted a modified archive' >&2
  exit 1
fi

grep -q 'checksum mismatch' "$temporary/output"
cmp "$temporary/original" "$BARREL_INSTALL_DIR/barrel"
[[ -z $(ls -A "$temporary/scratch") ]]
export BARREL_TEST_ASSETS="$assets"
mkdir "$temporary/restricted"

# Keep the environment realistic while exercising macOS's shasum-only path.
for tool in uname tar gzip mktemp rm cp mkdir chmod mv shasum; do
  if command -v "$tool" > /dev/null 2>&1; then
    ln -s "$(command -v "$tool")" "$temporary/restricted/$tool"
  fi
done

cp "$temporary/bin/curl" "$temporary/restricted/curl"

if [[ -e "$temporary/restricted/shasum" ]]; then
  PATH="$temporary/restricted" /bin/sh "$installer"
  cmp "$temporary/original" "$BARREL_INSTALL_DIR/barrel"
  rm "$temporary/restricted/shasum"
fi

if PATH="$temporary/restricted" /bin/sh "$installer" > "$temporary/output" 2>&1; then
  echo 'Installer accepted a missing checksum tool' >&2
  exit 1
fi

grep -q 'required to verify' "$temporary/output"
cmp "$temporary/original" "$BARREL_INSTALL_DIR/barrel"
[[ -z $(ls -A "$temporary/scratch") ]]
printf 'Standalone installer success and failure checks passed\n'
