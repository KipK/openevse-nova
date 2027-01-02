#!/usr/bin/env bash
# The files that the USB page reads for one version of the site (change m6-usb-page).
# Usage: site-files.sh <firmware/name directory, holding nova-esp32.bin> [<usb-4mb file> <usb-16mb file>]
# Writes usb-head-4mb.bin and usb-head-16mb.bin (first 65,536 B of each USB file) when they are given, and
# files.json. Fails unless head + application is the USB file without its last 0xFF.
set -euo pipefail
dir=${1:?directory of the version}
app=$dir/nova-esp32.bin
fail() { echo "FAIL: $*" >&2; exit 1; }
[ -s "$app" ] || fail "$app is missing"
[ $# = 1 ] || [ $# = 3 ] || fail "give both USB files, or none"
if [ $# = 3 ]; then
  for pair in "4 $2" "16 $3"; do
    read -r mb usb <<<"$pair"
    head=$dir/usb-head-${mb}mb.bin
    [ "$(stat -c %s "$usb")" = $((mb * 1048576)) ] || fail "$usb is not a whole flash of $mb MB"
    head -c 65536 "$usb" >"$head"
    n=$((65536 + $(stat -c %s "$app")))
    cat "$head" "$app" | cmp -s - <(head -c "$n" "$usb") || fail "$head and $app are not the start of $usb"
    [ "$(tail -c "+$((n + 1))" "$usb" | tr -d '\377' | wc -c)" = 0 ] || fail "$usb holds more than its head and $app"
  done
else
  rm -f "$dir"/usb-head-*.bin
fi
(cd "$dir" && sha256sum -- *.bin) | awk 'BEGIN { s = "{" } { printf "%s\"%s\":\"%s\"", s, $2, $1; s = "," } END { print "}" }' >"$dir/files.json"
