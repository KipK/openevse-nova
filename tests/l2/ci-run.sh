#!/usr/bin/env bash
# Build one spike image and/or run the L2 smoke on it, exactly as .github/workflows/l2.yml does.
# Usage: tests/l2/ci-run.sh <fw-nostd|fw-std> <build|pull|smoke|all>
# Needs (build): the pinned Xtensa toolchain, ldproxy and espflash (spikes/TOOLCHAIN.md), ~/export-esp.sh.
# Needs (smoke): esp-emu 1.5.0 and docker on PATH, python3 >= 3.11.
set -euo pipefail
spike=${1:?spike fw-nostd|fw-std}; step=${2:?build|smoke|all}
case "$spike" in fw-nostd|fw-std) ;; *) echo "unknown spike: $spike" >&2; exit 2 ;; esac
root=$(cd "$(dirname "$0")/../.." && pwd)
# Override to try another variant, e.g. L2_CHIP=esp32 L2_TLS=notls
# L2_BUILD_ARGS='--features emu-rx-threshold-1,emu-console-uart0' (fw-nostd classic-chip emulator image).
chip=${L2_CHIP:-esp32s3}; tls=${L2_TLS:-tls}
image=$root/spikes/$spike/dist/$spike-$chip-$tls.merged.bin
# shellcheck disable=SC1091
[ -f "$HOME/.cargo/env" ] && . "$HOME/.cargo/env"

build() {
  # shellcheck disable=SC1091
  . "$HOME/export-esp.sh"
  # esp-emu's soft AP is myssid/mypassword and its gateway 10.0.2.1 (tests/l2/README.md).
  export NOVA_WIFI_SSID=${NOVA_WIFI_SSID:-myssid} NOVA_WIFI_PSK=${NOVA_WIFI_PSK:-mypassword} \
         NOVA_MQTT_HOST=${NOVA_MQTT_HOST:-10.0.2.1}
  (cd "$root/spikes/$spike" && ./build.sh "$chip" "$tls" ${L2_BUILD_ARGS:-})
}

# Simulator image pinned by digest (the :latest tag moves). Override with NOVA_L2_SIM_IMAGE.
export NOVA_L2_SIM_IMAGE=${NOVA_L2_SIM_IMAGE:-ghcr.io/jeremypoulter/openevse_emulator@sha256:098acf70827ffc51756f3292e07bac6ee6f1b67d9defe649b53321d167fbaa49}

pull() { docker pull "$NOVA_L2_SIM_IMAGE"; }

smoke() {
  [ -d "$root/tests/l2/.venv" ] || python3 -m venv "$root/tests/l2/.venv"
  "$root/tests/l2/.venv/bin/pip" install --quiet pytest
  export NOVA_L2_IMAGE=$image NOVA_L2_CHIP=$chip NOVA_L2_STRICT=1
  # The raw `rapi: <ms> TX|RX ...` lines are identical in both spikes; only the decoded-reply lines differ
  # (fw-std logs `rapi: version Ok(...)`, fw-nostd `rapi: GV ...`).
  # Never export these empty: an empty regex matches everything.
  case "$spike" in
    fw-nostd) export NOVA_L2_GV_DECODED='rapi: GV ' NOVA_L2_GS_DECODED='rapi: GS ' ;;
    fw-std)   export NOVA_L2_GV_DECODED='rapi: version Ok\(' NOVA_L2_GS_DECODED='rapi: status Ok\(' ;;
  esac
  cd "$root/tests/l2" && .venv/bin/pytest -q -rA
}

case "$step" in
  build) build ;;
  pull) pull ;;
  smoke) smoke ;;
  all) build; pull; smoke ;;
  *) echo "unknown step: $step (build|pull|smoke|all)" >&2; exit 2 ;;
esac
