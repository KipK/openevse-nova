#!/usr/bin/env bash
# A USB file is the whole flash of its board (change m6-github-update, design D1e): its length, the flash size in the
# header of the bootloader, which Nova trusts, the partition table and the application, which is the update file byte for
# byte (the USB page writes that one), are read back from the file.
# Usage: check-usb.sh <file> <4mb|16mb> <update file>   (classic ESP32: the bootloader is at 0x1000). Needs espflash.
set -euo pipefail
file=${1:?file} app=${3:?update file}
case "${2:?4mb or 16mb}" in
  4mb) bytes=4194304 header=2 table=min_spiffs.csv ;;
  16mb) bytes=16777216 header=4 table=openevse_16mb.csv ;;
  *) echo "unknown flash size: $2" >&2; exit 2 ;;
esac
fail() { echo "FAIL: $file is not the USB file of the $size board: $*" >&2; exit 1; }
size=$2
[ "$(stat -c %s "$file")" = "$bytes" ] || fail "$(stat -c %s "$file") B, not $bytes"
# The first and the fourth byte of the bootloader: its magic number, then the flash size in the high half.
read -r magic _ _ flash < <(od -An -tx1 -j $((0x1000)) -N 4 "$file")
[ "$magic" = e9 ] || fail "no bootloader at 0x1000"
[ "${flash:0:1}" = "$header" ] || fail "the flash size in its header is ${flash:0:1}, not $header"
expected=$(mktemp)
trap 'rm -f "$expected"' EXIT
espflash partition-table --to-binary --output "$expected" "$(dirname "$0")/../../partitions/$table" >/dev/null
[ "$(stat -c %s "$expected")" -ge 192 ] || fail "no partition table made from $table"
cmp -s -i $((0x8000)):0 -n "$(stat -c %s "$expected")" "$file" "$expected" || fail "its partition table is not $table"
cmp -s -i $((0x10000)):0 -n "$(stat -c %s "$app")" "$file" "$app" || fail "its application is not $app"
echo "USB file of the $size board: $file"
