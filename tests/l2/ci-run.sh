#!/usr/bin/env bash
# Build one spike image and/or run the L2 smoke on it, exactly as .github/workflows/l2.yml does.
# Usage: tests/l2/ci-run.sh <fw-nostd|fw-std|nova> <build|baseline|pull|smoke|smoke-shard|smoke-pr|all> [pytest test ids, smoke only]
#   baseline  nova only, MANUAL (never run by `build`, `all`, a workflow): builds the image of `main` at 0b89ac66 for the
#             one-off R7 comparison of test_stream_heap.py (see build_baseline and tests/l2/README.md)
#   smoke     every test the flags below switch on (the nightly job on the esp32s3 test image, the whole suite;
#             on the classic-chip emu image that is the 13 radio-free tests, so the push job runs it too)
#   smoke-shard <i>/<n>  nova only: part i of the whole suite cut in n (tests/l2/shard.py), one nightly runner each
#   smoke-pr  nova only: scenarios 1, 2, 3 and 6 of design D15 (PR_SMOKE below), the push job's smoke on esp32s3
# Never sets NOVA_L2_SOAK, NOVA_L2_WEAR or NOVA_L2_R7_MAIN: the long soaks and the R7 comparison with `main` are manual
# (owner decisions 2026-12-11 and 2026-12-20, enforced by tests/l2/check-no-soak.sh in ci.yml).
#   nova = firmware/esp32 (`build.sh <L2_KIND> <L2_CHIP>`); the other two are the frozen M0 spikes.
# `nova build` on the esp32s3 `test` image also builds the set-aside images of test_hooks, test_auth,
# test_image_validity and the six test_ota*.py files (11 builds plus the foreign spike, see build()); the sixth is the
# downgrade image of test_ota_handover.py (suffix `m`, `--features no-handover-note`: this tree, behaving as an image from
# before the hand-over note). No image of another commit is built in CI.
# Needs (build): the pinned Xtensa toolchain, ldproxy and espflash (spikes/TOOLCHAIN.md), ~/export-esp.sh.
# Needs (smoke): esp-emu 1.5.0 and docker on PATH, python3 >= 3.11; nova on esp32s3 also downloads Playwright's
# Chromium (test_ui_smoke.py).
set -euo pipefail
spike=${1:?spike fw-nostd|fw-std|nova}; step=${2:?build|baseline|pull|smoke|smoke-shard|smoke-pr|all}
case "$spike" in fw-nostd|fw-std|nova) ;; *) echo "unknown spike: $spike" >&2; exit 2 ;; esac
root=$(cd "$(dirname "$0")/../.." && pwd)
# Override to try another variant, e.g. L2_CHIP=esp32 L2_TLS=notls
# L2_BUILD_ARGS='--features emu-rx-threshold-1,emu-console-uart0' (fw-nostd classic-chip emulator image).
# nova: image kind `test` on esp32s3, `emu` on esp32 (override with L2_KIND); L2_NVS=<image> merges an nvs image.
chip=${L2_CHIP:-esp32s3}; tls=${L2_TLS:-tls}
if [ "$spike" = nova ]; then
  if [ "$chip" = esp32 ]; then kind=${L2_KIND:-emu}; else kind=${L2_KIND:-test}; fi
  image=$root/firmware/esp32/dist/nova-$kind-$chip.merged.bin
else
  image=$root/spikes/$spike/dist/$spike-$chip-$tls.merged.bin
fi
# shellcheck disable=SC1091
[ -f "$HOME/.cargo/env" ] && . "$HOME/.cargo/env"

# MANUAL, `ci-run.sh nova baseline` only (owner decision 2026-12-20: nothing of `main` belongs in CI). The `test esp32s3`
# image of `main` at 0b89ac66, the merge of this change's design (m2-ota-not-while-charging 6.7), version suffix `base`: the
# R7 baseline ("this change vs main at 0b89ac66") of test_stream_heap.py, a one-off comparison made at merge time with
# NOVA_L2_R7_MAIN=1. Pinned, never derived from HEAD: once this change is merged `main` is no longer that image, and a
# shallow checkout has no origin/main. A commit missing locally (shallow clone) is fetched by its sha. Built in a scratch
# worktree with its own CARGO_TARGET_DIR, both removed afterwards (a cold build is several GB and about 10 minutes); the
# two images land in `dist/` next to the others, with the commit in `dist/nova-test-esp32s3-base.commit`, so a second run
# skips it (L2_BASE_REBUILD=1 forces it). Fails (exit 1) when the commit cannot be fetched or built: the run asked for it.
L2_BASE_COMMIT=${L2_BASE_COMMIT:-0b89ac66e7b69e4c6c25a634531adeefef24f9ae}
build_baseline() {
  local base=$L2_BASE_COMMIT dist="$root/firmware/esp32/dist" scratch
  if [ -z "${L2_BASE_REBUILD:-}" ] && [ "$(cat "$dist/nova-test-esp32s3-base.commit" 2>/dev/null)" = "$base" ] \
     && [ -f "$dist/nova-test-esp32s3-m.bin" ] && [ -f "$dist/nova-test-esp32s3-m.merged.bin" ]; then
    echo "baseline image of $base already built"; return
  fi
  if ! git -C "$root" cat-file -e "$base^{commit}" 2>/dev/null \
     && ! git -C "$root" fetch --no-tags --depth=1 origin "$base"; then
    echo "baseline: commit $base not found and not fetched: no baseline image" >&2; return 1
  fi
  scratch=$(mktemp -d "$(dirname "$root")/nova-base.XXXXXX")
  # Explicit cleanup, no `trap ... RETURN`: that trap is not local to the function, it fired again when `build` returned,
  # where the removed worktree made `git worktree remove` fail and `set -e` end the build with 128 (nightly 50684710487).
  local built=
  if git -C "$root" worktree add --detach "$scratch/tree" "$base" \
     && (cd "$scratch/tree/firmware/esp32" && CARGO_TARGET_DIR="$scratch/target" ./build.sh test esp32s3 --version-suffix base); then
    mkdir -p "$dist"
    cp "$scratch/tree/firmware/esp32/dist/nova-test-esp32s3-base.bin" "$scratch/tree/firmware/esp32/dist/nova-test-esp32s3-base.merged.bin" "$dist/"
    echo "$base" > "$dist/nova-test-esp32s3-base.commit"
    built=1
  fi
  git -C "$root" worktree remove --force "$scratch/tree" >/dev/null 2>&1 || true
  git -C "$root" worktree prune || true
  rm -rf "$scratch"
  if [ -z "$built" ]; then
    echo "baseline: build of $base failed: no baseline image" >&2
    return 1
  fi
}

build() {
  # shellcheck disable=SC1091
  . "$HOME/export-esp.sh"
  if [ "$spike" = nova ]; then
    # No build-time credentials: the station checks merge `nova-nvs --fixture l2` (esp-emu's public
    # myssid/mypassword) into a copy of the image themselves (test_smoke_chain.py, test_network.py).
    # Test and emu images only: the SNTP port the L2 responder listens on (port 123 is privileged);
    # a release image ignores it and always uses 123 (src/sntp.rs).
    export NOVA_SNTP_PORT=${NOVA_SNTP_PORT:-12123}
    # test_hooks.py (task 5.2) also needs, on esp32s3 only: the `test` image built single-core (the layout of
    # chips older than v3.0, design D16) and the release image (every hook route must answer 404). They are
    # built first and set aside; the image under test is built last so `dist/` ends with it. test_auth.py (task 5.6)
    # also needs the `test` image with the hook routes' installer-session gate forced on (`force-hook-gate`);
    # test_image_validity.py (m1-ota 3.0) the one that panics 10 s after start (`--fail-boot 10`) and the one whose
    # access point serves no page (`force-ap-no-page`, m6-ap-memory);
    # the OTA tests (m1-ota 3.1 to 3.6) the images built right after them.
    if [ "$chip" = esp32s3 ] && [ "$kind" = test ]; then
      (cd "$root/firmware/esp32" && ./build.sh test esp32s3 ${L2_NVS:+--nvs "$L2_NVS"} -- --features force-single-core \
        && cp dist/nova-test-esp32s3.merged.bin dist/nova-test-single-esp32s3.merged.bin \
        && ./build.sh test esp32s3 ${L2_NVS:+--nvs "$L2_NVS"} -- --features force-hook-gate \
        && cp dist/nova-test-esp32s3.merged.bin dist/nova-test-gated-esp32s3.merged.bin \
        && ./build.sh test esp32s3 ${L2_NVS:+--nvs "$L2_NVS"} --fail-boot 10 \
        && ./build.sh test esp32s3 ${L2_NVS:+--nvs "$L2_NVS"} -- --features force-ap-no-page \
        && cp dist/nova-test-esp32s3.merged.bin dist/nova-test-no-ap-page-esp32s3.merged.bin \
        && ./build.sh release esp32s3)
      # The test_ota*.py files (m1-ota 3.1 to 3.6) boot image A and upload B and the fail-boot variants f, g and
      # e (names `nova-test-esp32s3-<suffix>`, see tests/l2/README.md "OTA tests"); m is test_ota_handover.py's downgrade
      # image (m2-ota-not-while-charging 6.6, design I13): this tree built with `no-handover-note`, which neither reads,
      # clears nor writes the hand-over note; the foreign image is the frozen fw-nostd spike. ci-run.sh sets
      # NOVA_L2_STRICT=1, so a missing one is a setup error, not a skip.
      (cd "$root/firmware/esp32" \
        && ./build.sh test esp32s3 --version-suffix a \
        && ./build.sh test esp32s3 --version-suffix b \
        && ./build.sh test esp32s3 --fail-boot 10 --version-suffix f \
        && ./build.sh test esp32s3 --fail-boot 0.5 --version-suffix g \
        && ./build.sh test esp32s3 --fail-boot 0.5 --fail-boot-early --version-suffix e \
        && ./build.sh test esp32s3 --version-suffix m -- --features no-handover-note)
      (cd "$root/spikes/fw-nostd" \
        && NOVA_WIFI_SSID=${NOVA_WIFI_SSID:-myssid} NOVA_WIFI_PSK=${NOVA_WIFI_PSK:-mypassword} \
           NOVA_MQTT_HOST=${NOVA_MQTT_HOST:-10.0.2.1} ./build.sh esp32s3 tls)
    fi
    (cd "$root/firmware/esp32" && ./build.sh "$kind" "$chip" ${L2_NVS:+--nvs "$L2_NVS"} ${L2_BUILD_ARGS:+-- $L2_BUILD_ARGS})
    return
  fi
  # esp-emu's soft AP is myssid/mypassword and its gateway 10.0.2.1 (tests/l2/README.md).
  export NOVA_WIFI_SSID=${NOVA_WIFI_SSID:-myssid} NOVA_WIFI_PSK=${NOVA_WIFI_PSK:-mypassword} \
         NOVA_MQTT_HOST=${NOVA_MQTT_HOST:-10.0.2.1}
  (cd "$root/spikes/$spike" && ./build.sh "$chip" "$tls" ${L2_BUILD_ARGS:-})
}

# Simulator image pinned by digest (the :latest tag moves). Override with NOVA_L2_SIM_IMAGE.
export NOVA_L2_SIM_IMAGE=${NOVA_L2_SIM_IMAGE:-ghcr.io/jeremypoulter/openevse_emulator@sha256:098acf70827ffc51756f3292e07bac6ee6f1b67d9defe649b53321d167fbaa49}

# The MQTT broker of the nova suite (m2-mqtt-client 6.1): eclipse-mosquitto 2.1.4 pinned by digest (the `2` tag moved to it
# on 2026-12-19). tests/l2/mqtt_support.py starts one container per test from it (own retained messages, own port, auth or
# not, stopped and started by the tests that restart the broker); every container carries the label nova-l2=mqtt.
export NOVA_L2_MQTT_IMAGE=${NOVA_L2_MQTT_IMAGE:-eclipse-mosquitto@sha256:fa12172a051310efe5bcb7a6a11b77bd5faacb82cbacd7742aa758bf024fd8e4}

pull() {
  docker pull "$NOVA_L2_SIM_IMAGE"
  [ "$spike" != nova ] || docker pull "$NOVA_L2_MQTT_IMAGE"
}

# A test killed mid-run leaves its broker container: remove the ones of this run (label nova-l2-run=<id>, set by
# mqtt_support.py from NOVA_L2_RUN_ID), also on a normal exit. Never another run's, which may be going on beside it.
remove_brokers() {
  local ids; ids=$(docker ps -aq --filter "label=nova-l2-run=$NOVA_L2_RUN_ID" 2>/dev/null) || return 0
  [ -z "$ids" ] || docker rm -f $ids >/dev/null 2>&1 || true
}

# The PR smoke: scenario 1 (cold boot and boot lock, GV/GS round trip), 2 (plug, charge, unplug), 3 (limit down then up)
# and 6 (link cut 10 s and 90 s), as mapped in design D15 "As built" of m1-firmware-integration. A renamed test
# makes pytest fail with "not found" instead of silently dropping out of the smoke.
PR_SMOKE=(
  test_smoke_chain.py::test_scenario_cold_boot_resync_order
  test_smoke_chain.py::test_scenario_boot_lock_released_only_after_a_current_generation_target
  test_smoke_chain.py::test_scenario_rapi_gv_gs_roundtrip_through_relay
  test_scenarios.py::test_scenario_plug_charge_unplug
  test_scenarios.py::test_scenario_user_limit_down_then_up
  test_scenarios.py::test_scenario_link_cut_10s
  test_scenarios.py::test_scenario_link_cut_90s
)

smoke() {
  [ -d "$root/tests/l2/.venv" ] || python3 -m venv "$root/tests/l2/.venv"
  "$root/tests/l2/.venv/bin/pip" install --quiet pytest
  if [ "$spike" = nova ]; then
    # test_ui_smoke.py (m1-web-ui task 9.1): Playwright for Python, the version of web-ui's @playwright/test (so the
    # same Chromium build serves both); its Chromium only on esp32s3 and when the run has that test: the whole suite,
    # or a shard that lists the file (the classic-chip emu image skips it). A CI runner also needs the browser's system
    # libraries (`--with-deps` runs apt).
    "$root/tests/l2/.venv/bin/pip" install --quiet playwright==1.66.0
    # test_tls_*.py (m6-tls-client 3.1, 3.2) and test_mqtt_certificate.py: the certificates made at run time and the server
    # of raw TLS bytes.
    "$root/tests/l2/.venv/bin/pip" install --quiet cryptography==46.0.3
    if [ "$chip" = esp32s3 ] && { [ "$#" -eq 0 ] || [[ " $* " == *" test_ui_smoke.py "* ]]; }; then
      "$root/tests/l2/.venv/bin/playwright" install ${CI:+--with-deps} chromium
    fi
  fi
  export NOVA_L2_IMAGE=$image NOVA_L2_CHIP=$chip NOVA_L2_STRICT=1
  if [ "$spike" = nova ]; then export NOVA_L2_RUN_ID=${NOVA_L2_RUN_ID:-nova-$$-$(date +%s)}; trap remove_brokers EXIT; fi
  # The raw `rapi: <ms> TX|RX ...` lines are identical in both spikes; only the decoded-reply lines differ
  # (fw-std logs `rapi: version Ok(...)`, fw-nostd `rapi: GV ...`).
  # Never export these empty: an empty regex matches everything.
  case "$spike" in
    fw-nostd) export NOVA_L2_GV_DECODED='rapi: GV ' NOVA_L2_GS_DECODED='rapi: GS ' ;;
    # nova on esp32s3 also checks that the station joined esp-emu's access point and got a lease (task 1.3).
    # Not on the classic chip: esp-emu 1.5.0 never returns from the Wi-Fi controller setup there
    # (the frozen fw-nostd spike stops at the same point, see tests/l2/README.md).
    # nova: the `Charger` decodes the replies; the link going up needs every resync reply ($GV ... $GS)
    # decoded, and a status other than the boot-time `Unknown` needs a decoded $GS. The relay runs with
    # --augment (heartbeat, $SV, $SB, $FF emulated), which the control-core checks of test_smoke_chain.py need.
    nova)     export NOVA_L2_GV_DECODED='charger: event [0-9]+ Link\(Up\)' \
                     NOVA_L2_GS_DECODED='charger: event [0-9]+ Status\((?!Unknown)' NOVA_L2_AUGMENT=1 \
                     NOVA_L2_CONTROL=1
              # test_config_storage.py: nova-nvs images booted in esp-emu alone (task 2.4).
              export NOVA_L2_CONFIG=1
              # test_network.py: the wifi task on nvs images (task 4.1; esp32s3 only, it skips on the emu image).
              export NOVA_L2_NETWORK=1
              # test_sntp.py: the sntp task against a Python responder on the host (task 4.4; esp32s3 only).
              export NOVA_L2_SNTP=1 NOVA_L2_SNTP_PORT=${NOVA_SNTP_PORT:-12123}
              # test_http.py: the HTTP server on the station and on the firmware's own access point (task 5.1; esp32s3 only).
              export NOVA_L2_HTTP=1
              # test_mqtt.py and the MQTT part of test_console_secrets.py: a Mosquitto broker on the host (m2-mqtt-client 6.1; esp32s3 only).
              if [ "$chip" = esp32s3 ]; then export NOVA_L2_MQTT=1; fi
              # test_hooks.py: the single-core and release images `build` sets aside (task 5.2; esp32s3 only);
              # test_auth.py: the gated one (task 5.6).
              if [ "$chip" = esp32s3 ] && [ "$kind" = test ]; then
                export NOVA_L2_SINGLE_IMAGE=$root/firmware/esp32/dist/nova-test-single-esp32s3.merged.bin \
                       NOVA_L2_RELEASE_IMAGE=$root/firmware/esp32/dist/nova-release-esp32s3.merged.bin \
                       NOVA_L2_GATED_IMAGE=$root/firmware/esp32/dist/nova-test-gated-esp32s3.merged.bin \
                       NOVA_L2_FAIL_BOOT_IMAGE=$root/firmware/esp32/dist/nova-test-esp32s3-fail-boot.merged.bin \
                       NOVA_L2_NO_AP_PAGE_IMAGE=$root/firmware/esp32/dist/nova-test-no-ap-page-esp32s3.merged.bin
                # test_ota*.py: images A and B, the three fail-boot variants, the older image of the downgrade test (m)
                # and the foreign spike image.
                export NOVA_L2_OTA_A=$root/firmware/esp32/dist/nova-test-esp32s3-a.merged.bin \
                       NOVA_L2_OTA_B=$root/firmware/esp32/dist/nova-test-esp32s3-b.bin \
                       NOVA_L2_OTA_FAIL_10=$root/firmware/esp32/dist/nova-test-esp32s3-fail-boot-f.bin \
                       NOVA_L2_OTA_FAIL_0_5=$root/firmware/esp32/dist/nova-test-esp32s3-fail-boot-g.bin \
                       NOVA_L2_OTA_FAIL_EARLY=$root/firmware/esp32/dist/nova-test-esp32s3-fail-boot-e.bin \
                       NOVA_L2_FOREIGN=$root/spikes/fw-nostd/dist/fw-nostd-esp32s3-tls.bin \
                       NOVA_L2_OLDER_APP=$root/firmware/esp32/dist/nova-test-esp32s3-m.bin
              fi
              if [ "$chip" = esp32s3 ]; then export NOVA_L2_STA_JOIN='net: station address 10\.0\.2\.[0-9]+'; fi
              if [ "$kind" = emu ]; then export NOVA_L2_NO_DOLLAR=1; fi ;;
    fw-std)   export NOVA_L2_GV_DECODED='rapi: version Ok\(' NOVA_L2_GS_DECODED='rapi: status Ok\(' ;;
  esac
  (cd "$root/tests/l2" && .venv/bin/pytest -q -rA "$@")
}

case "$step" in
  build) build ;;
  baseline) # nova only, manual: just the image of `main` for the R7 comparison (see build_baseline)
    [ "$spike" = nova ] || { echo "baseline is nova only" >&2; exit 2; }
    # shellcheck disable=SC1091
    . "$HOME/export-esp.sh"; build_baseline ;;
  pull) pull ;;
  smoke) smoke "${@:3}" ;;   # extra arguments are pytest arguments (test ids, -k, -x)
  smoke-shard)
    [ "$spike" = nova ] || { echo "smoke-shard is nova only" >&2; exit 2; }
    files=$(python3 "$root/tests/l2/shard.py" "${3:?shard <i>/<n>}")
    mapfile -t files <<<"$files"
    echo "shard $3: ${files[*]}"
    smoke "${files[@]}" --durations=15 --junitxml=artifacts/junit.xml ;;
  smoke-pr)
    [ "$spike" = nova ] || { echo "smoke-pr is nova only" >&2; exit 2; }
    smoke "${PR_SMOKE[@]}" ;;
  all) build; pull; smoke ;;
  *) echo "unknown step: $step (build|baseline|pull|smoke|smoke-shard|smoke-pr|all)" >&2; exit 2 ;;
esac
