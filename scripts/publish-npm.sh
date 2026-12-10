#!/usr/bin/env bash
set -euo pipefail

archive=${1:?Usage: publish-npm.sh archive package version}
archive="$(cd "$(dirname "$archive")" && pwd)/$(basename "$archive")"
package=${2:?Usage: publish-npm.sh archive package version}
version=${3:?Usage: publish-npm.sh archive package version}
temporary=$(mktemp -d)
trap 'rm -rf "$temporary"' EXIT
integrity="sha512-$(openssl dgst -sha512 -binary "$archive" | openssl base64 -A)"

if npm view "$package@$version" dist.integrity --json > "$temporary/result" 2> "$temporary/error"; then
  [[ $(jq -er 'select(type == "string")' "$temporary/result") == "$integrity" ]] || { echo 'Published package differs; use a new version' >&2; exit 1; }
else
  # Do not interpret an authentication or transport failure as an available version.
  jq -e '.error.code == "E404"' "$temporary/result" > /dev/null || { cat "$temporary/error" >&2; exit 1; }
  # Early access is the supported default; the version still identifies a prerelease.
  npm publish "$archive" --access public --provenance --ignore-scripts --tag latest
fi

npm view "$package@$version" dist.integrity --json > "$temporary/published"
[[ $(jq -er 'select(type == "string")' "$temporary/published") == "$integrity" ]] || { echo 'Published package integrity does not match' >&2; exit 1; }
