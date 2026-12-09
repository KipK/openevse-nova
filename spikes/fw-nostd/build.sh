#!/usr/bin/env bash
# Usage: ./build.sh <esp32|esp32s3> <tls|notls> [extra cargo args]   (release build + app and merged images)
# Needs:  source ~/.cargo/env && . ~/export-esp.sh
# Output: dist/fw-nostd-<chip>-<tls|notls>.bin and .merged.bin (merged = bootloader + partition table + app, for esp-emu)
set -euo pipefail
chip=${1:?chip esp32|esp32s3}; tls=${2:?tls|notls}; shift 2
case "$chip" in esp32|esp32s3) ;; *) echo "unknown chip: $chip" >&2; exit 2 ;; esac
case "$tls" in tls|notls) ;; *) echo "unknown tls variant: $tls" >&2; exit 2 ;; esac
cd "$(dirname "$0")"
features=$chip
if [ "$tls" = tls ]; then features="$features,tls"; fi
target=xtensa-$chip-none-elf
cargo build --release --no-default-features --features "$features" --target "$target" "$@"
part=../../partitions/min_spiffs.csv
elf=${CARGO_TARGET_DIR:-target}/$target/release/fw-nostd
mkdir -p dist
espflash save-image --chip "$chip" --flash-size 4mb --partition-table "$part" "$elf" "dist/fw-nostd-$chip-$tls.bin"
ls -l "dist/fw-nostd-$chip-$tls.bin"
espflash save-image --chip "$chip" --merge --flash-size 4mb --partition-table "$part" "$elf" "dist/fw-nostd-$chip-$tls.merged.bin"
ls -l "dist/fw-nostd-$chip-$tls.merged.bin"
