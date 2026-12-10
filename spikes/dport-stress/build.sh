#!/usr/bin/env bash
# Build the CPU-3.10 stress image (README.md). Hardware only, never in CI.
# Usage: spikes/dport-stress/build.sh <dual|single> <out dir> [--no-wifi] [-- extra cargo args]
#   dual    both cores, no guard (shows the errata on v0.x/v1.x chips)
#   single  APP CPU never started (Nova's fallback layout on those chips)
# Wi-Fi: NOVA_WIFI_SSID / NOVA_WIFI_PSK from .local/bench.env (override with NOVA_BENCH_ENV), unless
# --no-wifi. They are compiled into the image: the output files are then mode 600; never commit or
# share them. Output: <out dir>/dport-stress-<mode>[-nowifi].bin (app, 0x10000 or OTA upload) and
# .merged.bin (whole flash from 0x0).
# Needs: ~/.cargo/env and ~/export-esp.sh (sourced here), espflash.
set -euo pipefail
mode=${1:?mode dual|single}; out=${2:?output directory}; shift 2
wifi=1
while [ $# -gt 0 ]; do
  case "$1" in
    --no-wifi) wifi=0; shift ;;
    --) shift; break ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
done
#   emu     dual, console on UART0, no Wi-Fi: esp-emu boot check only, NEVER flashed (UART0 TX is the
#           controller's RX line on the WiFi v1 board)
case "$mode" in
  dual) features= ;;
  single) features=single ;;
  emu) features=emu-console; wifi=0; mode=emu-NEVER-FLASH ;;
  *) echo "unknown mode: $mode" >&2; exit 2 ;;
esac
repo=$(cd "$(dirname "$0")/../.." && pwd)
unset NOVA_WIFI_SSID NOVA_WIFI_PSK
if [ "$wifi" = 1 ]; then
  cfg=${NOVA_BENCH_ENV:-$repo/.local/bench.env}
  [ -f "$cfg" ] || { echo "missing $cfg (or pass --no-wifi)" >&2; exit 1; }
  # Only the two Wi-Fi settings are taken from the file; values are never printed.
  while IFS= read -r line; do
    case "$line" in
      NOVA_WIFI_SSID=?*) export NOVA_WIFI_SSID="${line#NOVA_WIFI_SSID=}" ;;
      NOVA_WIFI_PSK=?*) export NOVA_WIFI_PSK="${line#NOVA_WIFI_PSK=}" ;;
    esac
  done < "$cfg"
  if [ -z "${NOVA_WIFI_SSID:-}" ] || [ -z "${NOVA_WIFI_PSK:-}" ]; then
    echo "NOVA_WIFI_SSID / NOVA_WIFI_PSK not set in $cfg (or pass --no-wifi)" >&2; exit 1
  fi
fi
# shellcheck disable=SC1091
. "$HOME/.cargo/env"
# shellcheck disable=SC1091
. "$HOME/export-esp.sh"
cd "$repo/spikes/dport-stress"
# esp-hal's default minimum revision on esp32 is v3.0; the bench board is v1.0.
export ESP_HAL_CONFIG_MIN_CHIP_REVISION=100
cargo build --release ${features:+--features "$features"} "$@"
elf=${CARGO_TARGET_DIR:-target}/xtensa-esp32-none-elf/release/dport-stress
name=dport-stress-$mode
if [ "$wifi" = 0 ]; then name=$name-nowifi; fi
mkdir -p "$out"
umask 077
espflash save-image --chip esp32 --flash-size 4mb --partition-table "$repo/partitions/min_spiffs.csv" "$elf" "$out/$name.bin"
espflash save-image --chip esp32 --merge --flash-size 4mb --partition-table "$repo/partitions/min_spiffs.csv" "$elf" "$out/$name.merged.bin"
cp "$elf" "$out/$name.elf"
chmod 600 "$out/$name.bin" "$out/$name.merged.bin" "$out/$name.elf"
ls -l "$out/$name".*
