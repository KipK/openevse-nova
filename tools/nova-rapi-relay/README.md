# nova-rapi-relay

Test relay between the emulated ESP32 UART (a TCP server, e.g. `esp-emu --uart1-tcp`) and the
OpenEVSE controller simulator (a TCP server). It connects to both as a client, reconnects forever,
logs every frame, injects faults on command and can emulate real-controller framing (strict mode).
Python >= 3.11, stdlib only. Tests need pytest.

## Run

```sh
python -m nova_rapi_relay --esp 127.0.0.1:5556 --evse 127.0.0.1:8023 \
    --control 127.0.0.1:5558 --log relay.log [--strict]
```

`--control` is refused unless it binds 127.0.0.1 (the control port is unauthenticated).

## Control interface

Line-based TCP on the control port; each command gets one reply line, `ok` or `err <msg>`
(`status` replies `ok key=value ...`).

| Command | Effect |
|---|---|
| `drop <n>` | drop the next n `$OK`/`$NK` responses (logged as dropped) |
| `delay <ms>` | delay every response by ms (`delay 0` to clear) |
| `corrupt-next` | bad checksum on the next response |
| `inject esp\|evse <line>` | send `<line>` (starting with `$`, no checksum) toward that side; relay appends `^XX` and CR |
| `garbage esp\|evse <hex>` | send raw bytes toward that side |
| `cut <seconds>` | no bytes pass in either direction for that long; traffic during the cut is lost |
| `strict on\|off` | toggle strict framing |
| `status` | connection state and pending faults |

Example: `printf 'inject esp $AB 00 9.0.0.core\n' | nc -q1 127.0.0.1 5558`

## Strict mode

* ESP->EVSE: `:SS` stripped (seq id remembered, FIFO), checksum recomputed, CR line end.
* EVSE->ESP: `$OK/$NK` get the matching ` :SS` appended and the checksum recomputed; CR only (LF removed).
  Async `$AT $AB $AN $WF` are passed through with the checksum recomputed and CR line end.
* Commands longer than 31 bytes (whole line, `$` through the checksum, as received from the ESP, CR excluded)
  are silently dropped and not forwarded. Empty lines are dropped.
* A command with an invalid checksum is not forwarded: the relay answers `$NK^21` without sequence id, like the real controller (`rapi_proc.cpp` tokenize failure). Without `--strict` it is forwarded unchanged.

## Frame log

One line per frame: `<monotonic ms since start> <ESP→EVSE|EVSE→ESP> <forwarded|injected|dropped> <escaped bytes>`
(`\r`, `\n`, `\\`, `\xHH`), plus `EVENT ...` lines for connects, disconnects and cuts.

## Tests

```sh
cd tools/nova-rapi-relay
/usr/bin/python3 -m venv .venv && .venv/bin/pip install pytest
.venv/bin/pytest -q
```

Tests are named after the scenarios of `openspec/changes/m0-foundations/specs/rapi-test-relay/spec.md`.

## Verify against the real simulator

Run from `tools/nova-rapi-relay`; needs Docker and the venv above (or any python3 >= 3.11).

```sh
# 1. controller simulator (TCP RAPI on 8023)
docker run -d --rm --name nova-evse-sim -p 127.0.0.1:8023:8023 -p 127.0.0.1:8080:8080 \
  -e SERIAL_MODE=tcp ghcr.io/jeremypoulter/openevse_emulator:latest
sleep 4

# 2. fake ESP endpoint (TCP server on :5556; sends $GV and $GS, prints the replies, exits 0 on success)
.venv/bin/python examples/fake_esp.py 5556 &
ESP_PID=$!
sleep 0.5

# 3. relay (add --strict to try strict framing)
.venv/bin/python -m nova_rapi_relay --esp 127.0.0.1:5556 --evse 127.0.0.1:8023 \
  --control 127.0.0.1:5558 --log relay.log &
RELAY_PID=$!

wait $ESP_PID; echo "fake ESP exit: $?"
kill $RELAY_PID
cat relay.log

# 4. cleanup
docker stop nova-evse-sim   # --rm removes it
```
