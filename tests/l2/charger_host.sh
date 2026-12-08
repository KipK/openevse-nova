#!/usr/bin/env bash
# L2: evse_core::charger::Charger on the host <-> nova-rapi-relay --strict <-> OpenEVSE_Emulator (Docker).
# Host-side run of the charger core (m1-charge-control tasks 6.3, 6.4): the example drives user commands, button
# presses ($AN), the simulator's own sleep, an injected $AB and cuts, and exits non-zero on a failed check.
# Usage: [NOVA_L2_AUGMENT=0|1] tests/l2/charger_host.sh [repo root] [out dir]   (defaults: this repo, a new temp dir)
# NOVA_L2_AUGMENT=1 (default) runs the relay with --augment (heartbeat, $SV, $SB, $FF emulated); 0 keeps the bare
# simulator and the charger must fail closed. Takes about 6 min (augmented) or 4 min (bare): the minimum off time
# is 60 s and is not shortened for tests. NOVA_L2_TIMEOUT_S (default 900) bounds the host run, so a relay that never
# connects or a stalled scenario fails instead of hanging.
set -euo pipefail
root=${1:-$(cd "$(dirname "$0")/../.." && pwd)}; out=${2:-$(mktemp -d)}
echo "logs in $out" >&2
image=${NOVA_L2_SIM_IMAGE:-ghcr.io/jeremypoulter/openevse_emulator@sha256:098acf70827ffc51756f3292e07bac6ee6f1b67d9defe649b53321d167fbaa49}
name=nova-charger-host-sim
augment=${NOVA_L2_AUGMENT:-1}
relay_flags=(--strict); host_flags=()
if [ "$augment" = 1 ]; then relay_flags+=(--augment); host_flags+=(--augment); fi
relay_pid=; host_pid=
cleanup() {
  [ -n "$relay_pid" ] && kill "$relay_pid" 2>/dev/null || true
  [ -n "$host_pid" ] && kill "$host_pid" 2>/dev/null || true
  docker stop "$name" >/dev/null 2>&1 || true
}
trap cleanup EXIT
. "$HOME/.cargo/env"
(cd "$root" && cargo build -q -p evse-core --example charger_host)
docker run -d --rm --name "$name" -p 127.0.0.1:8023:8023 -p 127.0.0.1:8080:8080 \
  -e SERIAL_MODE=tcp "$image" >/dev/null
sim_up=0
for _ in $(seq 1 50); do (exec 3<>/dev/tcp/127.0.0.1/8023) 2>/dev/null && { sim_up=1; break; }; sleep 0.2; done
if [ "$sim_up" != 1 ]; then
  docker logs "$name" >"$out/sim.log" 2>&1 || true
  echo "simulator port 8023 never opened (see $out/sim.log)" >&2
  exit 1
fi
sleep 2
timeout "${NOVA_L2_TIMEOUT_S:-900}" "${CARGO_TARGET_DIR:-$root/target}/debug/examples/charger_host" "${host_flags[@]}" \
  >"$out/charger_host.out" 2>&1 &
host_pid=$!
sleep 0.5
(cd "$root/tools/nova-rapi-relay" && exec .venv/bin/python -m nova_rapi_relay --esp 127.0.0.1:5556 \
  --evse 127.0.0.1:8023 --control 127.0.0.1:5558 --log "$out/relay.log" "${relay_flags[@]}") >"$out/relay.out" 2>&1 &
relay_pid=$!
rc=0; wait "$host_pid" || rc=$?
host_pid=
docker logs "$name" >"$out/sim.log" 2>&1 || true
[ "$rc" = 124 ] && echo "charger_host timed out after ${NOVA_L2_TIMEOUT_S:-900} s" >&2
echo "charger_host exit: $rc"
exit "$rc"
