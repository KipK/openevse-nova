#!/usr/bin/env bash
# Pull the spike's RAM log ring over HTTP into a file, for boards whose console pin is out of reach.
# Usage: spikes/tools/pull-log.sh <ip> <outfile>      (Ctrl-C to stop)
# Polls GET /log?since=<last seq> every 2 s and appends the lines (`<seq> <line>`). A device reboot
# (X-Uptime-Ms drops, or X-Log-Last < last seen: seq restarts at 1) writes a `# device rebooted`
# marker and continues from seq 0. Evicted lines show up as `<seq> # gap: ...` lines from the device.
# Feed the file to tests/golden/log2rapi.py to turn the raw RAPI lines into a golden capture.
set -euo pipefail
ip=${1:?usage: pull-log.sh <ip> <outfile>}
out=${2:?usage: pull-log.sh <ip> <outfile>}
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
trap 'echo "stopped; last seq $last, log in $out" >&2; exit 0' INT TERM

last=0
prev_up=-1
down=0
touch "$out"
echo "pulling http://$ip/log into $out (Ctrl-C to stop)" >&2
while true; do
  if curl -sS --max-time 10 -D "$tmp/h" -o "$tmp/b" "http://$ip/log?since=$last" 2>"$tmp/e"; then
    [ "$down" = 1 ] && echo "device reachable again" >&2
    down=0
    hdr_last=$(tr -d '\r' <"$tmp/h" | awk -F': *' 'tolower($1)=="x-log-last"{print $2}')
    hdr_up=$(tr -d '\r' <"$tmp/h" | awk -F': *' 'tolower($1)=="x-uptime-ms"{print $2}')
    if [ -z "$hdr_last" ] || [ -z "$hdr_up" ]; then
      echo "unexpected reply (no X-Log-Last / X-Uptime-Ms), is this a spike?" >&2
    elif [ "$hdr_up" -lt "$prev_up" ] || [ "$hdr_last" -lt "$last" ]; then
      echo "# device rebooted (uptime ${hdr_up} ms, last seq ${hdr_last} < ${last})" | tee -a "$out" >&2
      last=0
      prev_up=$hdr_up
      continue # refetch from the start of the new boot right away
    else
      prev_up=$hdr_up
      if [ -s "$tmp/b" ]; then
        cat "$tmp/b" >>"$out"
        # gap lines carry seq (first retained - 1), so the file's last line has the highest seq
        new=$(awk 'END{print $1}' "$tmp/b")
        case "$new" in '' | *[!0-9]*) ;; *) last=$new ;; esac
      fi
    fi
  else
    if [ "$down" = 0 ]; then echo "device unreachable: $(cat "$tmp/e")" >&2; fi
    down=1
  fi
  sleep 2 &
  wait $!
done
