#!/usr/bin/env bash
# Compare the current assets with one git revision. With --workspace, collect the
# report during the normal host suite so the gate only compresses the UI once.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
base=${1:-origin/main}
args=(-p api --test ui_budget)
if [[ ${2:-} == --workspace ]]; then args=(--workspace); fi

scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
export NOVA_UI_BASE_DIR="$scratch/base"
export NOVA_UI_REPORT="$scratch/summary"
# A revision predating the UI has no assets. Never execute code from the base.
if tree=$(git rev-parse --verify --quiet --end-of-options "$base:firmware/esp32/ui"); then
  mkdir "$NOVA_UI_BASE_DIR"
  git archive "$tree" | tar -x -C "$NOVA_UI_BASE_DIR"
fi

status=0
cargo test "${args[@]}" || status=$?
if [[ -f $NOVA_UI_REPORT ]]; then
  cat "$NOVA_UI_REPORT"
  if [[ -n ${GITHUB_STEP_SUMMARY:-} ]]; then cat "$NOVA_UI_REPORT" >>"$GITHUB_STEP_SUMMARY"; fi
elif [[ $status == 0 ]]; then
  echo 'UI budget test produced no report' >&2
  exit 1
fi
exit "$status"
