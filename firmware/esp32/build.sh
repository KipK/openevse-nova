#!/usr/bin/env bash
# Usage: ./build.sh <release|test|emu> <esp32|esp32s3> [--nvs <image>] [--version-suffix <s>] [--fail-boot <s>] [--fail-boot-early] [-- extra cargo args]
#   release  no hooks, hardware image (the one that ships)
#   test     `test-hooks`: esp32s3 for L2, esp32 for bench hardware
#   emu      `test-hooks` + `emu-poll-rx` + `emu-console-uart0`: esp32 only, esp-emu only, NEVER flashed
#            on hardware (its console is UART0 = the controller's RAPI line on openevse_wifi_v1)
#   --version-suffix <s>  `test` only: NOVA_VERSION (and the app descriptor version) becomes
#            `<crate>+<describe>.<s>` (<= 8 chars of [A-Za-z0-9.-]), so two builds of one commit differ (m1-ota 3.0).
#            The images are named `nova-test-<chip>-<s>`.
#   --fail-boot <seconds>  `test` only: the `fail-boot` feature, the image panics that many seconds after start
#            (rollback probe); <seconds> may be a decimal such as 0.5 (1 ms to 3600 s). The images are named
#            `nova-test-<chip>-fail-boot`, with `-<s>` after it when a suffix is given.
#   --fail-boot-early  with --fail-boot: the panic comes before the self-mark's invalidating write (spin in `storage::boot`),
#            so the entry stays bootable and the boots loop (m1-ota design D5/D7 residual, task 3.6).
# Needs:  source ~/.cargo/env && . ~/export-esp.sh
# Output: dist/nova-<kind>-<chip>.bin (app image) and .merged.bin (bootloader + partition table
#         [+ nvs image, never in a release] + app, for esp-emu), plus the size report.
#         `release esp32` also makes .merged-16mb.bin from the same ELF. The two are the USB files of a 4 MB and of a
#         16 MB board; the build fails when check-usb.sh does not read back their table and flash size.
#         Fails when the app image is larger than its gate: 1,671,168 B for `release esp32` (85 % of the 1,966,080 B
#         OTA slot; spec firmware-runtime),
#         1,769,472 B (90 %) for the images that never ship: `test`, `emu` and `release esp32s3`, which only runs
#         in the emulator (`m6-tls-client` design D10).
#         NOVA_SIZE_GATE overrides the gate of any kind
#         (to lower it, for the "Oversized image" check). build.rs also fails when the embedded UI exceeds
#         134,656 B gzipped.
# A `release` build ends with `help: vX.Y.Z` or `help: vX.Y.Z-beta.N` (the commit has this version tag and the tree
#         is clean), else `help: main`.
# Every build also checks the hand-over note's address (`.rtc_slow.persistent` = the note alone, 16 B, at
#         `_rtc_slow_persistent_start`; needs `xtensa-esp32-elf-nm`, or NOVA_NM).
# NOVA_SIZE_REPORT=<file> appends one line per build (kind, chip, size, gate, headroom, extra cargo args) to <file>.
# NOVA_LINT=1 runs `cargo clippy -D warnings` for the same kind and chip instead of building images.
# Only this script sets NOVA_IMAGE; build.rs refuses every other combination (design D13).
# Reproducible: SOURCE_DATE_EPOCH defaults to the commit time, and build-machine paths are remapped.
set -euo pipefail
kind=${1:?kind release|test|emu}; chip=${2:?chip esp32|esp32s3}; shift 2
nvs=; suffix=; fail_boot=; early=
while [ $# -gt 0 ]; do
  case "$1" in
    --nvs) nvs=${2:?--nvs needs an image}; shift 2 ;;
    --version-suffix) suffix=${2:?--version-suffix needs a value}; shift 2 ;;
    --fail-boot) fail_boot=${2:?--fail-boot needs seconds}; shift 2 ;;
    --fail-boot-early) early=1; shift ;;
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
# Both are test-image knobs (build.rs refuses them elsewhere; the check here gives the shorter message).
if [ -n "$suffix$fail_boot$early" ] && [ "$kind" != test ]; then
  echo "--version-suffix, --fail-boot and --fail-boot-early are for the test image kind only" >&2; exit 2
fi
# Its merged files are those of a first installation: they hold no settings.
if [ -n "$nvs" ] && [ "$kind" = release ]; then
  echo "--nvs is for the test and emu image kinds only" >&2; exit 2
fi
tag=
if [ -n "$fail_boot" ]; then
  case "$fail_boot" in ''|*[!0-9.]*|.*|*.*.*|*.) echo "--fail-boot needs seconds (a number, 3 decimals at most)" >&2; exit 2 ;; esac
  features="$features,fail-boot"; export NOVA_FAIL_BOOT_S=$fail_boot; tag=-fail-boot
fi
if [ -n "$suffix" ]; then export NOVA_VERSION_SUFFIX=$suffix; tag=$tag-$suffix; else unset NOVA_VERSION_SUFFIX; fi
[ -n "$fail_boot" ] || unset NOVA_FAIL_BOOT_S
if [ -n "$early" ]; then
  [ -n "$fail_boot" ] || { echo "--fail-boot-early needs --fail-boot <seconds>" >&2; exit 2; }
  export NOVA_FAIL_BOOT_EARLY=1
else
  unset NOVA_FAIL_BOOT_EARLY
fi
cd "$(dirname "$0")"
# Size gates (spec firmware-runtime): 85 % of the OTA slot for the image that ships, TLS included
# (`m6-language-packs` D12); 90 % for the others (`m6-tls-client` D10). NOVA_SIZE_GATE overrides the gate of any
# image (to lower it).
case "$kind-$chip" in
  release-esp32) gate=${NOVA_SIZE_GATE:-1671168} ;;
  *) gate=${NOVA_SIZE_GATE:-1769472} ;;
esac
target=xtensa-$chip-none-elf
part=../../partitions/min_spiffs.csv

# Two builds of one commit from the same path embed the same bytes (task 1.5): the build time of esp-bootloader-esp-idf
# follows SOURCE_DATE_EPOCH, which defaults to the commit time (never "now").
if [ -z "${SOURCE_DATE_EPOCH:-}" ]; then
  SOURCE_DATE_EPOCH=$(git log -1 --format=%ct 2>/dev/null || true)
fi
export SOURCE_DATE_EPOCH=${SOURCE_DATE_EPOCH:-1767225600}

# build.rs watches `src` and the refs, not the rest of the tree. This makes it run again when the tree turns
# dirty or clean, so that `-dirty`, and so `help:`, never comes from an earlier build.
NOVA_TREE_STATE=$(git describe --always --dirty 2>/dev/null || true)
export NOVA_TREE_STATE

# Machine-independent paths in panic locations and debug info: no home directory in the image. The bytes
# are the same for two builds from the same path only: cargo puts the absolute path of the crates outside
# the firmware's workspace in `-C metadata`, which no remap changes. RUSTFLAGS replaces `.cargo/config.toml`
# `build.rustflags`, so the linker flag of that file is repeated here. On a match the LAST remap
# wins, so the more specific prefixes come last.
# Limit: RUSTFLAGS is split on spaces, so a checkout, target or toolchain path containing a space breaks
# these flags (CARGO_ENCODED_RUSTFLAGS would lift it; not worth it for this repository's paths).
root=$(cd ../.. && pwd)
tdir=$(realpath -m "${CARGO_TARGET_DIR:-target}")
cargo_home=${CARGO_HOME:-$HOME/.cargo}
sysroot=$(rustc --print sysroot)
export RUSTFLAGS="-C link-arg=-nostartfiles \
 --remap-path-prefix=$sysroot=/rust \
 --remap-path-prefix=$cargo_home/registry/src=/cargo-registry \
 --remap-path-prefix=$cargo_home/git/checkouts=/cargo-git \
 --remap-path-prefix=$root=/nova \
 --remap-path-prefix=$tdir=/target"
# `sha2`: its default unrolls the 64 rounds (10 KB), and the rest of the image is built for size (`update-dependencies` 1.4).
RUSTFLAGS+=' --cfg sha2_backend_soft="compact"'

# esp-hal defaults to a minimum chip revision of v3.0 on esp32 and espflash writes it into the image
# header, so the bootloader of a first-generation OpenEVSE WiFi v1 board (ESP32 v1.0) refuses the image
# ("Image requires chip rev", bench 2026-12-09, task 1.6). esp32 only: on esp32s3 "100" would mean v1.0
# and refuse the v0.x chips of esp-emu. Chips older than v3.0 run single-core (errata CPU-3.10,
# `src/cores.rs`, design D16).
if [ "$chip" = esp32 ]; then export ESP_HAL_CONFIG_MIN_CHIP_REVISION=100; fi

# No file names and line numbers for panics on esp32: a panic prints nothing there, in any image kind
# (README "Console and panics"); -6,608 B on `release esp32` (change `flash-build-settings` D2). Unstable compiler
# option. Remove it first if a panic is ever printed on this chip.
if [ "$chip" = esp32 ]; then RUSTFLAGS+=" -Zlocation-detail=none"; fi

export NOVA_IMAGE=$kind
if [ "${NOVA_LINT:-}" = 1 ]; then
  exec cargo clippy --release --no-default-features --features "$features" --target "$target" "$@" -- -D warnings
fi
cargo build --release --no-default-features --features "$features" --target "$target" "$@"
elf=${CARGO_TARGET_DIR:-target}/$target/release/nova-esp32
# The hand-over note (`m2-ota-not-while-charging` design A18, task 3.6): its static must sit at
# `_rtc_slow_persistent_start` and be the only persistent static of the image, so that the address of
# the words never depends on the build (each persistent static is its own input section, ordered
# by the linker). 16 B: the 12 B of the note, and the word of an encrypted MQTT attempt (`m6-mqtt-tls` D6).
# Any other static in `.rtc_slow.persistent` fails the build.
nm=${NOVA_NM:-xtensa-esp32-elf-nm}
command -v "$nm" >/dev/null || { echo "FAIL: $nm not found (source ~/export-esp.sh)" >&2; exit 1; }
symbols=$("$nm" -n "$elf")
rtc_start=$(awk '$3 == "_rtc_slow_persistent_start" { print $1 }' <<<"$symbols")
rtc_end=$(awk '$3 == "_rtc_slow_persistent_end" { print $1 }' <<<"$symbols")
if [ -z "$rtc_start" ] || [ -z "$rtc_end" ]; then
  echo "FAIL: no _rtc_slow_persistent_start/_end in the ELF" >&2; exit 1
fi
if [ "$rtc_start" != 50000000 ]; then
  echo "FAIL: _rtc_slow_persistent_start is $rtc_start, not 50000000 (the start of RTC slow memory)" >&2; exit 1
fi
if [ $((16#$rtc_end - 16#$rtc_start)) -ne 16 ]; then
  echo "FAIL: .rtc_slow.persistent is $((16#$rtc_end - 16#$rtc_start)) B, not the 16 B of the hand-over note" >&2; exit 1
fi
# Symbol addresses are fixed-width hex: compared as strings (the `""` keeps awk from reading them as numbers).
rtc_statics=$(awk -v s="$rtc_start" -v e="$rtc_end" '$2 != "A" && ($1 "") >= (s "") && ($1 "") < (e "") { print $1, $3 }' <<<"$symbols")
if [ "$(wc -l <<<"$rtc_statics")" -ne 1 ] || ! grep -Eq "^$rtc_start .*handover_note.*NOTE$" <<<"$rtc_statics"; then
  echo "FAIL: .rtc_slow.persistent must hold only the hand-over note, at _rtc_slow_persistent_start; found:" >&2
  echo "$rtc_statics" >&2; exit 1
fi
mkdir -p dist
app=dist/nova-$kind-$chip$tag.bin
merged=dist/nova-$kind-$chip$tag.merged.bin
espflash save-image --chip "$chip" --flash-size 4mb --partition-table "$part" "$elf" "$app"
size=$(stat -c %s "$app")
echo "app image: $size B (gate $gate B, slot 1966080 B, headroom $((gate - size)) B)"
# CI: one labelled line per build into the size report that the workflows upload (the set-aside variants of
# tests/l2/ci-run.sh differ from the image under test only by their extra cargo arguments).
if [ -n "${NOVA_SIZE_REPORT:-}" ]; then
  mkdir -p "$(dirname "$NOVA_SIZE_REPORT")"
  echo "$kind $chip app=$size B gate=$gate B headroom=$((gate - size)) B${*:+ extra=\"$*\"}" >> "$NOVA_SIZE_REPORT"
fi
if [ "$size" -gt "$gate" ]; then
  echo "FAIL: app image $size B exceeds the gate of $gate B" >&2
  exit 1
fi
espflash save-image --chip "$chip" --merge --flash-size 4mb --partition-table "$part" "$elf" "$merged"
if [ -n "$nvs" ]; then
  # The merged image starts at flash offset 0, so a partition sits at its table offset.
  read -r off len < <(awk -F'[ ,]+' '$1=="nvs"{print $4, $5}' "$part")
  if [ -z "${off:-}" ] || [ -z "${len:-}" ]; then
    echo "FAIL: no nvs row in $part" >&2
    exit 1
  fi
  nvs_size=$(stat -c %s "$nvs")
  if [ "$nvs_size" -gt $((len)) ]; then
    echo "FAIL: nvs image $nvs_size B is larger than the nvs partition ($((len)) B)" >&2
    exit 1
  fi
  dd if="$nvs" of="$merged" bs=1 seek=$((off)) conv=notrunc status=none
  echo "nvs image $nvs ($nvs_size B) written at $off"
fi
ls -l "$app" "$merged"
if [ "$kind-$chip" = release-esp32 ]; then
  merged16=${merged%.bin}-16mb.bin
  espflash save-image --chip esp32 --merge --flash-size 16mb --partition-table ../../partitions/openevse_16mb.csv "$elf" "$merged16"
  # espflash writes the flash size in the header of the application too, and its sum again: put the update file back,
  # the same for both boards. The bootloader reads the size in its own header.
  dd if="$app" of="$merged16" bs=65536 seek=1 conv=notrunc status=none
  ./check-usb.sh "$merged" 4mb "$app"
  ./check-usb.sh "$merged16" 16mb "$app"
fi
# The online help that this image reads (`m2-online-help` D4), taken from the image itself (app descriptor:
# version, 32 bytes at offset 48) and not asked to git again, so that a stale build shows. Same rule as the
# UI (`helpRef`): a published version alone, a beta or not, is that tag, anything else is `main`. Publish only an
# image that names its tag.
if [ "$kind" = release ]; then
  revision=$(dd if="$app" bs=1 skip=48 count=32 status=none | tr -d '\0')
  revision=${revision#*+}
  n='(0|[1-9][0-9]{0,4})'
  [[ $revision =~ ^v$n\.$n\.$n(-beta\.[1-9][0-9]?)?$ ]] || revision=main
  echo "help: $revision"
fi
