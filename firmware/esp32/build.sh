#!/usr/bin/env bash
# Usage: ./build.sh <release|test|emu> <esp32|esp32s3> [--nvs <image>] [-- extra cargo args]
#   release  no hooks, hardware image (the one that ships)
#   test     `test-hooks`: esp32s3 for L2, esp32 for bench hardware
#   emu      `test-hooks` + `emu-poll-rx` + `emu-console-uart0`: esp32 only, esp-emu only, NEVER flashed
#            on hardware (its console is UART0 = the controller's RAPI line on openevse_wifi_v1)
# Needs:  source ~/.cargo/env && . ~/export-esp.sh
# Output: dist/nova-<kind>-<chip>.bin (app image) and .merged.bin (bootloader + partition table
#         [+ nvs image] + app, for esp-emu), plus the size report. Fails when the app image is larger
#         than 1,474,560 B (75 % of the 1,966,080 B OTA slot, spec firmware-runtime); NOVA_SIZE_GATE
#         lowers it for the "Oversized image" check.
# Only this script sets NOVA_IMAGE; build.rs refuses every other combination (design D13).
set -euo pipefail
kind=${1:?kind release|test|emu}; chip=${2:?chip esp32|esp32s3}; shift 2
nvs=
while [ $# -gt 0 ]; do
  case "$1" in
    --nvs) nvs=${2:?--nvs needs an image}; shift 2 ;;
    --) shift; break ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
done
case "$chip" in esp32|esp32s3) ;; *) echo "unknown chip: $chip" >&2; exit 2 ;; esac
features=$chip
case "$kind" in
  release) ;;
  test) features="$features,test-hooks" ;;
  emu)
    [ "$chip" = esp32 ] || { echo "the emu image is classic ESP32 only" >&2; exit 2; }
    features="$features,test-hooks,emu-poll-rx,emu-console-uart0" ;;
  *) echo "unknown image kind: $kind" >&2; exit 2 ;;
esac
cd "$(dirname "$0")"
gate=${NOVA_SIZE_GATE:-1474560}
target=xtensa-$chip-none-elf
part=../../partitions/min_spiffs.csv
NOVA_IMAGE=$kind cargo build --release --no-default-features --features "$features" --target "$target" "$@"
elf=${CARGO_TARGET_DIR:-target}/$target/release/nova-esp32
mkdir -p dist
app=dist/nova-$kind-$chip.bin
merged=dist/nova-$kind-$chip.merged.bin
espflash save-image --chip "$chip" --flash-size 4mb --partition-table "$part" "$elf" "$app"
size=$(stat -c %s "$app")
echo "app image: $size B (gate $gate B, slot 1966080 B, headroom $((gate - size)) B)"
if [ "$size" -gt "$gate" ]; then
  echo "FAIL: app image $size B exceeds the gate of $gate B" >&2
  exit 1
fi
espflash save-image --chip "$chip" --merge --flash-size 4mb --partition-table "$part" "$elf" "$merged"
if [ -n "$nvs" ]; then
  # The merged image starts at flash offset 0, so a partition sits at its table offset.
  read -r off len < <(awk -F'[ ,]+' '$1=="nvs"{print $4, $5}' "$part")
  nvs_size=$(stat -c %s "$nvs")
  if [ "$nvs_size" -gt $((len)) ]; then
    echo "FAIL: nvs image $nvs_size B is larger than the nvs partition ($((len)) B)" >&2
    exit 1
  fi
  dd if="$nvs" of="$merged" bs=1 seek=$((off)) conv=notrunc status=none
  echo "nvs image $nvs ($nvs_size B) written at $off"
fi
ls -l "$app" "$merged"
