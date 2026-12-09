#!/usr/bin/env bash
# Negative checks of the image-kind guard (build.rs, design D13) and of the size gate (build.sh):
# every command below must FAIL, and fail for the expected reason. Exit 0 = all refused.
# Needs: source ~/.cargo/env && . ~/export-esp.sh
set -uo pipefail
cd "$(dirname "$0")"
status=0
expect_refused() { # <reason regex> <description> <env assignment or -> <command...>
  local reason=$1 what=$2 envs=$3; shift 3
  local out rc
  if [ "$envs" = - ]; then out=$(env -u NOVA_IMAGE "$@" 2>&1); else out=$(env -u NOVA_IMAGE "$envs" "$@" 2>&1); fi
  rc=$?
  if [ $rc -ne 0 ] && grep -Eq -- "$reason" <<<"$out"; then
    echo "ok   refused: $what"
  else
    echo "FAIL not refused as expected (exit $rc): $what" >&2
    echo "$out" | tail -5 >&2
    status=1
  fi
}
expect_refused 'image kind guard: test-hooks need NOVA_IMAGE=test or emu' \
  "release build with test-hooks (spec: Release build with hooks)" - \
  cargo build --release --features test-hooks
expect_refused 'image kind guard: test-hooks need NOVA_IMAGE=test or emu' \
  "dev-profile build with test-hooks (a flashable image too)" - \
  cargo build --features test-hooks
expect_refused 'image kind guard: test-hooks need NOVA_IMAGE=test or emu' \
  "NOVA_IMAGE=release with test-hooks" NOVA_IMAGE=release \
  cargo build --release --features test-hooks
expect_refused 'image kind guard: test-hooks need NOVA_IMAGE=test or emu' \
  "release build forced single-core (test images only, src/cores.rs)" - \
  cargo build --release --features force-single-core
expect_refused 'image kind guard: a .feature=.*cfg in the rustflags' \
  "feature switched on through a --cfg in RUSTFLAGS" 'RUSTFLAGS=--cfg feature="test-hooks"' \
  cargo build --release
expect_refused 'image kind guard: emulator-only features .*need NOVA_IMAGE=emu' \
  "emulator console without NOVA_IMAGE=emu (spec: Release build with hooks)" - \
  cargo build --release --features emu-console-uart0
expect_refused 'image kind guard: emulator-only features .*need NOVA_IMAGE=emu' \
  "test image with an emulator workaround (spec: Test image with an emulator workaround)" NOVA_IMAGE=test \
  cargo build --release --features test-hooks,emu-poll-rx
expect_refused 'exceeds the gate of 500000 B' \
  "oversized image with a lowered bound (spec: Oversized image)" NOVA_SIZE_GATE=500000 \
  ./build.sh release esp32
exit $status
