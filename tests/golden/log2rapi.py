#!/usr/bin/env python3
"""Convert a spike console / pull-log capture into a golden RAPI file (`.rapi`).

Usage: log2rapi.py <in.log> <out.rapi> --source "<free text>"

Input: text whose lines start with the logger prefix and target `rapi`, then `<ms> TX|RX <escaped
bytes>`, as logged by fw-std, fw-nostd and Nova (`   1234 INFO  rapi: 1234 TX $GS :02^5B\\r`, or the
ESP-IDF form `I (1234) rapi: ...`). ANSI colours and pull-log's `<seq> ` prefix are ignored. Nova's
debug console ring and its console message text use the same lines. A `rapi:` that is not directly
behind that prefix (the text of another record, such as `wifi: ... rapi: 1 TX $FF G 0`) is never a
frame (`m1-debug-console` design D3). Escapes in the log: `\\r \\n \\\\ \\xHH`.

Output: the format `crates/rapi/tests/golden.rs` replays: `<ms> <dir> <bytes>`, `>` = TX (Nova to
EVSE), `<` = RX, bytes escaped with `\\r \\n \\\\ \\xHH`. Chunks logged on several lines are joined:
a record ends at a `\\r` (a lone `\\n` after it is dropped, as the firmware does); a partial record
(boot junk without CR) is written as is when the direction changes, when the next chunk arrives more
than 250 ms later, on a device reboot marker or at the end of the input. The record's time is the
time of its first chunk.
"""
import argparse
import re
import sys

# The logger prefix, then target `rapi`: `<ms> <LEVEL> ` (Nova, fw-nostd) or `I (<ms>) ` (ESP-IDF,
# fw-std), after an optional pull-log `<seq> `. Anchored at the start of the line: the text of any
# other record (an SSID, a message) can hold a `rapi:` and even a whole fake prefix, so no search.
LINE = re.compile(
    r"^\s*(?:\d+ )?\s*(?:\d+ +(?:ERROR|WARN|INFO|DEBUG|TRACE) +|[EWIDV] \(\d+\) )"
    r"rapi: (\d+) (TX|RX) (.*)$"
)
ANSI = re.compile(r"\x1b\[[0-9;]*m")
IDLE_FLUSH_MS = 250  # fw-nostd flushes a partial RX line after this much idle time


def unescape(text: str) -> bytes:
    """`\\r \\n \\\\ \\xHH` to bytes; anything else raises ValueError."""
    out = bytearray()
    i = 0
    while i < len(text):
        c = text[i]
        if c != "\\":
            out += c.encode("utf-8")
            i += 1
            continue
        esc = text[i + 1 : i + 2]
        if esc == "r":
            out.append(0x0D)
        elif esc == "n":
            out.append(0x0A)
        elif esc == "\\":
            out.append(0x5C)
        elif esc == "x" and re.fullmatch(r"[0-9a-fA-F]{2}", text[i + 2 : i + 4]):
            out.append(int(text[i + 2 : i + 4], 16))
            i += 2
        else:
            raise ValueError(f"bad escape at {i}: {text[i:i + 4]!r}")
        i += 2
    return bytes(out)


def escape(data: bytes) -> str:
    out = []
    for b in data:
        if b == 0x0D:
            out.append("\\r")
        elif b == 0x0A:
            out.append("\\n")
        elif b == 0x5C:
            out.append("\\\\")
        elif 0x20 <= b <= 0x7E:
            out.append(chr(b))
        else:
            out.append(f"\\x{b:02x}")
    return "".join(out)


def convert(lines, warn=lambda msg: None):
    """Yield `(ms, '>' | '<', bytes)` records from the log lines."""
    buf = {"TX": bytearray(), "RX": bytearray()}
    start = {"TX": 0, "RX": 0}
    last_ms = {"TX": 0, "RX": 0}
    sign = {"TX": ">", "RX": "<"}

    def flush(d):
        if buf[d]:
            rec = (start[d], sign[d], bytes(buf[d]))
            buf[d].clear()
            return [rec]
        return []

    for n, raw in enumerate(lines, 1):
        raw = ANSI.sub("", raw.rstrip("\r\n"))
        if "# device rebooted" in raw:
            yield from flush("TX")
            yield from flush("RX")
            continue
        m = LINE.match(raw)
        if not m:
            continue
        ms, d, text = int(m.group(1)), m.group(2), m.group(3)
        try:
            data = unescape(text)
        except ValueError as e:
            warn(f"line {n}: skipped ({e})")
            continue
        other = "RX" if d == "TX" else "TX"
        yield from flush(other)
        if buf[d] and ms - last_ms[d] > IDLE_FLUSH_MS:
            yield from flush(d)
        last_ms[d] = ms
        for b in data:
            if b == 0x0A and not buf[d] and d == "RX":
                continue  # LF after CR (or a stray one): the firmware skips it too
            if not buf[d]:
                start[d] = ms
            buf[d].append(b)
            if b == 0x0D:
                yield from flush(d)
    yield from flush("TX")
    yield from flush("RX")


def render(records, source: str) -> str:
    records = list(records)
    out = [
        f"# source: {source}",
        "# converted by log2rapi.py (tests/golden/log2rapi.py)",
        f"# records: {len(records)}",
        "",
    ]
    out += [f"{ms} {d} {escape(data)}" for ms, d, data in records]
    return "\n".join(out) + "\n"


def main(argv=None) -> int:
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("log")
    ap.add_argument("rapi")
    ap.add_argument("--source", required=True, help="where the capture came from (board, firmware, date)")
    args = ap.parse_args(argv)
    source = " ".join(args.source.split())  # one comment line
    with open(args.log, encoding="utf-8", errors="replace") as f:
        records = list(convert(f, warn=lambda m: print(f"log2rapi: {m}", file=sys.stderr)))
    with open(args.rapi, "w", encoding="utf-8") as f:
        f.write(render(records, source))
    print(f"log2rapi: {len(records)} records -> {args.rapi}", file=sys.stderr)
    return 0 if records else 1


if __name__ == "__main__":
    sys.exit(main())
