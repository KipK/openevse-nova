"""L2: repeated handshakes on one unit per layout (change `m6-tls-client` task 3.2), the unit and the figures of
test_tls_timing.py: three P-384 signatures, the longest chain accepted (three RSA certificates up to an RSA 4096
authority), 4 false intermediates; then Offs at other moments of a handshake. The stack's high-water mark is the
highest since the unit started, so a later test's holds the earlier ones'. The times are not the board's (see
test_tls_timing.py). L2 evidence only.
"""
import pytest

from console_support import api, emu_log, stats_reset
from test_http import wait_until
from test_tls_timing import LAYOUTS, OFF_STORED_MS, _charger, _check, _costs, _figures, _off_during
from test_tls_timing import pytestmark  # noqa: F401 - the same switches
from tls_support import P384_ROOT, RSA_ROOT, connect, fixture, tls_server


@pytest.fixture(scope="module", params=LAYOUTS)
def charger(request):
    with _charger(request.param, "series") as unit:
        unit["layout"] = request.param
        yield unit


def _series(unit, name: str, chain: str, authority: int, count: int, error: str | None) -> dict:
    stats_reset(unit)
    times = []
    with tls_server(*fixture(chain)) as server:
        for _ in range(count):
            doc = connect(unit, server.port, authority=authority)
            assert doc["error"] == error, doc
            times.append(doc["handshake_ms"])
    figures = {"handshake_ms": [min(times), max(times)], "signatures": doc["signatures"], **_costs(unit)}
    _figures(f"{unit['layout']}, {count} x {name}", figures)
    _check(figures)
    return figures


def test_scenario_p384_chain_repeated(charger):
    assert _series(charger, "three P-384 signatures", "server-p384", P384_ROOT, 5, None)["signatures"] == 3


def test_scenario_longest_chain_accepted(charger):
    assert _series(charger, "longest chain, RSA 4096", "server-rsa", RSA_ROOT, 5, None)["signatures"] == 2


def test_scenario_four_false_intermediates(charger):
    figures = _series(charger, "4 false intermediates", "server-forged", RSA_ROOT, 3, "tls_certificate")
    assert figures["signatures"] <= 3, figures


def test_scenario_off_at_other_moments(charger):
    """Offs at other moments of a handshake, one after the other: at most the first one collects."""
    stats_reset(charger)
    for after_ms in (0, 50, 250, 550):
        off = _off_during(charger, after_ms)
        _figures(f"{charger['layout']}, off {after_ms} ms after the ClientHello, series", off)
        assert off["off_stored_ms"] <= OFF_STORED_MS, off
        mark = len(emu_log(charger))
        assert api(charger, "POST", "/api/v1/commands/mode", {"mode": "normal"})[0] == 200
        wait_until(lambda: "config: UserStored" in emu_log(charger)[mark:], timeout_s=60, what="Normal stored")
    figures = _costs(charger)
    _figures(f"{charger['layout']}, offs during handshakes", figures)
    _check(figures)
