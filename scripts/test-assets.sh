#!/usr/bin/env bash
set -euo pipefail

scripts=$(cd "$(dirname "$0")" && pwd)
temporary=$(mktemp -d)
trap 'rm -rf "$temporary"' EXIT
mkdir -p "$temporary/assets" "$temporary/package" "$temporary/bin"
printf test > "$temporary/assets/barrel-cli-test.tar.gz"
openssl dgst -sha256 -r "$temporary/assets/barrel-cli-test.tar.gz" > "$temporary/assets/barrel-cli-test.tar.gz.sha256"
version=$(cargo metadata --format-version=1 --no-deps | jq -er '.packages[0].version')
jq -n --arg version "$version" '{name:"@barrel-kit/cli",version:$version}' > "$temporary/package/package.json"
tar -czf "$temporary/assets/barrel-cli-npm-package.tar.gz" -C "$temporary" package
printf 'sha256 "test"\nsha256 "test"\nsha256 "test"\nsha256 "test"\n' > "$temporary/assets/barrel.rb"
printf test > "$temporary/assets/sha256.sum"
printf test > "$temporary/assets/barrel-cli-installer.sh"
printf test > "$temporary/assets/barrel-cli-installer.ps1"

for installer in barrel-cli-installer.sh barrel-cli-installer.ps1; do
  (cd "$temporary/assets" && openssl dgst -sha256 -r "$installer") > "$temporary/assets/$installer.sha256"
done

jq -n --arg tag "v$version" '{announcement_tag:$tag,releases:[{}],artifacts:{"barrel-cli-test.tar.gz":{kind:"executable-zip",target_triples:["test"]},"barrel-cli-test.tar.gz.sha256":{kind:"checksum"},"barrel-cli-npm-package.tar.gz":{kind:"installer"},"barrel.rb":{kind:"installer"},"sha256.sum":{kind:"unified-checksum"}}}' > "$temporary/assets/dist-manifest.json"

cp "$temporary/assets/dist-manifest.json" "$temporary/plan.json"
export DIST_TEST_PLAN="$temporary/plan.json"
export PATH="$temporary/bin:$PATH"
cat > "$temporary/bin/dist" <<'MOCK'
#!/usr/bin/env bash
set -euo pipefail
cat "$DIST_TEST_PLAN"
MOCK
chmod +x "$temporary/bin/dist"

bash "$scripts/check-assets.sh" "$temporary/assets" "v$version"
printf unexpected > "$temporary/assets/unapproved.txt"

if bash "$scripts/check-assets.sh" "$temporary/assets" "v$version" > "$temporary/output" 2>&1; then
  echo 'Accepted unexpected assets' >&2
  exit 1
fi

grep -Fq 'unexpected assets' "$temporary/output"
rm "$temporary/assets/unapproved.txt"
printf changed > "$temporary/assets/barrel-cli-test.tar.gz"

if bash "$scripts/check-assets.sh" "$temporary/assets" "v$version" > "$temporary/output" 2>&1; then
  echo 'Accepted altered archive' >&2
  exit 1
fi

grep -Fq 'Checksum mismatch' "$temporary/output"
printf test > "$temporary/assets/barrel-cli-test.tar.gz"
jq 'del(.artifacts["barrel-cli-test.tar.gz"])' "$temporary/plan.json" > "$temporary/assets/dist-manifest.json"

if bash "$scripts/check-assets.sh" "$temporary/assets" "v$version" > "$temporary/output" 2>&1; then
  echo 'Accepted an incomplete native target matrix' >&2; exit 1
fi

grep -Fq 'Native target matrix differs' "$temporary/output"
cp "$temporary/plan.json" "$temporary/assets/dist-manifest.json"

for installer in barrel-cli-installer.sh barrel-cli-installer.ps1; do
  mv "$temporary/assets/$installer" "$temporary/$installer"

  if bash "$scripts/check-assets.sh" "$temporary/assets" "v$version" > "$temporary/output" 2>&1; then
    echo "Accepted missing installer: $installer" >&2
    exit 1
  fi

  grep -Eq 'No such file|Checksum mismatch' "$temporary/output"
  mv "$temporary/$installer" "$temporary/assets/$installer"
done

printf 'Six asset-boundary scenarios passed\n'
