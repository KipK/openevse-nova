"""L2: the `sntp` task and the random-number rules of firmware/esp32 (change m1-firmware-integration, tasks 4.4
and 4.5, design D11 and D13; spec `network` "SNTP queries the configured server on schedule"; m1-config spec
`wall-clock` and its task 6.4), booted in esp-emu alone with a Python SNTP responder (`sntp_server.py`).

How the host is reached: esp-emu's user-mode network redirects traffic to its gateway (`10.0.2.1` with
`net=10.0.2.0/24`) to 127.0.0.1 on the host, so the stored SNTP server is the IPv4 literal `10.0.2.1` (the spec
allows one: `validate::check_sntp_server`). esp-emu's DNS forwarder only relays to the host's own resolvers (no
hosts file), so no name can be made to resolve to the gateway: the DNS path is checked against a public name in
the optional `test_scenario_real_server_through_dns`. Port 123 is privileged, so test images are built with
`NOVA_SNTP_PORT=12123` (ci-run.sh does) and the responder listens on that port (`NOVA_L2_SNTP_PORT`).

What this proves is the emulated chain only (esp-emu's network, a Python responder): the firmware's behaviour
on the real network, the real clock and a real server's replies are not hardware-verified (L3, task 9.x).
"Temporary limits are accepted once the clock is synced" is L1 (crates/evse-core, charge-control) plus the hand-off
checked here (`control: wall clock set`); the HTTP surface for it arrives with group 5.

Switched on by NOVA_L2_SNTP=1 (ci-run.sh sets it for `nova` images), esp32s3 only (on the classic chip esp-emu 1.5.0
never returns from `WifiController::new`). Logs in `artifacts/sntp/`.
"""
import os
import re
import shutil
import time
from pathlib import Path

import pytest

from margins import EMU_SLACK_MS, EMU_SLACK_S
from nvs_support import boot, copy_with_nvs, nova_nvs_image
from sntp_server import SntpServer
from test_network import _lines

pytestmark = pytest.mark.skipif(os.environ.get("NOVA_L2_SNTP") != "1", reason="NOVA_L2_SNTP not set")

PORT = int(os.environ.get("NOVA_L2_SNTP_PORT", "12123"))
GATEWAY = "10.0.2.1"
ACCEPTED = "control: wall clock set"
SYNCED = "sntp: clock Some(Synced { last_sync_age_s: 0 })"


def _missing(reason: str) -> None:
    if os.environ.get("NOVA_L2_STRICT") == "1":
        pytest.fail(reason)
    pytest.skip(reason)


@pytest.fixture(scope="module")
def image() -> Path:
    path = Path(os.environ.get("NOVA_L2_IMAGE", ""))
    if not path.is_file():
        _missing(f"firmware image not found: {path} (set NOVA_L2_IMAGE)")
    if shutil.which("esp-emu") is None:
        _missing("esp-emu not on PATH")
    if shutil.which("cargo") is None:
        _missing("cargo not on PATH (needed to run tools/nova-nvs)")
    return path


@pytest.fixture(scope="module")
def chip(image: Path) -> str:
    chip = os.environ.get("NOVA_L2_CHIP") or ("esp32s3" if "esp32s3" in image.name else "esp32")
    if chip != "esp32s3":
        pytest.skip("esp32 emu image: esp-emu never returns from WifiController::new, the sntp task never runs")
    return chip


@pytest.fixture(scope="module")
def workdir() -> Path:
    base = Path(os.environ.get("NOVA_L2_ARTIFACTS", Path(__file__).parent / "artifacts")) / "sntp"
    shutil.rmtree(base, ignore_errors=True)
    base.mkdir(parents=True)
    return base


def _run(image: Path, chip: str, workdir: Path, name: str, behaviours: list[str], *, timeout_s: int,
         until: tuple[str, ...] = (ACCEPTED,), server: str = GATEWAY):
    """One boot of the station fixture with `server` stored as the SNTP server and the responder scripted with
    `behaviours`; it ends when every line of `until` is there (`nvs_support.boot`), or after `timeout_s`. Returns the
    console text, the responder's requests (host monotonic s, nonce, behaviour) and
    the host clock (s) when the run ended."""
    nvs = nova_nvs_image(workdir, name, ["--fixture", "l2", "--sntp-server", server])
    flash = copy_with_nvs(image, workdir, name, nvs)
    with SntpServer(PORT, behaviours) as srv:
        text = boot(chip, flash, workdir / f"{name}.log", "--timeout", f"{timeout_s}s", until=until,
                    wall_s=timeout_s + 60)
        requests = srv.snapshot()
    ended = time.time()
    if server:
        assert f"sntp: server '{server}' port {PORT}" in text, \
            f"the image does not use port {PORT}: build it with NOVA_SNTP_PORT={PORT}\n" + _sntp_lines(text)
    return text, requests, ended


def _sntp_lines(text: str) -> str:
    return "\n".join(f"{ms} {m}" for ms, m in _lines(text) if m.startswith(("sntp:", "rng:", "control: wall")))


def _ms(text: str, needle: str, *, after_ms: int = -1) -> int:
    for ms, msg in _lines(text):
        if needle in msg and ms > after_ms:
            return ms
    raise AssertionError(f"{needle!r} not in the log after {after_ms} ms:\n{_sntp_lines(text)}")


def _all_ms(text: str, needle: str) -> list[int]:
    return [ms for ms, msg in _lines(text) if needle in msg]


def _unix_set(text: str) -> int:
    m = re.search(r"control: wall clock set, unix (\d+) s", text)
    assert m, f"the charging core never took a wall clock:\n{_sntp_lines(text)}"
    return int(m[1])


def _assert_clock_unset_until(text: str, ms: int) -> None:
    """Every `clock` status line before `ms` says Unset."""
    for at, msg in _lines(text):
        if msg.startswith("sntp: clock") and at < ms:
            assert "Unset" in msg, f"the clock was not unset at {at} ms: {msg}"


# --- first sync after network up -------------------------------------------------------------------------------

@pytest.fixture(scope="module")
def first_sync(image, chip, workdir):
    # The tests read both lines, and the two cores print them in either order.
    return _run(image, chip, workdir, "first", ["good"], timeout_s=40, until=(ACCEPTED, SYNCED))


def test_scenario_first_sync_after_network_up(first_sync):
    """The station gets an address and the server answers correctly: the query goes out at once, the reply is
    accepted, the clock status is synced with age 0 and the charging core takes the wall clock (spec `network`
    "First sync after network up", `wall-clock` "First valid reply"). The wall clock the core holds is the host's."""
    text, requests, ended = first_sync
    up = _ms(text, "sntp: station has an address")
    sent = _ms(text, "sntp: query sent to 10.0.2.1")
    accepted = _ms(text, "sntp: sample accepted")
    print(f"first query {sent - up} ms after the address (expected at once, under 500 ms)")
    assert sent - up <= 500 + EMU_SLACK_MS, f"the first query must follow the address at once: {sent - up} ms"
    assert len(requests) == 1 and requests[0][2] == "good"
    assert requests[0][1] != b"\0" * 8, "the nonce is not all zeros"
    assert "Synced { last_sync_age_s: 0 }" in text
    _assert_clock_unset_until(text, accepted)
    unix = _unix_set(text)
    assert abs(unix - ended) <= 5, f"core wall clock {unix} s, host {ended:.0f} s"
    assert _ms(text, ACCEPTED) >= accepted


# --- wrong nonce from a local server ---------------------------------------------------------------------------

def test_scenario_wrong_nonce_from_a_local_server(image, chip, workdir):
    """A reply whose originate timestamp is not the nonce sent is ignored: the clock stays unset, nothing reaches
    the charging core, and the next query follows the retry schedule (30 s after the first was sent); `wall-clock`
    "Spoofed reply". The same server then answers correctly and that one is accepted."""
    text, requests, _ = _run(image, chip, workdir, "nonce", ["wrong_nonce", "good"], timeout_s=60)
    refused = _ms(text, "reply refused: NonceMismatch")
    accepted = _ms(text, "sntp: sample accepted")
    assert refused < accepted
    assert "clock Some(Unset), refused replies 1" in text
    _assert_clock_unset_until(text, accepted)
    assert _ms(text, ACCEPTED) >= accepted and len(_all_ms(text, ACCEPTED)) == 1
    assert [r[2] for r in requests] == ["wrong_nonce", "good"]
    assert requests[0][1] != requests[1][1], "a fresh nonce per query"
    apart = requests[1][0] - requests[0][0]
    print(f"retry {apart:.1f} s after the first query (spec 30 s)")
    assert 29 <= apart <= 31 + EMU_SLACK_S, "the retry comes 30 s after the first query"
    assert re.search(r"no reply, next query in 2[45] s", text), "5 s were spent waiting, 30 s from the send"


# --- kiss-o'-death ---------------------------------------------------------------------------------------------

def test_scenario_kiss_o_death(image, chip, workdir):
    """A reply with stratum 0 is ignored and the next query waits at least 3600 s (`wall-clock` "Kiss-o'-death",
    m1-config 6.4 "stratum 0"). The 30 s retry of an ordinary failure does not happen: the run lasts 45 s, and the
    log gives the schedule (an hour is not waited out)."""
    text, requests, _ = _run(image, chip, workdir, "kod", ["kod", "good"], timeout_s=45, until=())
    assert "reply refused: KissODeath" in text
    m = re.search(r"sntp: kiss-o'-death, next query in (\d+) s", text)
    assert m and 3595 <= int(m[1]) <= 3600, _sntp_lines(text)
    assert len(requests) == 1, "no query within 45 s of a kiss-o'-death"
    assert not _all_ms(text, ACCEPTED) and "clock Some(Unset)" in text
    _assert_clock_unset_until(text, 10 ** 9)


# --- unsynchronised server -------------------------------------------------------------------------------------

def test_scenario_unsynchronised_server(image, chip, workdir):
    """A reply with leap indicator 3 is ignored (`wall-clock` "Unsynchronised server"): the clock stays unset and
    nothing reaches the charging core. The run ends at the status line after the refusal."""
    text, requests, _ = _run(image, chip, workdir, "li3", ["li3"], timeout_s=30, until=("refused replies 1",))
    assert "reply refused: Unsynchronised" in text
    assert "clock Some(Unset), refused replies 1" in text
    assert "sntp: sample accepted" not in text and not _all_ms(text, ACCEPTED)
    assert [r[2] for r in requests] == ["li3"]


# --- time in 1970 ----------------------------------------------------------------------------------------------

def test_scenario_time_in_1970(image, chip, workdir):
    """An otherwise valid reply with a time before the firmware build time is refused and counted as implausible
    (`wall-clock` "Time in 1970"; the responder sends 2020-01-01); the clock stays unset."""
    text, requests, _ = _run(image, chip, workdir, "old", ["old_time"], timeout_s=30,
                             until=("refused replies 1, implausible 1",))
    assert "reply refused: Implausible" in text
    assert "clock Some(Unset), refused replies 1, implausible 1" in text
    assert "sntp: sample accepted" not in text and not _all_ms(text, ACCEPTED)


# --- server unreachable: the backoff schedule -------------------------------------------------------------------

# Queries at 0, 30, 90, 210, 450 s after the address, i.e. gaps of 30, 60, 120, 240 s; `next query in` is read
# after the 5 s wait for a reply, so 5 s under the schedule: 25, 55, 115, 235 and, at the 300 s cap, 295.
GAPS_S = [30, 60, 120, 240]
NEXT_S = [25, 55, 115, 235, 295]


def _unreachable(image, chip, workdir, queries: int) -> None:
    # A plain substring, so drop the last digit: the firmware prints whole seconds and a query sent 1 ms late reads
    # 234 for 235, which the exact number never matches (the run then timed out).
    # No earlier line of the schedule shares these prefixes (`2`, `5`, `11`, `23`, `29` in that order).
    text, requests, _ = _run(image, chip, workdir, f"silent{queries}", ["silent"], timeout_s=40 + 120 * queries,
                             until=(f"no reply, next query in {str(NEXT_S[queries - 1])[:-1]}",))
    sent = _all_ms(text, "sntp: query sent to 10.0.2.1")
    assert len(sent) == queries, _sntp_lines(text)
    gaps = [(b - a) / 1000 for a, b in zip(sent, sent[1:])]
    host_gaps = [b[0] - a[0] for a, b in zip(requests, requests[1:])]
    for got, host, want in zip(gaps, host_gaps, GAPS_S):
        assert abs(got - want) <= 1.5, f"query gaps {gaps}, expected {GAPS_S[:queries - 1]} s"
        assert -1.5 <= host - want <= 1.5 + EMU_SLACK_S, f"gaps seen by the responder: {host_gaps}"
    print(f"query gaps, s: device {gaps}, responder {[round(g, 1) for g in host_gaps]} (spec {GAPS_S[:queries - 1]})")
    nexts = [int(m[1]) for _, msg in _lines(text) if (m := re.search(r"no reply, next query in (\d+) s", msg))]
    assert nexts == pytest.approx(NEXT_S[:queries], abs=1), nexts
    assert not _all_ms(text, ACCEPTED)
    _assert_clock_unset_until(text, 10 ** 9)


def test_scenario_server_unreachable(image, chip, workdir):
    """The network is up and the server never answers: queries go out 0, 30 and 90 s after the address (gaps 30 and
    60 s: the backoff doubles) and the clock stays unset (`wall-clock` "Server unreachable", m1-config 6.4 "backoff
    schedule"). About 100 s. The doubling arithmetic and the 300 s cap are the machine's, checked at L1
    (crates/config/tests/clock.rs); the full schedule at L2 is the opt-in test below."""
    _unreachable(image, chip, workdir, 3)


@pytest.mark.skipif(os.environ.get("NOVA_L2_SNTP_FULL") != "1", reason="NOVA_L2_SNTP_FULL=1 runs the 8 minute schedule")
def test_scenario_server_unreachable_full_schedule(image, chip, workdir):
    """The whole schedule of the scenario: queries 0, 30, 90, 210 and 450 s after the address, the next one 300 s
    after the fifth (the cap). About 8 minutes (esp-emu runs in real time); opt-in, not in CI."""
    _unreachable(image, chip, workdir, 5)


# --- empty server ----------------------------------------------------------------------------------------------

def test_scenario_empty_server_disables_sntp(image, chip, workdir):
    """An empty SNTP server setting disables queries (`wall-clock` "SNTP retry and refresh schedule", `network`)."""
    text, requests, _ = _run(image, chip, workdir, "empty", ["good"], timeout_s=15, until=(), server="")
    assert "sntp: disabled, no server stored" in text
    assert "sntp: query sent" not in text and not requests
    assert re.search(r"net: station address 10\.0\.2\.\d+", text), "the station was up, so the silence is the setting"


# --- random draws wait for the radio (task 4.5) ----------------------------------------------------------------

def test_scenario_random_draws_wait_for_the_radio(first_sync):
    """Task 4.5 / design D13: the TRNG source is enabled once, a draw made before the radio started is refused
    (the test image probes it at boot), and the first embassy-net seed and the first SNTP nonce come after the
    radio started. Order of the console lines, so L2 only: whether the hardware generator is random at those
    points is the bench's (m1-api-v1 8.2, task 9.8)."""
    text, _, _ = first_sync
    # Exact lines, in order: source, refused probe, radio, seed, nonce, then the first query.
    lines = [m for _, m in _lines(text)]
    expected = [
        "rng: TRNG source enabled and kept, draws refused until the radio has started",
        "rng: probe: the draw before the radio was refused",
        "rng: radio started, draws allowed",
        "rng: first NetSeed draw, 16 bytes",
        "rng: first SntpNonce draw, 8 bytes",
    ]
    positions = [lines.index(m) for m in expected]
    assert positions == sorted(positions), f"rng log order: {positions}"
    assert positions[-1] < next(i for i, m in enumerate(lines) if m.startswith("sntp: query sent"))
    assert text.count("draw refused") == 1 and "BeforeRadio draw refused" in text, "only the probe was refused"
    assert "UNEXPECTED" not in text


# --- a real server through DNS (optional) ----------------------------------------------------------------------

@pytest.mark.skipif(not os.environ.get("NOVA_L2_SNTP_REAL_IMAGE"),
                    reason="NOVA_L2_SNTP_REAL_IMAGE (a test image built without NOVA_SNTP_PORT) not set")
def test_scenario_real_server_through_dns(chip, workdir):
    """m1-config 6.4 "against a real server", and the DNS path: the default `pool.ntp.org` is resolved by esp-emu's
    DNS forwarder (the host's resolvers) and queried on port 123 through esp-emu's NAT. Needs the internet and an
    image built without `NOVA_SNTP_PORT`; run by hand, not in CI."""
    image = Path(os.environ["NOVA_L2_SNTP_REAL_IMAGE"])
    nvs = nova_nvs_image(workdir, "real", ["--fixture", "l2"])
    flash = copy_with_nvs(image, workdir, "real", nvs)
    text = boot(chip, flash, workdir / "real.log", "--timeout", "60s", until=(ACCEPTED, SYNCED))
    assert "sntp: server 'pool.ntp.org' port 123" in text, _sntp_lines(text)
    assert re.search(r"sntp: query sent to \d+\.\d+\.\d+\.\d+:123", text), "the name was resolved"
    assert "Synced { last_sync_age_s: 0 }" in text, _sntp_lines(text)
    assert abs(_unix_set(text) - time.time()) <= 10
