#!/usr/bin/env bash
# One-liner: print the spike's /status (key=value lines). Usage: spikes/tools/status.sh <ip>
set -euo pipefail
exec curl -sS --max-time 5 "http://${1:?usage: status.sh <ip>}/status"
