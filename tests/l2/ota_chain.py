"""Support of the chain-level OTA tests (change m1-ota, tasks 3.3 to 3.6): test_ota_timing.py, test_ota_refusals.py,
test_ota_hooks.py and test_ota_rollback.py. L2 evidence only (esp-emu, the simulator container, the relay).

The module-level tests of test_ota.py run on one esp-emu unit without a controller. These need the chain of
`test_reset.chain_unit` (simulator behind nova-rapi-relay `--augment`, a vehicle plugged in and charging at 16 A),
so they wrap that unit in `ChainEmu`, an object with the three attributes the helpers of test_ota.py use (`port`,
`log`, `read_region`), and reuse those helpers (`curl_upload`, `_otadata`, `_erases`, the image crafting) as they are.

Images (built by `firmware/esp32/build.sh test esp32s3 ...`, see tests/l2/README.md "OTA tests"):
  NOVA_L2_OTA_A   merged image A (`--version-suffix a`), the unit boots it from `ota_0`
  NOVA_L2_OTA_B   app image B (`--version-suffix b`), the other Nova image
  NOVA_L2_OTA_FAIL_10, _FAIL_0_5, _FAIL_EARLY   app images that panic 10 s, 0.5 s and 0.5 s before the self-mark
  NOVA_L2_FOREIGN the `spikes/fw-nostd` esp32s3 app image (its `project_name` is not Nova's)
Defaults are `firmware/esp32/dist/nova-test-esp32s3-{a.merged,b,fail-boot-f,fail-boot-g,fail-boot-e}.bin` and
`spikes/fw-nostd/dist/fw-nostd-esp32s3-tls.bin` (the last one is not built by this repository's CI).
"""
import json
import os
import re
import shutil
import threading
import time
from pathlib import Path

import pytest

import nvs_support as nv
from console_support import try_state
from test_http import STATION, Emu, http_request, wait_until
from test_ota import (BANNER, MARKED, OTA_0, SWITCHED, _image, _image_len, _info, _log, _login, _otadata,
                      curl_upload)
from test_reset import CHARGE_WAIT_S, _sim, _state, chain_unit
from test_scenarios import _RX_OK, _TX, _wait_state
from test_smoke_chain import _control, _relay_events  # noqa: F401  (re-exported)

REPO = nv.REPO
DIST = REPO / "firmware" / "esp32" / "dist"
ARTIFACTS = Path(os.environ.get("NOVA_L2_ARTIFACTS", Path(__file__).parent / "artifacts"))
ROUTE_STATS = "/debug/stats"
JSON = {"Content-Type": "application/json"}
# `ota: upload N: <bytes> B into ota_X, <sectors> sectors at ...`: the start of an update on the console.
UPLOAD_STARTED = re.compile(r"^\s*(\d+) INFO\s+nova_esp32::ota: ota: upload (\d+): \d+ B into ota_\d", re.M)
VERIFIED = re.compile(r"^\s*(\d+) INFO\s+nova_esp32::ota: ota: upload (\d+) written and verified", re.M)
USER_STORED = re.compile(r"^\s*(\d+) +INFO +\S+: config: UserStored$", re.M)


class ChainEmu:
    """The chain unit as test_ota.py's helpers see an `Emu`: `port`, `log`, `read_region`."""

    read_region = Emu.read_region

    def __init__(self, unit: dict):
        self.unit = unit
        self.port = unit["port"]
        self.log = unit["emu_log"]
        self.control_port = unit["emu_ctl"]
        self.workdir: Path = unit["workdir"]


def ota_images(workdir: Path) -> dict:
    """Image A (merged, the unit boots it), B and A's app image (uploads)."""
    if os.environ.get("NOVA_L2_CHIP", "esp32s3") != "esp32s3":
        pytest.skip("esp32 emu image: esp-emu never returns from WifiController::new, no network task runs")
    for tool in ("esp-emu", "cargo", "curl", "docker"):
        if shutil.which(tool) is None:
            _missing(f"{tool} not on PATH")
    if os.environ.get("NOVA_L2_AUGMENT") != "1" or os.environ.get("NOVA_L2_CONTROL") != "1":
        _missing("the chain needs NOVA_L2_AUGMENT=1 and NOVA_L2_CONTROL=1")
    a_merged = _image("NOVA_L2_OTA_A", "nova-test-esp32s3-a.merged.bin")
    b = _image("NOVA_L2_OTA_B", "nova-test-esp32s3-b.bin")
    workdir.mkdir(parents=True, exist_ok=True)
    a_app = workdir / "a.bin"
    raw = a_merged.read_bytes()[OTA_0:]
    a_app.write_bytes(raw[:_image_len(raw)])
    return {"a_merged": a_merged, "b": b, "a": a_app}


def optional_image(env: str, default: Path) -> Path:
    path = Path(os.environ.get(env, default))
    if not path.is_file():
        _missing(f"{path} not found (set {env})")
    return path


def _missing(reason: str) -> None:
    if os.environ.get("NOVA_L2_STRICT") == "1":
        pytest.fail(reason)
    pytest.skip(reason)


def chain_ota_unit(images: dict, workdir: Path, emu_timeout: str = "7200s"):
    """The chain unit running image A, charging at 16 A, as a context manager yielding a `ChainEmu`."""
    import contextlib

    @contextlib.contextmanager
    def run():
        with chain_unit(images["a_merged"], workdir, emu_timeout=emu_timeout) as unit:
            _wait_state(unit, lambda s: s["status"]["kind"] == "charging" and s["link"] == "up",
                        "the charge to start", CHARGE_WAIT_S)
            wait_until(lambda: "OTA slots, running ota_" in _log_of(unit), timeout_s=30, what="the published OTA state")
            yield ChainEmu(unit)
    return run()


def _log_of(unit: dict) -> str:
    return unit["emu_log"].read_text(errors="replace")


# ---- the unit's state -------------------------------------------------------------------------------------------

def build_suffix(emu: ChainEmu) -> str:
    """The last character of `/api/v1/info` `build`: `a`, `b`, ... the version suffix of the running image."""
    return _info(emu)["build"].rsplit(".", 1)[-1]


def banners(emu: ChainEmu) -> int:
    return _log(emu).count(BANNER)


def after_last_banner(emu: ChainEmu) -> str:
    text = _log(emu)
    return text[text.rfind(BANNER):]


def wait_confirmed_boot(emu: ChainEmu, count: int, suffix: str | None = None, timeout_s: float = 150) -> int:
    """After an update's restart: the banner count went above `count`, the API answers (with `suffix` as the
    image's version suffix), and the image marked itself valid (about 31 s after the boot). Returns the mark's
    guest time after the boot."""
    wait_until(lambda: banners(emu) > count, timeout_s=timeout_s, what="the restart")
    if suffix:
        wait_until(lambda: build_suffix(emu) == suffix, timeout_s=timeout_s, what=f"image {suffix} on the API")
    marked = wait_until(lambda: MARKED.search(after_last_banner(emu)), timeout_s=90, what="the image mark")
    return int(marked.group(1))


def wait_confirmed(emu: ChainEmu, timeout_s: float = 90) -> None:
    """The running image accepts an upload: the first boot of the unit (blank `otadata`, confirmed from the start), an
    image that logged its mark, or a boot of an image whose `otadata` state was already Valid (a restart after the mark)."""
    wait_until(lambda: banners(emu) == 1 or MARKED.search(after_last_banner(emu))
               or ALREADY_VALID.search(after_last_banner(emu)), timeout_s=timeout_s,
               what="the running image confirmed")


def wait_charging(emu: ChainEmu, timeout_s: float = 240) -> dict:
    return _wait_state(emu.unit, lambda s: s["status"]["kind"] == "charging" and s["link"] == "up",
                       "charging with the link up", timeout_s)


def stats(emu: ChainEmu) -> dict:
    status, _, doc = http_request(emu.port, "GET", ROUTE_STATS, timeout=10)
    assert status == 200, (status, doc)
    return doc


def uptime_ms(emu: ChainEmu) -> int:
    return stats(emu)["uptime_ms"]


def post_json(emu: ChainEmu, path: str, body: dict, timeout: float = 20, headers: dict | None = None):
    return http_request(emu.port, "POST", path, headers={**JSON, **(headers or {})},
                        body=json.dumps(body).encode(), timeout=timeout)


def sim_status(emu: ChainEmu) -> dict:
    return json.loads(_sim(emu.unit["sim_http"], "GET", "/api/evse/status"))


def relay_state(emu: ChainEmu) -> dict[str, str]:
    reply = _control(emu.unit["relay_ctl"], "state")
    assert reply.startswith("ok "), reply
    return dict(kv.split("=", 1) for kv in reply[3:].split())


def relay_text(emu: ChainEmu, start: int = 0) -> str:
    return emu.unit["relay_log"].read_text(errors="replace")[start:]


# ---- the console's figures --------------------------------------------------------------------------------------

def tx_stamps(console: str) -> list[tuple[int, str]]:
    """(guest ms, body) of every command Nova wrote, in order."""
    return [(int(m.group(1)), m.group(2)) for m in _TX.finditer(console)]


def rx_stamps(console: str) -> list[int]:
    return [int(m.group(1)) for m in _RX_OK.finditer(console)]


def worst_gap(stamps: list[int]) -> int:
    return max((b - a for a, b in zip(stamps, stamps[1:])), default=0)


def window(console: str, start_ms: int, end_ms: int) -> str:
    """The console lines whose guest stamp is in [start_ms, end_ms]."""
    out = []
    for line in console.splitlines():
        m = re.match(r"^\s*(\d+) ", line)
        if m and start_ms <= int(m.group(1)) <= end_ms:
            out.append(line)
    return "\n".join(out)


def pulses(console: str) -> list[int]:
    """Guest stamps of the heartbeat pulses: a bare `$SY :<seq>`, not the configuration `$SY <i> <a>`."""
    return [int(m.group(1)) for m in re.finditer(r"^\s*(\d+) INFO +rapi: \d+ TX \$SY :", console, re.M)]


def ratio(start: tuple[int, float], end: tuple[int, float]) -> float:
    """Guest ms per host ms between two (guest uptime, host monotonic) samples."""
    return (end[0] - start[0]) / max(1e-3, (end[1] - start[1]) * 1000)


def sample_clock(emu: ChainEmu) -> tuple[int, float]:
    return uptime_ms(emu), time.monotonic()


class Sampler(threading.Thread):
    """Samples the simulator and the state resource every `period_s` host seconds until stopped."""

    def __init__(self, emu: ChainEmu, period_s: float = 1.0, state: bool = True):
        super().__init__(daemon=True)
        self.emu, self.period_s, self.state = emu, period_s, state
        self.stop_flag = threading.Event()
        self.rows: list[dict] = []

    def run(self) -> None:
        while not self.stop_flag.is_set():
            row: dict = {"t": time.monotonic()}
            try:
                s = sim_status(self.emu)
                row.update(amps=s["actual_current"], capacity=s["current_capacity"])
            except Exception as e:  # the simulator is local and does not fail; a hiccup is a gap in the rows
                row["sim_error"] = repr(e)
            if self.state:
                try:
                    status, _, doc = http_request(self.emu.port, "GET", "/api/v1/state", timeout=5)
                    if status == 200:
                        row.update(link=doc["link"], kind=doc["status"]["kind"], update=doc.get("firmware_update"),
                                   mode=doc.get("mode"))
                except Exception as e:  # the unit restarts during an update: no answer is expected then
                    row["state_error"] = type(e).__name__
            self.rows.append(row)
            self.stop_flag.wait(self.period_s)

    def finish(self) -> list[dict]:
        self.stop_flag.set()
        self.join(timeout=30)
        return self.rows


def run_upload(emu: ChainEmu, body: Path, token: str, **kw) -> dict:
    """`curl_upload` in a thread; the result dict fills in when the upload ends."""
    result: dict = {}
    t = threading.Thread(target=lambda: result.update(curl_upload(emu, body, emu.workdir, token=token, **kw)))
    t.start()
    result["_thread"] = t
    return result


def login_token(emu: ChainEmu) -> str:
    return _login(emu)


def otadata_now(emu: ChainEmu) -> bytes:
    return _otadata(emu, emu.workdir)


def flash_now(emu: ChainEmu, name: str) -> bytes:
    """The whole flash as the running machine sees it."""
    return emu.read_region(0, 4 * 1024 * 1024, emu.workdir / name)


# ---- the update hold (change m2-ota-not-while-charging, group 6) and the hand-over note (m2-pause-across-restart) ---

# Log lines of the changes (firmware/esp32/src: handover_note.rs, ota.rs, http/upload.rs).
NOTE_BOOT = re.compile(r"^\s*(\d+) INFO\s+\S+: boot: hand-over note (valid|none|stale)", re.M)
# A `test` image writes what it found before its banner, straight to the log UART: no time stamp.
NOTE_WORDS = re.compile(r"^boot: hand-over words (\d+|none)$", re.M)
# Every change of the note while an image runs: the control loop sets and clears, the network side only clears.
NOTE_CHANGE = re.compile(r"^\s*(\d+) INFO\s+\S+: (control|network): hand-over note (?:set \(entry (\d+)\)|clear)$", re.M)
HOLD_PROVEN = re.compile(r"^\s*(\d+) INFO\s+\S+: ota: upload (\d+): hold (proven, held|not proven, full) heap reserve", re.M)
SWITCHING = re.compile(r"^\s*(\d+) INFO\s+\S+: ota: upload (\d+): switching, otadata sequence (\d+)", re.M)
REFUSED_LINE = re.compile(r"^\s*(\d+) INFO\s+\S+: ota: upload refused \((\d+) (\w+)\)", re.M)
GATES_EVENT = re.compile(r"^\s*(\d+) INFO +\S+: charger: event \d+ Gates\(Gates \{ bits: (\d+) \}\)", re.M)
UPDATE_GATE_BIT = 1 << 6  # `Gate::FirmwareUpdate` in crates/evse-core/src/constraints.rs
STATUS_EVENT = re.compile(r"^\s*(\d+) INFO +\S+: charger: event \d+ Status\((.*)\)$", re.M)
LINK_UP = re.compile(r"^\s*(\d+) INFO +\S+: charger: event \d+ Link\(Up\)", re.M)
# The frames Nova may never send outside an installer tool (design I10; the rapi-protocol skill's "Forbidden in normal code
# paths"): a non-volatile current `$SC n M`, a safety check switched off (`$FF D|F|G|R|T|V|O|Z 0`), the PP cable cap or
# the boot lock removed (`$FF P 0`, `$FF L 0`), any `$FF E`, `$Z0`, a bare `$SK`, `$FC`, and the heartbeat acknowledgement
# `$SY 165` (it restores the EEPROM maximum current). `$FF B 0` is the button, which Nova owns. Checked by
# `python ota_chain.py` (self-test at the end of this file).
FORBIDDEN_FRAME = re.compile(r"^(?:SC \d+ M|FF [DFGRTVOZPL] 0|FF E(?: .*)?|Z0(?: .*)?|SK|FC(?: .*)?|SY 165(?: .*)?)$")
ALREADY_VALID = re.compile(r"image: otadata state Valid, nothing to mark")
CONTROL_FRAMES = ("FS", "FE", "SB")


STATION_HOST = STATION  # the `Host` the unit answers on the station network


def sim_state(emu: ChainEmu) -> int:
    """The simulated controller's own state: 1 A, 2 B, 3 C, 254 asleep."""
    return int(sim_status(emu)["state"])


def sim_post(emu: ChainEmu, path: str) -> None:
    _sim(emu.unit["sim_http"], "POST", path)


def last_note(console: str) -> str | None:
    """The note as the last change in `console` left it: the entry it names, `clear`, or None for no change at all."""
    changes = NOTE_CHANGE.findall(console)
    return (changes[-1][2] or "clear") if changes else None


def state_doc(emu: ChainEmu) -> dict:
    status, _, doc = http_request(emu.port, "GET", "/api/v1/state", timeout=10)
    assert status == 200, (status, doc)
    return doc


# `paused_by` of a pause that is Nova's own: a gate (its dwell included), the off time, or its `$FE` in flight.
NOVA_PAUSE = ("gate", "min_off_time", "resuming")


def is_nova_pause(status: dict) -> bool:
    """A sleep that Nova will end by itself. With every gate open and no vehicle it is a free charger, `disconnected`
    (change m5-plug-visible), and the simulator drops the vehicle flag asleep (A20), so here a plugged-in one is too.
    That a vehicle which is there stays `paused` is L1 (`scenario_vehicle_not_seen_under_the_boot_lock`, and the
    hand-over tests)."""
    return status["kind"] == "disconnected" or (status["kind"] == "paused" and status["paused_by"] in NOVA_PAUSE)


def nova_pause_until(emu: ChainEmu, done, what: str, timeout_s: float = 150) -> list[tuple[float, dict]]:
    """Every state read until `done()` is true: each shows a pause of Nova's, or `unknown` before a boot's first
    reading; never a user pause. Returns (host time asked, document) of each."""
    seen: list[tuple[float, dict]] = []

    def read() -> bool:
        at, doc = time.monotonic(), try_state(emu.unit)
        if done():  # after the read: what was read before the `$FE` is judged
            return True
        if doc:
            status = doc["status"]
            assert status["kind"] == "unknown" or is_nova_pause(status), status
            seen.append((at, doc))
        return False

    wait_until(read, timeout_s=timeout_s, what=what, step_s=0.3)
    assert any(is_nova_pause(d["status"]) for _, d in seen), "no paused state was read"
    return seen


def wait_lock_released(emu: ChainEmu, timeout_s: float = 60) -> None:
    """Nova has sent its `$SB` since the controller booted. Before it there is no hand-over note (design D2 rule 4)."""
    wait_until(lambda: relay_state(emu)["locked"] == "0", timeout_s=timeout_s, what="the boot lock released",
               step_s=0.5)


def wait_status(emu: ChainEmu, kinds: tuple[str, ...], what: str, timeout_s: float = 120) -> dict:
    return _wait_state(emu.unit, lambda s: s["status"]["kind"] in kinds and s["link"] == "up", what, timeout_s)


def park_vehicle(emu: ChainEmu, plugged: bool = True) -> dict:
    """The vehicle stops asking for charge (state B, or A with `plugged=False`) and Nova shows no charge: the state an
    upload is accepted in. A controller already asleep (paused) is left as it is."""
    if not plugged:
        sim_post(emu, "/api/ev/disconnect")
        return wait_status(emu, ("disconnected", "paused"), "no vehicle")
    sim_post(emu, "/api/ev/connect")
    sim_post(emu, "/api/ev/stop_charge")
    return wait_status(emu, ("connected", "paused"), "the vehicle connected, not charging")


def start_charge(emu: ChainEmu, timeout_s: float = 240) -> dict:
    sim_post(emu, "/api/ev/connect")
    sim_post(emu, "/api/ev/request_charge")
    return wait_charging(emu, timeout_s=timeout_s)


def control_frames(console: str) -> list[tuple[int, str]]:
    """(guest ms, `FS`/`FE`/`SB`) of the run-state frames Nova wrote, in order."""
    return [(ms, body) for ms, body in tx_stamps(console) if body in CONTROL_FRAMES]


def forbidden_frames(text: str) -> list[str]:
    """Every forbidden RAPI command in a Nova console or a relay log (the body of each `TX $...` / `ESP->EVSE $...`,
    including the frames the relay dropped during a cut)."""
    bodies = [b for _, b in tx_stamps(text)]
    bodies += [m.group(1) for m in re.finditer(r"ESP→EVSE (?:forwarded|answered|dropped) \$([^\\^]*?)(?: :[0-9A-F]{2})?\^", text)]
    return [b for b in bodies if FORBIDDEN_FRAME.match(b)]


def gate_open_after(console: str, since_ms: int) -> int | None:
    """Guest ms of the first `Gates` event that no longer lists `FirmwareUpdate`, after the first one (at or after
    `since_ms`) that lists it."""
    closed = False
    for m in GATES_EVENT.finditer(console):
        if int(m.group(1)) < since_ms:
            continue
        has = bool(int(m.group(2)) & UPDATE_GATE_BIT)
        if closed and not has:
            return int(m.group(1))
        closed = closed or has
    return None


def wait_log(emu: ChainEmu, pattern: re.Pattern, start: int = 0, timeout_s: float = 120, step_s: float = 0.2):
    return wait_until(lambda: pattern.search(_log(emu)[start:]), timeout_s=timeout_s, what=pattern.pattern[:60],
                      step_s=step_s)


def hold_in_state(emu: ChainEmu, timeout_s: float = 30) -> dict:
    """The state shows the gate `firmware_update` closed and the status paused by Nova's gate."""
    return _wait_state(emu.unit, lambda s: "firmware_update" in s["closed_gates"], "the gate firmware_update",
                       timeout_s, step_s=0.25)


def bad_sha_image(body: Path, workdir: Path, name: str = "bad-sha.bin") -> Path:
    """The image with its last byte flipped: every sector is erased, written and read back, then 422 `sha256`. Nothing
    switches and the unit does not restart (test_ota_timing.py `_off_run`)."""
    bad = bytearray(body.read_bytes())
    bad[-1] ^= 0xFF
    path = workdir / name
    path.write_bytes(bytes(bad))
    return path


def older_image() -> Path:
    """The downgrade image of test_ota_handover.py (design I13), suffix `m`: this tree's `test esp32s3` image built with
    `--features no-handover-note`, so it neither reads, clears nor writes the hand-over note, like an image from before
    this change. Built by `ci-run.sh nova build` with the other set-aside images (`./build.sh test esp32s3 --version-suffix
    m -- --features no-handover-note`); NOVA_L2_OLDER_APP overrides the path. An update uploads the app image. Missing
    is a setup error under NOVA_L2_STRICT (as for A and B), a skip otherwise; the esp32 `emu` run skips first, as in
    `ota_images`."""
    if os.environ.get("NOVA_L2_CHIP", "esp32s3") != "esp32s3":
        pytest.skip("esp32 emu image: esp-emu never returns from WifiController::new, no network task runs")
    return _image("NOVA_L2_OLDER_APP", "nova-test-esp32s3-m.bin")


def baseline_images() -> dict:
    """The R7 baseline, manual only (NOVA_L2_R7_MAIN=1, see test_stream_heap.py): the `test esp32s3` image of `main` at
    0b89ac66 (version suffix `base`), built in a scratch worktree by `ci-run.sh nova baseline` (never by `build`): merged
    (the unit boots it) and its app image (an update uploads it). Paths: NOVA_L2_BASE_MERGED, NOVA_L2_BASE_APP; defaults
    under `dist/`. The run asked for it, so a missing image fails."""
    found = {"base_merged": Path(os.environ.get("NOVA_L2_BASE_MERGED", DIST / "nova-test-esp32s3-base.merged.bin")),
             "base": Path(os.environ.get("NOVA_L2_BASE_APP", DIST / "nova-test-esp32s3-base.bin"))}
    missing = [str(path) for path in found.values() if not path.is_file()]
    if missing:
        pytest.fail(f"NOVA_L2_R7_MAIN=1 but the baseline image is not built ({', '.join(missing)}): run `tests/l2/ci-run.sh nova baseline`")
    return found


def wake_controller(emu: ChainEmu, timeout_s: float = 180) -> None:
    """The controller awake: a sleeping one (a user pause, the hand-over's wait) is resumed through the
    API as soon as Nova allows it, retried every 5 s."""
    def resumed() -> bool:
        if sim_state(emu) != 254:
            return True
        post_json(emu, "/api/v1/commands/resume", {})
        return sim_state(emu) != 254
    wait_until(resumed, timeout_s=timeout_s, what="the controller awake", step_s=5.0)


if __name__ == "__main__":
    # Self-test of the forbidden-frame oracle, no emulator: `tests/l2/.venv/bin/python tests/l2/ota_chain.py`.
    forbidden = ["SC 16 M", "SC 6 M", "FF E 0", "FF E 1", "FF E", "Z0", "Z0 1 2", "SK", "FC", "FC 1", "SY 165"]
    forbidden += [f"FF {letter} 0" for letter in "DFGRTVOZPL"]
    allowed = ["FS", "FE", "SB", "SC 16 V", "SC 16", "FF S 1", "FF B 0", "FF B 1", "FF D 1", "FF L 1", "SK 1",
               "SY 30 6", "GE", "GS", "SV 230000", "FR"]
    missed = [b for b in forbidden if not FORBIDDEN_FRAME.match(b)]
    wrong = [b for b in allowed if FORBIDDEN_FRAME.match(b)]
    assert not missed and not wrong, f"not matched: {missed}; matched: {wrong}"
    print(f"FORBIDDEN_FRAME: {len(forbidden)} forbidden matched, {len(allowed)} allowed not matched")
