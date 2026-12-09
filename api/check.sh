#!/usr/bin/env bash
# API contract check (OpenSpec change m1-api-v1, task 1.2).
#
# Usage: api/check.sh [SAMPLES_DIR] [--require-samples]
#   SAMPLES_DIR defaults to $CARGO_TARGET_DIR/api-samples (target/api-samples without it). Each file there is named
#   <Schema>__<case>.json and is validated against #/components/schemas/<Schema>.
#   The API host tests write these files (task 3.3). Until they exist the directory is
#   absent or empty, which passes with a note; pass --require-samples to make it fail.
#
# Steps:
#   1. Lint api/openapi.yaml with Redocly CLI (pinned, run through npx; ruleset
#      recommended-strict, see api/redocly.yaml and api/.redocly.lint-ignore.yaml).
#   2. Validate every example in the document, and every sample, with api/check.py in a
#      local venv (api/.venv, gitignored) built from the hash-pinned api/requirements.txt.
#
# Needs node >= 22.12 (npx) and python3 >= 3.10. Installs nothing globally: npx uses its
# cache, Python packages go to api/.venv. The first run needs network access.
set -euo pipefail

REDOCLY_CLI_VERSION=2.87.0

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
root="$(dirname "$here")"
target="${CARGO_TARGET_DIR:-$root/target}"
[[ "$target" = /* ]] || target="$root/$target"
samples="$target/api-samples"
require=()
for arg in "$@"; do
  case "$arg" in
    --require-samples) require=(--require-samples) ;;
    -*) echo "unknown option: $arg" >&2; exit 2 ;;
    *) samples="$arg" ;;
  esac
done

command -v npx >/dev/null || { echo "check.sh: npx not found (install Node.js >= 22.12)" >&2; exit 2; }
command -v python3 >/dev/null || { echo "check.sh: python3 not found" >&2; exit 2; }

echo "== lint (@redocly/cli@$REDOCLY_CLI_VERSION)"
(cd "$here" && npx --yes "@redocly/cli@$REDOCLY_CLI_VERSION" lint openapi.yaml --config redocly.yaml)

venv="$here/.venv"
stamp="$venv/requirements.txt"
if ! cmp -s "$here/requirements.txt" "$stamp"; then
  echo "== creating $venv"
  python3 -m venv --clear "$venv"
  "$venv/bin/pip" install --quiet --disable-pip-version-check --require-hashes --only-binary=:all: \
    -r "$here/requirements.txt"
  cp "$here/requirements.txt" "$stamp"
fi

echo "== examples and samples"
"$venv/bin/python" -I "$here/check.py" "$here/openapi.yaml" "$samples" "${require[@]}"
