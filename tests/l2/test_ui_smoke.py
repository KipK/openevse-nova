"""L2: the embedded Web UI in a real browser against the emulated unit (change `m1-web-ui`, task 9.1; specs `web-ui`
"A lost controller link is a major fault", "Loss of the browser connection is detected and shown", "The UI reconnects
and resyncs without polling", "The developer zone hosts the console view").

Chromium (headless, Playwright for Python) loads the UI the unit itself serves, through esp-emu's `hostfwd`, on the
full chain of `test_reset.chain_unit` (esp-emu with the `test` image, nova-rapi-relay with `--augment`, the
OpenEVSE_Emulator simulator, a vehicle charging at 16 A; claimed and commissioned, so the first-run setup does not
take over). The unit answers only `Host: 10.0.2.2` and the stream's Origin check wants the page's own origin, so the
browser is told to resolve `10.0.2.2` to the forwarded port (`--host-resolver-rules`): the page's origin is the
station address, exactly as on a LAN, and the firmware's checks are not weakened.

One test, in the order of the task's steps (each one needs the state the previous left); a failure writes a screenshot
and the page's text to `artifacts/ui-smoke/`:
1. the UI loads from the image and the stream opens ("Nova online");
2. the live state: charging, a measured current figure, the allowed maximum;
3. pause round trip: the click reaches the relay (`$FS`), the state confirms, then Resume and the charge returns;
4. a Nova restart (esp-emu `reset`): "No connection to the charger" with the last values greyed, then the page
   reconnects and resyncs by itself (no reload) and shows the charge again;
5. a RAPI link cut (relay `cut`): "Charging controller not responding" with no current figure anywhere;
6. the two faults differ (D3: wording, placement, header chip, values greyed vs hidden), and neither is the other;
7. Settings > Developer > "Open console": console lines arrive over the stream, and the page never requested
   `/api/v1/console` (every request and WebSocket of the page is recorded).

Texts are the English locale (`web-ui/src/locales/en.json`, the browser's language is en-US) and ARIA roles, no CSS
classes. L2 evidence only: an emulated chip and a simulated controller, a desktop Chromium; no phone, no hardware.
Switched on by NOVA_L2_HTTP=1 (NOVA_L2_CONTROL=1 and NOVA_L2_AUGMENT=1 for the chain), esp32s3 only. Needs Playwright
for Python and its Chromium (tests/l2/README.md "Web UI smoke").
"""
import os
import re
import time
from pathlib import Path

import pytest

from test_http import STATION, wait_until
from test_reset import BANNER, CHARGE_WAIT_S, _log, _relay_cmds_from, _state, chain_unit
from test_scenarios import _cut, _wait_state
from test_smoke_chain import _control

try:
    from playwright.sync_api import expect, sync_playwright
except ImportError:  # reported by `unit_page`: a setup error under NOVA_L2_STRICT, a skip otherwise
    sync_playwright = None

pytestmark = pytest.mark.skipif(os.environ.get("NOVA_L2_HTTP") != "1", reason="NOVA_L2_HTTP not set")

# The UI's own texts (web-ui/src/locales/en.json); a changed text is a failure here, on purpose.
NO_CONNECTION = "No connection to the charger. Reconnecting…"
CONTROLLER_DOWN = "Charging controller not responding"
CONTROLLER_EXPLANATION = "Nova can neither measure nor control charging."
# A current as the Charge screen prints it: "16 A", "15.9 A". The fault states print "—" instead.
AMPS = re.compile(r"\b\d+(?:[.,]\d+)? A\b")
# `rapi: <ms> TX|RX ...`: the frame lines of the unit's own log ring (m1-debug-console design D2).
RAPI_LINE = re.compile(r"rapi: \d+ (?:TX|RX) ")
PAGE_WAIT_MS = 30_000          # a state the page shows once the unit has said it
RESTART_WAIT_MS = 180_000      # esp-emu boots the guest in tens of seconds on a loaded host
CUT_S = 25                     # past the link supervision, well under the 30 s heartbeat (no fallback current)
ORIGIN = f"http://{STATION}"


def _missing(reason: str) -> None:
    if os.environ.get("NOVA_L2_STRICT") == "1":
        pytest.fail(reason)
    pytest.skip(reason)


class Recorder:
    """Everything the page asks the network for: HTTP requests, WebSockets and the frames of those."""

    def __init__(self, page):
        self.requests: list[str] = []
        self.sockets: list[str] = []
        self.sent: list[str] = []
        self.received: list[str] = []
        self.timeline: list[str] = []  # (host seconds, event): what the page saw of its stream, for a failure's report
        page.on("request", lambda r: self.requests.append(f"{r.method} {r.url}"))
        page.on("websocket", self._socket)

    def _socket(self, ws) -> None:
        self.sockets.append(ws.url)
        self.timeline.append(f"{time.monotonic():.1f} stream opened")
        ws.on("close", lambda _: self.timeline.append(f"{time.monotonic():.1f} stream closed"))
        ws.on("socketerror", lambda e: self.timeline.append(f"{time.monotonic():.1f} stream error {e}"))
        ws.on("framesent", lambda p: self.sent.append(p if isinstance(p, str) else p.decode("utf-8", "replace")))
        ws.on("framereceived", lambda p: self.received.append(p if isinstance(p, str) else p.decode("utf-8", "replace")))


@pytest.fixture(scope="module")
def unit_page(request):
    image = Path(os.environ.get("NOVA_L2_IMAGE", ""))
    if os.environ.get("NOVA_L2_AUGMENT") != "1":
        _missing("the heartbeat model needs the relay's --augment (NOVA_L2_AUGMENT=1)")
    if sync_playwright is None:
        _missing("Playwright for Python is not installed (tests/l2/README.md, \"Web UI smoke\")")
    workdir = Path(os.environ.get("NOVA_L2_ARTIFACTS", Path(__file__).parent / "artifacts")) / "ui-smoke"
    with chain_unit(image, workdir / "chain", emu_timeout="1800s") as unit:
        _wait_state(unit, lambda s: s["status"]["kind"] == "charging" and s["link"] == "up", "the charge to start",
                    CHARGE_WAIT_S)
        with sync_playwright() as pw:
            try:
                browser = pw.chromium.launch(
                    headless=True, args=[f"--host-resolver-rules=MAP {STATION} 127.0.0.1:{unit['port']}"])
            except Exception as e:  # noqa: BLE001 - a missing browser build is a setup error
                _missing(f"Chromium cannot start ({e}); run `playwright install chromium` (README \"Web UI smoke\")")
            context = browser.new_context(locale="en-US", viewport={"width": 1280, "height": 720})
            page = context.new_page()
            page.add_init_script(FAULT_WATCH)
            page.set_default_timeout(PAGE_WAIT_MS)
            expect.set_options(timeout=PAGE_WAIT_MS)
            try:
                yield unit, page, Recorder(page), workdir
            finally:
                browser.close()


# Installed in every page before its own scripts: once armed, it records the text of <main> and the state of its buttons
# the first time the "no connection" strip is in the document.
FAULT_WATCH = """
window.__fault = { armed: false, seen: null, arm() { this.armed = true; this.seen = null; } };
new MutationObserver(() => {
  const f = window.__fault, body = document.body;
  if (!f.armed || !body || !body.innerText.includes(%r)) return;
  const main = document.querySelector('main');
  f.armed = false;
  f.seen = { main: main.innerText, buttons: [...main.querySelectorAll('button')].map(b => [b.innerText.trim(), b.disabled]) };
}).observe(document, { subtree: true, childList: true, characterData: true, attributes: true });
""" % NO_CONNECTION


def _tile(page, label: str) -> str:
    """The text of the figure under a label of the Charge screen, such as "Allowed maximum"."""
    return page.get_by_text(label, exact=True).locator("xpath=..").inner_text()


def _current(page) -> str:
    """The measured current, beside the power in the status block."""
    return page.locator(".status-card .power small").inner_text()


def _main_text(page) -> str:
    return page.get_by_role("main").inner_text()


def _status(page, text: str, timeout: int = PAGE_WAIT_MS) -> None:
    expect(page.get_by_role("heading", name=text, exact=True)).to_be_visible(timeout=timeout)


def _charging(unit) -> bool:
    state = _state(unit["port"])
    return state["status"]["kind"] == "charging" and state["link"] == "up"


def test_scenario_ui_smoke_against_the_emulated_unit(unit_page):
    unit, page, net, workdir = unit_page
    port = unit["port"]
    shots = workdir / "screens"
    shots.mkdir(parents=True, exist_ok=True)

    def step(n: int, what: str) -> None:
        print(f"UI step {n}: {what}", flush=True)
        step.n = n
        page.screenshot(path=str(shots / f"before-{n}.png"))

    try:
        # 1. load the UI from the image
        step(1, "load the UI served by the unit")
        response = page.goto(f"{ORIGIN}/", wait_until="load")
        assert response is not None and response.status == 200, response
        expect(page.get_by_text("Nova online", exact=True)).to_be_visible()
        assert page.url.startswith(ORIGIN), page.url
        # The stream opened on the page's own origin (the firmware's Origin check accepted it), and the page asked for
        # nothing from another host.
        wait_until(lambda: net.sockets, timeout_s=15, what="the page's WebSocket")
        assert all(s == f"ws://{STATION}/api/v1/events" for s in net.sockets), net.sockets
        foreign = [r for r in net.requests if not r.split(" ", 1)[1].startswith(ORIGIN)]
        assert not foreign, foreign

        # 2. the live state
        step(2, "live state")
        _status(page, "Charging now")
        wait_until(lambda: AMPS.search(_current(page)), timeout_s=30, what="a measured current")
        assert "16 A" in _tile(page, "Allowed maximum"), _tile(page, "Allowed maximum")
        assert "16 A" in _tile(page, "Chosen limit"), _tile(page, "Chosen limit")
        assert _state(port)["limits"]["permitted_ma"] == 16_000

        # 3. pause round trip: the click reaches the relay and the state confirms it
        step(3, "pause, then resume")
        relay_from = len(unit["relay_log"].read_text(errors="replace"))
        page.get_by_role("button", name="Pause", exact=True).click()
        _status(page, "Charging paused")
        expect(page.get_by_role("button", name="Resume", exact=True)).to_be_enabled()
        state = _state(port)
        assert state["requested"]["kind"] == "pause" and state["status"]["paused_by"] == "user_pause", state
        assert "FS" in _relay_cmds_from(unit, relay_from), "the pause never reached the controller as `$FS`"
        # The minimum time between a pause and a resume refuses an early click (`too_soon`, shown as "Try again in
        # m:ss", the button off until then); the user clicks again once it has passed.
        resume = page.get_by_role("button", name="Resume", exact=True)
        resume.click()
        for _ in range(3):
            try:
                wait_until(lambda: _state(port)["requested"]["kind"] == "run", timeout_s=5, what="the resume")
                break
            except AssertionError:
                expect(page.get_by_role("status").filter(has_text="Try again in")).to_be_visible()
                expect(resume).to_be_enabled(timeout=90_000)
                resume.click()
        assert _state(port)["requested"]["kind"] == "run", "the resume was never accepted"
        wait_until(lambda: _charging(unit), timeout_s=CHARGE_WAIT_S, what="the charge to resume", step_s=2)
        _status(page, "Charging now")
        wait_until(lambda: AMPS.search(_current(page)), timeout_s=30, what="a measured current")

        # 4. a Nova restart: "no connection", then reconnect and resync with no reload and no polling
        step(4, "Nova restart")
        page.evaluate("window.__fault.arm()")
        navigations = [r for r in net.requests if r.endswith(f"{ORIGIN}/")]
        sockets_before, banners = len(net.sockets), _log(unit).count(BANNER)
        net.timeline.append(f"{time.monotonic():.1f} emu reset")
        assert _control(unit["emu_ctl"], "reset") == "ok"
        strip = page.get_by_text(NO_CONNECTION)  # not exact: the strip also holds a symbol
        # The strip can be on screen for less than a polling interval (the unit may be back before the 12 s of
        # silence are over, and the page then reconnects at once), so the page itself records what it showed the
        # first time the strip appeared (`FAULT_WATCH`).
        # (`wait_for_function` evaluates a string, which the page's CSP forbids; `evaluate` goes through the protocol.)
        seen = wait_until(lambda: page.evaluate("window.__fault.seen"), timeout_s=60, what="the no-connection strip",
                          step_s=0.2)  # the 12 s silence of design D2 at most
        browser_text = seen["main"]
        # Last values, greyed with their local receive time; every command is off (nothing could confirm it).
        # (`innerText` applies the header chip's `text-transform: uppercase`.)
        assert "local control" in browser_text.lower() and "nova online" not in browser_text.lower(), browser_text
        assert re.search(r"As of \d", browser_text), browser_text
        assert ["Pause", True] in seen["buttons"] or not any(b[0] == "Pause" for b in seen["buttons"]), seen["buttons"]
        wait_until(lambda: _log(unit).count(BANNER) > banners, timeout_s=120, what="the chip to restart", step_s=1)
        expect(strip).to_be_hidden(timeout=RESTART_WAIT_MS)
        expect(page.get_by_text("Nova online", exact=True)).to_be_visible()
        _status(page, "Charging now", timeout=RESTART_WAIT_MS)  # the link resynced and the charge is shown again
        assert len(net.sockets) > sockets_before, "the page did not open a new stream"
        assert [r for r in net.requests if r.endswith(f"{ORIGIN}/")] == navigations, "the page reloaded"
        assert page.evaluate("performance.getEntriesByType('navigation').length") == 1

        # 5. a RAPI link cut: the controller fault, no current figure
        step(5, "RAPI link cut")
        wait_until(lambda: _charging(unit), timeout_s=60, what="the charge before the cut")
        cut = _cut(unit, CUT_S, None)  # returns once the state says the link is down
        _status(page, CONTROLLER_DOWN, timeout=30_000)
        controller_text = _main_text(page)
        page.screenshot(path=str(shots / "controller-fault.png"))
        assert CONTROLLER_EXPLANATION in controller_text, controller_text
        assert not AMPS.search(controller_text), f"a current figure while the controller does not answer: {controller_text}"
        # The hero shows only the status block when no figure is available (m1-web-ui 10.9): no allowed-maximum tile.
        assert page.get_by_text("Allowed maximum", exact=True).count() == 0, _main_text(page)
        controller_chip = page.get_by_text("Nova online", exact=True)
        expect(controller_chip).to_be_visible()
        main_action = page.get_by_role("button", name="Pause", exact=True)
        assert main_action.count() == 0 or main_action.is_disabled()

        # 6. the two faults differ (D3): layer, wording, header chip, values
        step(6, "the two faults differ")
        assert NO_CONNECTION not in controller_text and CONTROLLER_DOWN not in browser_text
        assert CONTROLLER_EXPLANATION not in browser_text and "As of" not in controller_text
        assert AMPS.search(browser_text), f"the browser fault should keep the last values, greyed: {browser_text}"
        assert page.get_by_text(NO_CONNECTION).count() == 0 and page.get_by_text("Local control").count() == 0
        # The cut ends by itself (no heartbeat fallback: CUT_S < 30 s): the page recovers with no action.
        _status(page, "Charging now", timeout=150_000)
        wait_until(lambda: AMPS.search(_current(page)), timeout_s=30, what="a measured current")
        assert cut["start"] <= len(_log(unit))

        # 7. Settings > Developer > Open console: lines arrive over the stream, no /api/v1/console request
        step(7, "developer console over the stream")
        page.get_by_role("navigation").get_by_role("link", name="Settings", exact=True).click()
        page.get_by_text("Developer", exact=True).click()
        page.get_by_role("button", name="Open console", exact=True).click()
        dialog = page.get_by_role("dialog", name="Console")
        expect(dialog).to_be_visible()
        log = dialog.get_by_role("log")
        wait_until(lambda: RAPI_LINE.search(log.inner_text()), timeout_s=30, what="a RAPI frame line in the console")
        first = len(RAPI_LINE.findall(log.inner_text()))
        wait_until(lambda: len(RAPI_LINE.findall(log.inner_text())) > first, timeout_s=30,
                   what="new console lines after the first ones")
        page.screenshot(path=str(shots / "console.png"))
        assert any(f.startswith('{"console"') for f in net.sent), f"no console subscription frame: {net.sent[-5:]}"
        assert any('"type":"console"' in f.replace(" ", "") for f in net.received), "no console message on the stream"
        assert not [r for r in net.requests if "/api/v1/console" in r], net.requests
        assert not [s for s in net.sockets if "console" in s], net.sockets
        assert all(s == f"ws://{STATION}/api/v1/events" for s in net.sockets), net.sockets
        # Closing the view stops the subscription (the page keeps the one stream).
        dialog.get_by_role("button", name="Close", exact=True).click()
        expect(dialog).to_be_hidden()
        wait_until(lambda: any(f.replace(" ", "") == '{"console":null}' for f in net.sent), timeout_s=15,
                   what="the console unsubscription")
        print(f"UI smoke: {len(net.requests)} requests, {len(net.sockets)} streams, no /api/v1/console", flush=True)
    except BaseException:
        n = getattr(step, "n", 0)
        page.screenshot(path=str(shots / f"failed-step-{n}.png"))
        (shots / f"failed-step-{n}.txt").write_text(page.inner_text("body") + "\n\n" + "\n".join(net.requests[-40:]) +
                                                "\n\n" + "\n".join(net.timeline) + f"\nnow {time.monotonic():.1f}")
        raise
