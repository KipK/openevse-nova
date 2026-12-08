#!/usr/bin/env bash
# L2: rapi::link on the host <-> nova-rapi-relay --strict <-> OpenEVSE_Emulator (Docker).
# Host-side run of the link (m1 task 6.4); the example drives target changes, an injected $AB and a cut
# through the relay control port and exits non-zero on a failed check.
# Usage: tests/l2/link_host.sh [repo root] [out dir]   (defaults: this repo, a new temp dir)
set -euo pipefail
root=${1:-$(cd "$(dirname "$0")/../.." && pwd)}; out=${2:-$(mktemp -d)}
echo "logs in $out" >&2
image=${NOVA_L2_SIM_IMAGE:-ghcr.io/jeremypoulter/openevse_emulator@sha256:098acf70827ffc51756f3292e07bac6ee6f1b67d9defe649b53321d167fbaa49}
name=nova-link-host-sim
relay_pid=; host_pid=
cleanup() {
  [ -n "$relay_pid" ] && kill "$relay_pid" 2>/dev/null || true
  [ -n "$host_pid" ] && kill "$host_pid" 2>/dev/null || true
  docker stop "$name" >/dev/null 2>&1 || true
}
trap cleanup EXIT
. "$HOME/.cargo/env"
(cd "$root" && cargo build -q -p rapi --example link_host)
docker run -d --rm --name "$name" -p 127.0.0.1:8023:8023 -p 127.0.0.1:8080:8080 \
  -e SERIAL_MODE=tcp "$image" >/dev/null
for _ in $(seq 1 50); do (exec 3<>/dev/tcp/127.0.0.1/8023) 2>/dev/null && break; sleep 0.2; done
sleep 2
"$root/target/debug/examples/link_host" >"$out/link_host.out" 2>&1 &
host_pid=$!
sleep 0.5
(cd "$root/tools/nova-rapi-relay" && exec .venv/bin/python -m nova_rapi_relay --esp 127.0.0.1:5556 \
  --evse 127.0.0.1:8023 --control 127.0.0.1:5558 --log "$out/relay.log" --strict) >"$out/relay.out" 2>&1 &
relay_pid=$!
rc=0; wait "$host_pid" || rc=$?
host_pid=
docker logs "$name" >"$out/sim.log" 2>&1 || true
echo "link_host exit: $rc"
exit "$rc"
