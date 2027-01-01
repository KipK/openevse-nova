#!/usr/bin/env bash
# Negative checks of the image-kind guard (build.rs, design D13) and of the size gate (build.sh):
# every command below must FAIL, and fail for the expected reason; then the default gate of each image,
# and source invariants that must not match. Exit 0 = all refused, all as expected and all absent.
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
expect_refused 'image kind guard: test-hooks need NOVA_IMAGE=test or emu' \
  "release build without the hand-over note (test images only, src/handover_note.rs)" - \
  cargo build --release --features no-handover-note
expect_refused 'image kind guard: test-hooks need NOVA_IMAGE=test or emu' \
  "NOVA_IMAGE=release without the hand-over note" NOVA_IMAGE=release \
  cargo build --release --features no-handover-note
expect_refused 'image kind guard: test-hooks need NOVA_IMAGE=test or emu' \
  "build.sh release with no-handover-note" - \
  ./build.sh release esp32 -- --features no-handover-note
expect_refused 'image kind guard: a .feature=.*cfg in the rustflags' \
  "feature switched on through a --cfg in RUSTFLAGS" 'RUSTFLAGS=--cfg feature="test-hooks"' \
  cargo build --release
expect_refused 'image kind guard: emulator-only features .*need NOVA_IMAGE=emu' \
  "emulator console without NOVA_IMAGE=emu (spec: Release build with hooks)" - \
  cargo build --release --features emu-console-uart0
expect_refused 'image kind guard: emulator-only features .*need NOVA_IMAGE=emu' \
  "test image with an emulator workaround (spec: Test image with an emulator workaround)" NOVA_IMAGE=test \
  cargo build --release --features test-hooks,emu-poll-rx
expect_refused 'image kind guard: fail-boot .*needs NOVA_IMAGE=test' \
  "release build with fail-boot (m1-ota 3.0: a deliberate panic never ships)" - \
  cargo build --release --features fail-boot
expect_refused 'image kind guard: fail-boot .*needs NOVA_IMAGE=test' \
  "NOVA_IMAGE=release with fail-boot" NOVA_IMAGE=release \
  cargo build --release --features fail-boot
expect_refused 'image kind guard: fail-boot .*needs NOVA_IMAGE=test' \
  "emulator image with fail-boot" NOVA_IMAGE=emu \
  cargo build --release --features fail-boot,emu-poll-rx,emu-console-uart0
expect_refused 'image kind guard: NOVA_VERSION_SUFFIX needs NOVA_IMAGE=test' \
  "release build with a version suffix" NOVA_VERSION_SUFFIX=b \
  cargo build --release
expect_refused 'for the test image kind only' \
  "build.sh release with --fail-boot" - \
  ./build.sh release esp32 --fail-boot 10
expect_refused 'for the test image kind only' \
  "build.sh release with --fail-boot-early" - \
  ./build.sh release esp32 --fail-boot 1 --fail-boot-early
expect_refused 'exceeds the gate of 500000 B' \
  "oversized image with a lowered bound (spec: Oversized image)" NOVA_SIZE_GATE=500000 \
  ./build.sh release esp32
expect_refused 'exceeds the gate of 500000 B' \
  "oversized test image with a lowered bound (test kind has its own gate, m6-tls-client D10)" NOVA_SIZE_GATE=500000 \
  ./build.sh test esp32s3
expect_refused 'exceeds the gate of 500000 B' \
  "oversized emulator image with a lowered bound (emu kind has its own gate, m6-tls-client D10)" NOVA_SIZE_GATE=500000 \
  ./build.sh emu esp32
# The gate of each image when nothing overrides it (spec firmware-runtime), from the size gates of build.sh.
for want in release-esp32=1572864 release-esp32s3=1769472 test-esp32=1769472 emu-esp32=1769472; do
  got=$(unset NOVA_SIZE_GATE; image=${want%=*}; kind=${image%-*}; chip=${image#*-}; eval "$(sed -n '/^# Size gates/,/^esac$/p' build.sh)"; echo "${gate:-none}")
  if [ "$got" = "${want#*=}" ]; then
    echo "ok   default gate: $want B"
  else
    echo "FAIL default gate of ${want%=*}: $got B, not ${want#*=} B" >&2
    status=1
  fi
done
# Source invariants (task 1.9 safety review, design D7): since esp-sync 0.4.0 a critical section on
# the classic ESP32 masks levels 1 to 3 only (`rsil 3`, for esp-hal's PSRAM cache live-lock
# workaround on level 4), so the ROM flash calls of `flash.rs` run with levels 4 and 5 enabled on
# core 0. Sound only while nothing of ours binds a level 4 or higher interrupt and PSRAM stays off
# (no PSRAM, no live-lock workaround on CPU interrupt 24). Any match below fails the check.
expect_absent() { # <extended regex> <description> <paths...> (case-insensitive when GUARD_ICASE=1)
  local regex=$1 what=$2; shift 2
  local hits
  hits=$(grep -rnE ${GUARD_ICASE:+-i} -- "$regex" "$@" 2>/dev/null)
  if [ -z "$hits" ]; then
    echo "ok   absent: $what"
  else
    echo "FAIL found: $what" >&2
    echo "$hits" | head -5 >&2
    status=1
  fi
}
expect_absent 'Priority[4-7]|LevelPriority[4-7]|level_?[4-7]_interrupt|__level_[4-7]|Interrupt[0-9]+(Level|Edge)Priority[4-7]' \
  "interrupt binding at level 4 or above (critical sections leave levels 4-5 enabled)" src
expect_absent 'enable_mask|map_raw|interrupt::map[^_a-z]' \
  "raw CPU interrupt enable or matrix map by number (could reach level 4 or above unseen)" src
GUARD_ICASE=1 expect_absent 'psram' "PSRAM feature or use (esp-hal's level-4 cache live-lock workaround)" src Cargo.toml
if cargo tree -e features --no-default-features --features esp32,test-hooks --target xtensa-esp32-none-elf 2>/dev/null \
    | grep -qi 'esp-hal feature "psram"'; then
  echo "FAIL found: esp-hal psram feature enabled through a dependency" >&2; status=1
else
  echo "ok   absent: esp-hal psram feature in the dependency graph"
fi
exit $status
