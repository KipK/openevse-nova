"""Self-check for log2rapi.py. Run: python3 -m pytest tests/golden"""
import log2rapi as l2r

# fw-std console (with colour), fw-nostd console, pull-log prefix: all carry the same `rapi:` line.
LOG = r"""
\x1b[0;32mI (1200) rapi: 1200 TX $GV^35\r\x1b[0m
I (1230) rapi: 1230 RX $OK 8.2.1 5.1.0 :01^3E\r
   1234 INFO  rapi: 1234 TX $GS :02^5B\r
17 I (1300) rapi: 1300 RX $OK 03 1234 03 
18 I (1301) rapi: 1301 RX 0140 :02^4A\r
19 I (1320) rapi: 1320 RX \n\x00\xffa\\b
20 # device rebooted (uptime 900 ms, last seq 20 < 99)
21 something unrelated
""".replace(r"\x1b", "\x1b").lstrip("\n")


def test_extracts_and_reassembles():
    recs = list(l2r.convert(LOG.splitlines()))
    assert recs == [
        (1200, ">", b"$GV^35\r"),
        (1230, "<", b"$OK 8.2.1 5.1.0 :01^3E\r"),
        (1234, ">", b"$GS :02^5B\r"),
        # one reply split over two log lines, joined; time of the first chunk
        (1300, "<", b"$OK 03 1234 03 0140 :02^4A\r"),
        # leading LF dropped, partial junk written at the reboot marker, backslash kept
        (1320, "<", b"\x00\xffa\\b"),
    ]


def test_output_matches_golden_format():
    text = l2r.render(l2r.convert(LOG.splitlines()), "unit test")
    lines = text.splitlines()
    assert lines[0] == "# source: unit test"
    assert lines[1].startswith("# converted by log2rapi.py")
    assert "1200 > $GV^35\\r" in lines
    assert "1320 < \\x00\\xffa\\\\b" in lines
    # the golden harness splits on the first two spaces and unescapes the rest
    for line in lines:
        if not line.startswith("#") and line:
            ms, d, rest = line.split(" ", 2)
            assert ms.isdigit() and d in "<>"
            assert l2r.unescape(rest)


def test_idle_gap_flushes_partial_and_bad_escape_is_skipped():
    log = ["rapi: 100 RX 0", "rapi: 900 RX $OK :01^00\\r", "rapi: 901 RX \\q"]
    warns = []
    recs = list(l2r.convert(log, warn=warns.append))
    assert recs == [(100, "<", b"0"), (900, "<", b"$OK :01^00\r")]
    assert len(warns) == 1


def test_escape_roundtrip():
    data = bytes(range(256))
    assert l2r.unescape(l2r.escape(data)) == data
