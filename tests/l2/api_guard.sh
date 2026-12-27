#!/usr/bin/env bash
# L2 guard checks of the local API on the emulated `test` image (change m1-firmware-integration task 8.2, m1-api-v1
# task 8.3; design D4 statuses and D9 cross-origin protection): curl against esp-emu's `hostfwd` to the firmware's
# port 80. Exits 0 when every case returns the status (and error code) the design gives, 1 otherwise.
#
#   tests/l2/api_guard.sh [merged-image]      default: firmware/esp32/dist/nova-test-esp32s3.merged.bin
#
# Needs esp-emu, curl, jq, python3 and cargo on PATH. It builds an `nvs` image of a claimed unit on esp-emu's network
# with `tools/nova-nvs` (hostname nova-l2), merges it into a copy of the image and boots that in esp-emu alone: no
# relay and no simulator, as the HTTP guard runs before the charger is asked anything. esp32s3 only (on the classic
# chip esp-emu never returns from `WifiController::new`, so no network task runs there). Logs and the exchanges of
# each case in ${NOVA_L2_ARTIFACTS:-tests/l2/artifacts}/api-guard/. L2 evidence only: the emulated chip and network.
#
# The cases, in order (the lockout comes last because it blocks every login for 30 s):
#   foreign Origin, rebinding Host, trailing-dot Host (403 origin_rejected); an extra host name 403 before it is
#   stored, still 403 after the PUT (applied at restart) and 200 after the restart; look-alike media types 415; an
#   oversized body 413; a WebSocket upgrade with a foreign Origin 403 and a 5th WebSocket client 503; six wrong PINs,
#   the sixth 429 with Retry-After.
set -euo pipefail

root=$(cd "$(dirname "$0")/../.." && pwd)
image=${1:-$root/firmware/esp32/dist/nova-test-esp32s3.merged.bin}
out=${NOVA_L2_ARTIFACTS:-$root/tests/l2/artifacts}/api-guard
pin=482913
unit=10.0.2.2        # esp-emu gives its firmware the .2 of net=10.0.2.0/24
hostname=nova-l2
extra=nova-l2.lan

for tool in esp-emu curl jq python3 cargo; do
  command -v "$tool" >/dev/null || { echo "api_guard: $tool not on PATH" >&2; exit 2; }
done
[ -f "$image" ] || { echo "api_guard: image not found: $image" >&2; exit 2; }
rm -rf "$out"; mkdir -p "$out"

emu_pid=""; holders=()
cleanup() {
  for p in "${holders[@]:-}"; do [ -n "$p" ] && kill "$p" 2>/dev/null || true; done
  [ -n "$emu_pid" ] && kill "$emu_pid" 2>/dev/null || true
}
trap cleanup EXIT

port=$(python3 -c 'import socket; s = socket.socket(); s.bind(("127.0.0.1", 0)); print(s.getsockname()[1])')
base=http://127.0.0.1:$port

# --- the unit: a claimed unit on esp-emu's network ---------------------------------------------------------------
( cd "$root" && printf 'installer_pin=%s\n' "$pin" | cargo run -q -p nova-nvs -- provision --out "$out/unit.nvs" \
    --partition-table partitions/min_spiffs.csv --fixture l2 --hostname "$hostname" --sntp-server "" --secrets - )
nvs_offset=$(awk -F, '{gsub(/ /, "", $1)} $1 == "nvs" {gsub(/ /, "", $4); print $4}' "$root/partitions/min_spiffs.csv")
cp "$image" "$out/unit.merged.bin"
dd if="$out/unit.nvs" of="$out/unit.merged.bin" bs=4096 seek=$((nvs_offset / 4096)) conv=notrunc status=none
ESP_EMU_DISABLE_AUTOUPDATES=1 esp-emu --chip esp32s3 --firmware "$out/unit.merged.bin" --timeout 1200s \
  --net "user,net=10.0.2.0/24,hostfwd=tcp:127.0.0.1:$port-:80" --log-file "$out/emu-host.log" \
  >"$out/emu.log" 2>&1 &
emu_pid=$!

# --- helpers -----------------------------------------------------------------------------------------------------
pass=0; fail=0; n=0
# req <status> <error code or -> <description> <curl args...>   (the URL is the last argument)
req() {
  local want=$1 code=$2 desc=$3; shift 3
  n=$((n + 1))
  local body=$out/case-$n.body hdr=$out/case-$n.headers got
  got=$(curl -s -o "$body" -D "$hdr" -w '%{http_code}' --max-time 20 "$@" || true)
  local why=""
  [ "$got" = "$want" ] || why="status $got, wanted $want"
  if [ -z "$why" ] && [ "$code" != "-" ] && [ "$(jq -r '.error.code // empty' "$body" 2>/dev/null)" != "$code" ]; then
    why="error code $(jq -r '.error.code // empty' "$body" 2>/dev/null), wanted $code"
  fi
  if [ -z "$why" ]; then pass=$((pass + 1)); echo "ok   $n $desc ($got ${code#-})"
  else fail=$((fail + 1)); echo "FAIL $n $desc: $why (see $body)"; fi
}
json_post() { local path=$1 body=$2; shift 2; curl -s --max-time 20 -H "Host: $unit" -H 'Content-Type: application/json' \
  "$@" --data "$body" "$base$path"; }

# Wait until the unit answers on its station address (first boot, Wi-Fi join, the HTTP task).
wait_for() { # wait_for <seconds> <description> <curl args...>
  local limit=$1 what=$2; shift 2
  local end=$((SECONDS + limit))
  until [ "$(curl -s -o /dev/null -w '%{http_code}' --max-time 5 "$@" || true)" = 200 ]; do
    [ $SECONDS -lt $end ] || { echo "api_guard: $what not ready after ${limit}s" >&2; exit 1; }
    sleep 1
  done
}
wait_for 180 "the unit on the station address" -H "Host: $unit" "$base/api/v1/info"

# --- Host and Origin (D9) ----------------------------------------------------------------------------------------
req 200 -               "own address as Host"                                    -H "Host: $unit" "$base/api/v1/info"
req 200 -               "name.local as Host, upper case"                         -H "Host: ${hostname^^}.LOCAL" "$base/api/v1/info"
req 403 origin_rejected "foreign Origin"                                         -H "Host: $unit" -H "Origin: http://evil.example" "$base/api/v1/info"
req 403 origin_rejected "Origin null"                                            -H "Host: $unit" -H "Origin: null" "$base/api/v1/info"
req 403 origin_rejected "rebinding Host"                                         -H "Host: evil.example" "$base/api/v1/info"
req 403 origin_rejected "rebinding Host built on the unit's name"                -H "Host: $hostname.evil.example" "$base/api/v1/info"
req 403 origin_rejected "trailing-dot Host (hostname.local.)"                    -H "Host: $hostname.local." "$base/api/v1/info"
req 403 origin_rejected "trailing-dot Host (address)"                            -H "Host: $unit." "$base/api/v1/info"
req 403 origin_rejected "extra host name before it is stored"                    -H "Host: $extra" "$base/api/v1/state"

# --- an extra host name: stored, still refused until the restart, accepted after it -------------------------------
token=$(json_post /api/v1/auth/login "{\"pin\":\"$pin\"}" | jq -r .token)
[ -n "$token" ] && [ "$token" != null ] || { echo "api_guard: login failed" >&2; exit 1; }
auth=(-H "Authorization: Bearer $token")
system=$(curl -s --max-time 20 -H "Host: $unit" "${auth[@]}" "$base/api/v1/installer/system")
update=$(jq -c '{hostname, sntp_server}' <<<"$system")
names=$(jq -cn --arg name "$extra" '{extra_host_names: [$name]}')
# The system PUT carries no Wi-Fi field (m1-setup-network 4.5, I15), and neither the extra names, which have their own route
# (m3-settings-by-subject D9): 400 invalid_body, nothing stored (the revision check below still reads 1 after the successful
# PUT of the names, so a refused one stored nothing).
for field in '{"wifi_ssid":"other-network"}' '{"wifi_psk":"refused-psk-4821"}' "$names"; do
  req 400 invalid_body "fields of other routes refused by the system PUT ($field)" -X PUT -H "Host: $unit" \
    -H 'Content-Type: application/json' "${auth[@]}" --data "$(jq -c ". + $field" <<<"$update")" "$base/api/v1/installer/system"
  grep -q refused-psk-4821 "$out/case-$n.body" && { fail=$((fail + 1)); echo "FAIL the refusal echoes the password"; }
done
req 200 - "extra host name stored by an installer session (restart required)" -X PUT -H "Host: $unit" \
  -H 'Content-Type: application/json' "${auth[@]}" --data "$names" "$base/api/v1/installer/host-names"
[ "$(jq -r .restart_required "$out/case-$n.body")" = true ] || { fail=$((fail + 1)); echo "FAIL the PUT did not ask for a restart"; }
# The stored record's digest changed with the PUT: the state's revision counter moved (m1-web-ui D17).
rev=$(curl -s --max-time 20 -H "Host: $unit" "$base/api/v1/state" | jq -r .installer.system_rev)
[ "$rev" = 1 ] && echo "ok   system_rev 1 after the host names PUT" || { fail=$((fail + 1)); echo "FAIL system_rev is $rev after the host names PUT, expected 1"; }
req 403 origin_rejected "extra host name stored but not yet applied"           -H "Host: $extra" "$base/api/v1/state"
# The scan route: access control first, then the scan (m1-web-ui task 3.2 gave it a radio; the 404 this file still expected was stale).
req 401 - "wifi-scan without a session" -X POST -H "Host: $unit" -H 'Content-Type: application/json' --data '{}' "$base/api/v1/installer/wifi-scan"
req 200 - "wifi-scan with a session" -X POST -H "Host: $unit" -H 'Content-Type: application/json' \
  "${auth[@]}" --data '{}' "$base/api/v1/installer/wifi-scan"
req 202 - "installer restart"                                                   -X POST -H "Host: $unit" -H 'Content-Type: application/json' \
  "${auth[@]}" --data '{}' "$base/api/v1/installer/restart"
sleep 3   # the old instance may still answer for a moment: wait for it to go, then for the new one
wait_for 180 "the restarted unit under its extra host name" -H "Host: $extra" "$base/api/v1/info"
req 200 -               "extra host name after the restart"                     -H "Host: $extra" "$base/api/v1/state"
req 200 -               "the address still works after the restart"              -H "Host: $unit" "$base/api/v1/state"
req 403 origin_rejected "extra host name with a trailing dot"                    -H "Host: $extra." "$base/api/v1/state"
req 403 origin_rejected "a name next to the stored one"                          -H "Host: x$extra" "$base/api/v1/state"

# --- body: media type and size (D4) ------------------------------------------------------------------------------
for ct in application/jsonx application/json-patch+json application/x-json text/json text/plain; do
  req 415 unsupported_media_type "look-alike media type $ct" -X POST -H "Host: $unit" -H "Content-Type: $ct" \
    --data '{}' "$base/api/v1/commands/pause"
done
req 415 unsupported_media_type "no media type" -X POST -H "Host: $unit" -H 'Content-Type:' --data '{}' "$base/api/v1/commands/pause"
big=$(head -c 1025 /dev/zero | tr '\0' ' ')
req 413 body_too_large "body of 1025 bytes" -X POST -H "Host: $unit" -H 'Content-Type: application/json' --data "$big" "$base/api/v1/commands/pause"
big=$(head -c 20000 /dev/zero | tr '\0' ' ')
req 413 body_too_large "body of 20000 bytes" -X POST -H "Host: $unit" -H 'Content-Type: application/json' --data "$big" "$base/api/v1/commands/pause"

# --- WebSocket upgrade: Origin and the 5th client ----------------------------------------------------------------
ws_headers=(-H 'Connection: Upgrade' -H 'Upgrade: websocket' -H 'Sec-WebSocket-Version: 13' -H 'Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==')
req 403 origin_rejected "WebSocket upgrade with a foreign Origin" -H "Host: $extra" "${ws_headers[@]}" -H "Origin: http://evil.example" "$base/api/v1/events"
req 426 upgrade_required "events without an upgrade" -H "Host: $extra" "$base/api/v1/events"
for i in 1 2 3 4; do   # four clients that stay connected; curl prints the 101 and keeps reading until killed
  curl -s -N --max-time 120 -o "$out/ws-$i.out" -H "Host: $extra" "${ws_headers[@]}" "$base/api/v1/events" &
  holders+=($!)
  sleep 1
done
wait_for 30 "four WebSocket clients" -H "Host: $extra" "$base/api/v1/state"
sleep 3
for i in 1 2 3 4; do
  grep -q '"type":"state"' "$out/ws-$i.out" 2>/dev/null || { fail=$((fail + 1)); echo "FAIL WebSocket client $i never received a state"; }
done
req 503 too_many_clients "5th WebSocket client" -H "Host: $extra" "${ws_headers[@]}" "$base/api/v1/events"
for p in "${holders[@]}"; do kill "$p" 2>/dev/null || true; done
holders=()

# --- six wrong PINs: the sixth is locked out (last: the lock blocks every login for 30 s) ------------------------------
for i in 1 2 3 4 5; do
  req 401 wrong_pin "wrong PIN $i" -X POST -H "Host: $unit" -H 'Content-Type: application/json' --data '{"pin":"000000"}' "$base/api/v1/auth/login"
done
req 429 locked_out "wrong PIN 6" -X POST -H "Host: $unit" -H 'Content-Type: application/json' --data '{"pin":"000000"}' "$base/api/v1/auth/login"
retry=$(sed -n 's/^[Rr]etry-[Aa]fter: *\([0-9]*\).*/\1/p' "$out/case-$n.headers")
if [ -n "$retry" ] && [ "$retry" -ge 1 ] && [ "$retry" -le 30 ]; then
  pass=$((pass + 1)); echo "ok   Retry-After: $retry s"
else
  fail=$((fail + 1)); echo "FAIL Retry-After missing or out of 1..30: '$retry'"
fi
req 429 locked_out "the right PIN is locked out as well" -X POST -H "Host: $unit" -H 'Content-Type: application/json' --data "{\"pin\":\"$pin\"}" "$base/api/v1/auth/login"

echo "api_guard: $pass passed, $fail failed"
[ "$fail" -eq 0 ]
