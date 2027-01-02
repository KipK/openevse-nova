#!/usr/bin/env bash
# Run locally the CI jobs that the changed files concern, before a merge or a push to main.
# Mirrors .github/workflows/ci.yml and firmware.yml (push job): change them together.
#
# Usage: tools/check.sh [--list] [--all] [--since <ref>] [area...]
#   Without an area: compares the tree (uncommitted and untracked files included) with the merge
#   base of <ref> (default origin/main) and picks the areas; --all takes every area.
#   Areas: soak host api relay ui usb firmware l2 help      --list prints the areas and stops
#
# Phase 1, in parallel: host then api (one cargo target dir), relay then ui then usb, soak then help.
# Phase 2: the firmware images, lint and guard. Phase 3: the L2 push smokes, alone on the
# machine (their RAPI timing suffers from other load).
# Logs: target/check/<area>.log. Exit 0 only when every area passed. Stops before the L2 when
# an earlier phase failed. Never flashes, pushes or touches a unit.
set -uo pipefail
root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd); cd "$root" || exit 2
all_areas="soak host api relay ui usb firmware l2 help"
since=origin/main; list=; areas=
while [ $# -gt 0 ]; do
  case "$1" in
    --list) list=1 ;;
    --all) areas=$all_areas ;;
    --since) since=${2:?--since needs a ref}; shift ;;
    soak|host|api|relay|ui|usb|firmware|l2|help) areas="$areas $1" ;;
    -h|--help) sed -n '2,16p' "$0"; exit 0 ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
  shift
done

if [ -z "$areas" ]; then
  base=$(git merge-base "$since" HEAD) || { echo "no merge base with $since" >&2; exit 2; }
  files=$( { git diff --name-only "$base"; git ls-files --others --exclude-standard; } | sort -u)
  [ -n "$files" ] || { echo "nothing changed since $since"; exit 0; }
  hit() { grep -qE "$1" <<<"$files"; }
  # The firmware does not compile the crates' own tests: they do not count for it.
  fw=$(grep -vE '^crates/[^/]+/tests/' <<<"$files" \
    | grep -E '^(firmware/|crates/|tools/nova-nvs/|partitions/|\.github/workflows/firmware\.yml)')
  areas=soak
  # Host tests also read firmware sources, the contract, the UI assets and the workflows.
  hit '^(crates/|tools/(ui-size|release|release-test)\.sh$|usb-page/site-files\.sh$|tools/nova-nvs/|firmware/|partitions/|api/|tests/|Cargo\.|rust-toolchain|\.cargo/|\.github/)' && areas="$areas host"
  hit '^(crates/|api/|Cargo\.|rust-toolchain)' && areas="$areas api"
  hit '^tools/nova-rapi-relay/' && areas="$areas relay"
  hit '^(web-ui/|api/|firmware/esp32/ui/)' && areas="$areas ui"
  hit '^usb-page/' && areas="$areas usb"
  [ -n "$fw" ] && areas="$areas firmware l2"
  hit '^(tests/l2/|tools/nova-rapi-relay/)' && areas="$areas firmware l2"
  hit '^docs/' && areas="$areas help"
fi
want() { case " $areas " in *" $1 "*) return 0 ;; esac; return 1; }
echo "areas:$(for a in $all_areas; do want "$a" && printf ' %s' "$a"; done)"
[ -n "$list" ] && exit 0

# shellcheck disable=SC1091
[ -f "$HOME/.cargo/env" ] && . "$HOME/.cargo/env"
logs="$root/target/check"; mkdir -p "$logs"; rm -f "$logs"/*.log "$logs"/*.rc

do_soak() { tests/l2/check-no-soak.sh; }
do_help() { node web-ui/scripts/help.mjs && node web-ui/scripts/guides.mjs; } # the job of docs.yml
do_host() {
  tools/release-test.sh && cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings \
    && tools/ui-size.sh "$since" --workspace && RUSTDOCFLAGS='-D warnings' cargo doc --workspace --no-deps
}
do_api() {
  # The handler tests write the samples: one left by an older tree would be judged by today's contract.
  rm -rf "${CARGO_TARGET_DIR:-$root/target}/api-samples"
  cargo test -p api --test handlers && api/check.sh --require-samples
}
do_relay() {
  cd tools/nova-rapi-relay || return 1
  [ -x .venv/bin/pytest ] || { python3 -m venv .venv && .venv/bin/pip install -q pytest; } || return 1
  .venv/bin/pytest -q
}
ui_assets() { cat firmware/esp32/ui/* | sha256sum; ls firmware/esp32/ui; }
do_ui() {
  local before; before=$(ui_assets)
  (
    cd web-ui || exit 1
    export TZ=UTC # like the runners: a test that leans on the zone of this machine fails here too
    # `npm ci` only when the lock file changed since the last one.
    if ! cmp -s package-lock.json node_modules/.check-lock; then
      npm ci && cp package-lock.json node_modules/.check-lock || exit 1
    fi
    npm run check && npm test && npm run fixtures:check && npm run build \
      && npx playwright install --only-shell chromium && npm run test:e2e -- --project=chromium
  ) || return 1
  [ "$before" = "$(ui_assets)" ] || { echo "the build changed firmware/esp32/ui: commit the rebuilt assets"; return 1; }
  [ "$(ls firmware/esp32/ui | tr '\n' ' ')" = "app.js apple-touch-icon.png icon-512.png index.html manifest.webmanifest success.html " ]
}
do_usb() {
  cd usb-page || return 1
  if ! cmp -s package-lock.json node_modules/.check-lock; then
    npm ci && cp package-lock.json node_modules/.check-lock || return 1
  fi
  npm run check && npm test && npx playwright install --only-shell chromium && npm run test:e2e
}
do_firmware() {
  # shellcheck disable=SC1091
  . "$HOME/export-esp.sh"
  export NOVA_SNTP_PORT=12123 # the SNTP port of the L2 responder; release images ignore it
  (cd firmware/esp32 && cargo fmt --check) || return 1
  local image
  for image in "release esp32" "test esp32s3" "emu esp32"; do
    # shellcheck disable=SC2086
    NOVA_LINT=1 firmware/esp32/build.sh $image && firmware/esp32/build.sh $image || return 1
  done
  firmware/esp32/build.sh test esp32 && firmware/esp32/check-guard.sh
}
do_l2() {
  export PATH="$HOME/.local/bin:$PATH"
  L2_CHIP=esp32s3 tests/l2/ci-run.sh nova pull && L2_CHIP=esp32s3 tests/l2/ci-run.sh nova smoke-pr \
    && L2_CHIP=esp32 tests/l2/ci-run.sh nova smoke
}

failed=
run() { # one area, in a subshell, its output in its log
  local t0=$SECONDS rc
  (set -e; "do_$1") >"$logs/$1.log" 2>&1 </dev/null; rc=$?
  echo "$rc" >"$logs/$1.rc"
  if [ "$rc" = 0 ]; then echo "ok    $1 ($((SECONDS - t0)) s)"
  else echo "FAIL  $1 ($((SECONDS - t0)) s), see target/check/$1.log"; tail -n 15 "$logs/$1.log" | sed 's/^/      /'; fi
}
lane() { for a in "$@"; do want "$a" && run "$a"; done; }
collect() { for a in "$@"; do want "$a" && [ "$(cat "$logs/$a.rc" 2>/dev/null)" != 0 ] && failed="$failed $a"; done; }

lane host api & lane relay ui usb & lane soak help & wait
collect soak host api relay ui usb help
lane firmware; collect firmware
if want l2; then
  if [ -n "$failed" ]; then echo "skip  l2 (failed:$failed)"; else lane l2; collect l2; fi
fi
[ -z "$failed" ] || { echo "FAILED:$failed"; exit 1; }
echo "all passed in $SECONDS s"
