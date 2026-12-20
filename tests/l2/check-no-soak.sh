#!/usr/bin/env bash
# Fails when a CI file sets NOVA_L2_SOAK, NOVA_L2_WEAR or NOVA_L2_R7_MAIN (m1-firmware-integration 8.6, owner decision
# 2026-12-11; the R7 comparison with `main` of m2-ota-not-while-charging 6.7, owner decision 2026-12-20).
# The long soaks (tests/l2/test_isolation.py, test_pause_flood.py, the 600 s churn and the erase storm of
# test_flash_churn.py, the wear run) and the one-off R7 comparison with `main` (test_stream_heap.py) are manual local runs: no workflow and not tests/l2/ci-run.sh may switch them on,
# not even the nightly. Run by ci.yml on every push.
# Usage: tests/l2/check-no-soak.sh [file...]   (default: the workflows, local actions and the shell scripts of tests/l2)
# Comments are ignored (they document the rule), any other mention fails, set or not: a flag has no reason to
# appear in CI. NOVA_L2_WEAR_WRITES is only a length and is allowed.
set -euo pipefail
root=$(cd "$(dirname "$0")/../.." && pwd)
self=$(basename "$0")
files=("$@")
if [ ${#files[@]} -eq 0 ]; then
  shopt -s nullglob globstar
  for f in "$root"/.github/workflows/*.yml "$root"/.github/workflows/*.yaml "$root"/.github/actions/**/*.yml \
           "$root"/.github/actions/**/*.yaml "$root"/tests/l2/*.sh; do
    [ "$(basename "$f")" = "$self" ] || files+=("$f")
  done
  [ -f "$root/.github/workflows/ci.yml" ] && [ -f "$root/tests/l2/ci-run.sh" ] \
    || { echo "FAIL: ci.yml or ci-run.sh not found, the check would scan nothing" >&2; exit 2; }
fi
bad=0
for f in "${files[@]}"; do
  hits=$(sed -E 's/^[[:space:]]*#.*//; s/[[:space:]]#.*$//' "$f" | grep -nE 'NOVA_L2_(SOAK|WEAR|R7_MAIN)\b' || true)
  if [ -n "$hits" ]; then
    echo "FAIL: $f mentions NOVA_L2_SOAK, NOVA_L2_WEAR or NOVA_L2_R7_MAIN outside a comment (long soaks and the R7 comparison never run in CI):" >&2
    echo "$hits" >&2
    bad=1
  fi
done
[ "$bad" = 0 ] && echo "ok: no CI file sets NOVA_L2_SOAK, NOVA_L2_WEAR or NOVA_L2_R7_MAIN (${#files[@]} files checked)"
exit "$bad"
