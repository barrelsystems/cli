#!/usr/bin/env bash
set -euo pipefail

scripts=$(cd "$(dirname "$0")" && pwd)
temporary=$(mktemp -d)
trap 'rm -rf "$temporary"' EXIT
mkdir -p "$temporary/bin"
printf 'approved archive' > "$temporary/package.tgz"
export NPM_TEST_DIR="$temporary"
export PATH="$temporary/bin:$PATH"
EXPECTED_INTEGRITY="sha512-$(openssl dgst -sha512 -binary "$temporary/package.tgz" | openssl base64 -A)"
export EXPECTED_INTEGRITY

cat > "$temporary/bin/npm" <<'MOCK'
#!/usr/bin/env bash
set -euo pipefail
printf '%s\n' "$*" >> "$NPM_TEST_DIR/commands"

if [[ "$1" == publish ]]; then
  case "$2" in
    /*|./*|../*) ;;
    *) echo 'Ambiguous npm archive path' >&2; exit 1 ;;
  esac

  printf '%s\n' "$EXPECTED_INTEGRITY" > "$NPM_TEST_DIR/integrity"
elif [[ -f "$NPM_TEST_DIR/failure" ]]; then
  cat "$NPM_TEST_DIR/failure"
  exit 1
elif [[ -f "$NPM_TEST_DIR/integrity" ]]; then
  jq -Rs 'rtrimstr("\n")' < "$NPM_TEST_DIR/integrity"
else
  printf '%s\n' '{"error":{"code":"E404"}}'
  exit 1
fi
MOCK
chmod +x "$temporary/bin/npm"
(cd "$temporary" && bash "$scripts/publish-npm.sh" package.tgz @example/cli 0.1.0-beta.1)
grep -Fq -- '--provenance --ignore-scripts --tag latest' "$temporary/commands"
: > "$temporary/commands"
bash "$scripts/publish-npm.sh" "$temporary/package.tgz" @example/cli 0.1.0-beta.1

if grep -q '^publish ' "$temporary/commands"; then echo 'Republished existing version' >&2; exit 1; fi

printf 'changed integrity' > "$temporary/integrity"

if bash "$scripts/publish-npm.sh" "$temporary/package.tgz" @example/cli 0.1.0-beta.1 > /dev/null 2>&1; then
  echo 'Accepted differing registry payload' >&2; exit 1
fi

printf '%s\n' '{"error":{"code":"E401"}}' > "$temporary/failure"
: > "$temporary/commands"

if bash "$scripts/publish-npm.sh" "$temporary/package.tgz" @example/cli 0.1.0-beta.1 > /dev/null 2>&1; then
  echo 'Ignored registry authentication failure' >&2; exit 1
fi

if grep -q '^publish ' "$temporary/commands"; then echo 'Published after authentication failure' >&2; exit 1; fi

printf 'npm publication scenarios passed\n'
