#!/usr/bin/env bash
# Build a bench image of a spike with the settings from .local/bench.env.
#
# Usage: spikes/build-bench.sh <fw-nostd|fw-std> [esp32|esp32s3] [tls|notls] [--fail-boot] [extra cargo args]
#   defaults: esp32 tls
#   --fail-boot  deliberately failing image for the rollback test
#                (fw-nostd: NOVA_OTA_FAIL_BOOT=1, fw-std: --features fail-boot)
# Config file: .local/bench.env (template: spikes/bench.env.example); override with NOVA_BENCH_ENV=path.
# Output: spikes/<spike>/dist/<spike>-<chip>-<tls>.bin (app slot; upload it with `curl --data-binary @file.bin http://<ip>/update`) and, for fw-nostd and fw-std,
#         .merged.bin (full flash from 0x0: replaces the bootloader and erases nvs/otadata).
set -euo pipefail
repo=$(cd "$(dirname "$0")/.." && pwd)
spike=${1:?usage: build-bench.sh <fw-nostd|fw-std> [esp32|esp32s3] [tls|notls] [--fail-boot]}; shift
case "$spike" in fw-nostd|fw-std) ;; *) echo "unknown spike: $spike" >&2; exit 2 ;; esac
chip=esp32; tls=tls; fail_boot=0; extra=()
for a in "$@"; do
  case "$a" in
    esp32|esp32s3) chip=$a ;;
    tls|notls) tls=$a ;;
    --fail-boot) fail_boot=1 ;;
    *) extra+=("$a") ;;
  esac
done

cfg=${NOVA_BENCH_ENV:-$repo/.local/bench.env}
if [ ! -f "$cfg" ]; then
  echo "missing $cfg — copy spikes/bench.env.example there and fill it in" >&2; exit 1
fi
# Export every non-empty assignment; empty values are unset so option_env!() sees "not set".
set -a; . "$cfg"; set +a
for v in $(grep -oE '^[A-Z_][A-Z0-9_]*=' "$cfg" | tr -d '='); do
  [ -n "${!v:-}" ] || unset "$v"
done

. "$HOME/.cargo/env"
. "$HOME/export-esp.sh"

if [ "$fail_boot" = 1 ]; then
  if [ "$spike" = fw-nostd ]; then export NOVA_OTA_FAIL_BOOT=1; else extra+=(--features fail-boot); fi
fi

set_vars=$(grep -oE '^NOVA_[A-Z_]+=' "$cfg" | tr -d '=' | while read -r v; do [ -n "${!v:-}" ] && printf ' %s' "$v"; done || true)
echo "building $spike $chip $tls$([ "$fail_boot" = 1 ] && echo ' FAIL-BOOT') (config: $cfg; set:$set_vars)"
d=$repo/spikes/$spike/dist
keep=$(mktemp -d)
if [ "$fail_boot" = 1 ]; then  # build.sh reuses the normal image names: set the good images aside
  for ext in bin merged.bin; do
    if [ -f "$d/$spike-$chip-$tls.$ext" ]; then mv "$d/$spike-$chip-$tls.$ext" "$keep/"; fi
  done
fi
"$repo/spikes/$spike/build.sh" "$chip" "$tls" "${extra[@]}"

# The spikes' build.sh don't tag fail-boot images: rename them so they can't be mistaken for good ones.
if [ "$fail_boot" = 1 ]; then
  for ext in bin merged.bin; do
    if [ -f "$d/$spike-$chip-$tls.$ext" ]; then mv "$d/$spike-$chip-$tls.$ext" "$d/$spike-$chip-$tls-failboot.$ext"; fi
    if [ -f "$keep/$spike-$chip-$tls.$ext" ]; then mv "$keep/$spike-$chip-$tls.$ext" "$d/"; fi
  done
  ls -l "$d/$spike-$chip-$tls-failboot."*
fi
rmdir "$keep" 2>/dev/null || true
