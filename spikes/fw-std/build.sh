#!/usr/bin/env bash
# Usage: ./build.sh <esp32|esp32s3> <tls|notls> [extra cargo args]   (release build + app image)
# Needs:  source ~/.cargo/env && . ~/export-esp.sh
set -euo pipefail
chip=${1:?chip esp32|esp32s3}; tls=${2:?tls|notls}; shift 2
cd "$(dirname "$0")"
# ESP-IDF's idf_tools.py refuses to run from inside a Python venv: drop venv dirs from PATH.
PATH=$(echo "$PATH" | tr : '\n' | grep -v -e '/\.venvs/' ${VIRTUAL_ENV:+-e "$VIRTUAL_ENV/bin"} | paste -sd:); export PATH
unset VIRTUAL_ENV
export MCU=$chip
export CARGO_TARGET_DIR=target/$chip-$tls
# CMake resolves a relative partition table path against its own build dir, so write an
# absolute one into a generated (gitignored) defaults file; the CSV itself stays the shared,
# byte-identical ../../partitions/min_spiffs.csv.
part=$(realpath ../../partitions/min_spiffs.csv)
printf 'CONFIG_PARTITION_TABLE_CUSTOM_FILENAME="%s"\nCONFIG_PARTITION_TABLE_FILENAME="%s"\n' "$part" "$part" > sdkconfig.defaults.partition
defaults="sdkconfig.defaults;sdkconfig.defaults.partition;sdkconfig.defaults.$chip"
feat=()
if [ "$tls" = notls ]; then defaults="$defaults;sdkconfig.defaults.notls"; feat=(--no-default-features); fi
export ESP_IDF_SDKCONFIG_DEFAULTS=$defaults
# The ESP-IDF generated sdkconfig is per build dir; make sure a stale one never leaks across variants.
export ESP_IDF_SDKCONFIG="sdkconfig.$chip-$tls"
cargo build --release --target "xtensa-$chip-espidf" "${feat[@]}" "$@"
mkdir -p dist
elf=$CARGO_TARGET_DIR/xtensa-$chip-espidf/release/fw-std
espflash save-image --chip "$chip" --flash-size 4mb --partition-table "$part" "$elf" "dist/fw-std-$chip-$tls.bin"
ls -l "dist/fw-std-$chip-$tls.bin"
# Full flash image (bootloader + partition table + app) for esp-emu, built with the IDF bootloader of this build.
rel=$CARGO_TARGET_DIR/xtensa-$chip-espidf/release
espflash save-image --chip "$chip" --flash-size 4mb --partition-table "$part" --bootloader "$rel/bootloader.bin" \
  --merge "$elf" "dist/fw-std-$chip-$tls.merged.bin"
ls -l "dist/fw-std-$chip-$tls.merged.bin"
