"""One run of "an Off behind a collecting installer store during an update" (change m2-ota-not-while-charging, design
D7 and R7; tasks 6.7 and 6.8; the method of probe 0.2, `tests/l2/test_flash_churn.py` `test_off_behind_a_collecting_installer_store`).

A fresh chain unit whose map is aged (`nova-nvs --aged-for-installer-ma 20000`), the vehicle parked (state B, so a Nova
image's upload is admitted and held; `main` takes it too), optional event streams, an upload of the whole image with its
last SHA-256 byte flipped (every sector erased, written and read back, then 422 `sha256`, no switch), and, at a random
moment of its first 20 s, an installer PUT that starts a collecting store followed by an Off sent as soon as that store
begins. In the default (noisy) form four requests are sent during the store: the uptime read, the heap read, the Off
and the state read; `quiet` sends the Off alone.

Figures per run: the Off's stored latency from the store's start and from the guest uptime read before the Off (an upper
bound), the free heap and the low-water mark `min_free` (reset just before the upload), and the cache's own low-water
mark. L2 evidence only, guest times of esp-emu.
"""
import json
import random
import threading
import time
from pathlib import Path

from ota_chain import ChainEmu, login_token, park_vehicle, run_upload, stats, uptime_ms, wait_confirmed
from test_flash_churn import _call, _stats, stored_after, stores, USER_STORED
from test_http import STATION, http_request, wait_until
from test_reset import chain_unit
from test_stream_heap import _connect

AGED = ("--aged-for-installer-ma", "20000")
MIN_FREE_FLOOR = 32768  # `CACHE_HOT_RESERVE`, the HTTP floor of m1-web-ui D19


def one_run(merged: Path, app: Path, workdir: Path, rng: random.Random, *, run: int, lines: int | None,
            streams: int, quiet: bool = False) -> dict:
    """One fresh unit, one upload, one collecting store with an Off. `lines` is the read cache's hot-line cap through
    `/debug/cache-lines` (0 starves it), None leaves it natural. Returns the figures; `refused` rows are an upload that
    was not admitted (503 `busy`, ...)."""
    wd = workdir / f"run{run}"
    with chain_unit(merged, wd, emu_timeout="1800s", nvs_args=AGED) as unit:
        emu = ChainEmu(unit)
        port, log = unit["port"], unit["emu_log"]
        wait_confirmed(emu)
        park_vehicle(emu)
        if lines is not None:
            assert _call(port, "POST", "/debug/cache-lines", {"lines": lines})[0] == 200
        clients = []

        def drain(c) -> None:
            while True:
                try:
                    c.recv_json(timeout=60)
                except Exception:  # noqa: BLE001  (closed at the end of the run)
                    return

        for _ in range(streams):
            c = _connect(port, STATION)
            clients.append(c)
            threading.Thread(target=drain, args=(c,), daemon=True).start()
        time.sleep(6)
        assert _call(port, "POST", "/debug/stats-reset", {})[0] == 200
        bad = bytearray(app.read_bytes())
        bad[-1] ^= 0xFF
        body = wd / "bad.bin"
        body.write_bytes(bytes(bad))
        start = len(log.read_text(errors="replace"))
        result = run_upload(emu, body, login_token(emu))
        try:
            wait_until(lambda: (http_request(port, "GET", "/api/v1/state", timeout=10)[2] or {}).get("firmware_update")
                       or result.get("status"), timeout_s=90, what="the update running", step_s=0.2)
        except AssertionError:
            pass
        running = (http_request(port, "GET", "/api/v1/state", timeout=10)[2] or {}).get("firmware_update")
        if result.get("status") and result["status"] != 202 and not running:
            row = {"run": run, "streams": streams, "refused": [result.get("status"), result.get("code")],
                   "heap": stats(emu)["heap"]}
            for c in clients:
                c.close()
            return row
        delay = rng.uniform(1.0, 20.0)
        time.sleep(delay)
        put: list[int] = []
        t = threading.Thread(target=lambda: put.append(_call(
            port, "PUT", "/api/v1/installer/limits", {"max_current_ma": 20000, "phases": 1}, auth=unit["auth"])[0]))
        t.start()
        wait_until(lambda: "config: store Installer begins" in log.read_text(errors="replace")[start:],
                   timeout_s=60, what="the installer store", step_s=0.02)
        before = 0 if quiet else uptime_ms(emu)
        heap0 = {} if quiet else stats(emu)["heap"]
        off = _call(port, "POST", "/api/v1/commands/mode", {"mode": "off"})[0]
        progress = True if quiet else (http_request(port, "GET", "/api/v1/state", timeout=10)[2] or {}).get("firmware_update")
        t.join(timeout=120)
        wait_until(lambda: USER_STORED.search(log.read_text(errors="replace")[start:]), timeout_s=60,
                   what="the Off stored", step_s=0.2)
        text = log.read_text(errors="replace")[start:]
        st = _stats(port)
        flash, heap_after = st["flash"], st["heap"]
        _call(port, "POST", "/api/v1/commands/mode", {"mode": "normal"})
        result["_thread"].join(timeout=400)
        inst = [s for s in stores(text) if s["key"] == "Installer"]
        for c in clients:
            c.close()
        row = {"run": run, "streams": streams, "lines": lines, "delay_s": round(delay, 1), "put": put, "off": off,
               "upload": [result.get("status"), result.get("code")], "progress_at_off": bool(progress),
               "heap_at_store": heap0, "heap_after_store": heap_after,
               "cache_heap_free_worst": flash.get("cache_heap_free_worst"), "cache_lines_cap": flash.get("cache_lines_cap")}
        if inst:
            stored = stored_after(text, inst[0]["t0"])
            row["from_store_start_ms"] = stored - inst[0]["t0"] if stored else None
            stored2 = stored_after(text, before) if before else None
            row["from_uptime_read_ms"] = stored2 - before if stored2 else None
        return row


def summary(rows: list[dict]) -> dict:
    ok = [r for r in rows if r.get("from_store_start_ms") is not None]
    out = {"runs": len(rows), "admitted": len(ok), "refused": [r["refused"] for r in rows if "refused" in r]}
    if ok:
        a = sorted(r["from_store_start_ms"] for r in ok)
        b = sorted(r["from_uptime_read_ms"] for r in ok if r.get("from_uptime_read_ms") is not None)
        out["from_store_start_ms"] = {"worst": a[-1], "median": a[len(a) // 2]}
        out["from_uptime_read_ms"] = {"worst": b[-1], "median": b[len(b) // 2]} if b else None
        lows = [r["heap_after_store"]["min_free"] for r in ok]
        out["min_free_lowest"] = min(lows)
        out["runs_under_floor"] = sum(1 for v in lows if v < MIN_FREE_FLOOR)
        out["min_free_all"] = lows
    return out


def record(path: Path, rows: list[dict], label: str) -> dict:
    s = summary(rows)
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps({"label": label, "summary": s, "rows": rows}, indent=1))
    print(f"{label}: {json.dumps(s)}")
    return s
