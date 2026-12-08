import asyncio
import time

import pytest

from conftest import Rig, arun
from nova_rapi_relay import Relay, checksum, escape, with_checksum


# ---- helpers -----------------------------------------------------------
def test_checksum_is_xor_two_hex():
    assert with_checksum(b"$GV") == b"$GV^" + b"%02X" % (ord("$") ^ ord("G") ^ ord("V"))
    assert checksum(b"$GS :05") == 0x24 ^ 0x47 ^ 0x53 ^ 0x20 ^ 0x3A ^ 0x30 ^ 0x35


def test_escape_non_printables():
    assert escape(b"$A\r\n\x00\xff\\") == "$A\\r\\n\\x00\\xff\\\\"


def test_control_refuses_non_loopback_bind():
    with pytest.raises(ValueError):
        Relay(("127.0.0.1", 1), ("127.0.0.1", 2), ("0.0.0.0", 5558))


# ---- spec scenarios ----------------------------------------------------
@arun
async def test_normal_forwarding():
    async with Rig() as rig:
        cmd = b"$GV :01^XX\r"
        await rig.esp.send(cmd)
        assert await rig.evse.wait_rx(cmd)
        await rig.evse.send(b"$OK 8.2.0 3.1.0\r")
        assert await rig.esp.wait_rx(b"$OK 8.2.0 3.1.0\r")


@arun
async def test_simulator_restarts():
    async with Rig() as rig:
        port = rig.evse.port
        await rig.evse.disconnect()
        await asyncio.sleep(3)
        rig.evse = type(rig.evse)()
        await rig.evse.start(port)
        await asyncio.wait_for(rig.evse.connected.wait(), 3)
        cmd = b"$GS :02^XX\r"
        await rig.esp.send(cmd)
        assert await rig.evse.wait_rx(cmd)
        log = "\n".join(rig.relay.log_lines)
        assert "EVENT evse disconnected" in log and "EVENT evse reconnected" in log


@arun
async def test_log_a_round_trip(tmp_path):
    path = tmp_path / "frames.log"
    async with Rig(log_path=str(path)) as rig:
        await rig.esp.send(b"$GV :01^XX\r")
        await rig.evse.wait_rx(b"$GV")
        await rig.evse.send(b"$OK 1\r")
        await rig.esp.wait_rx(b"$OK 1\r")
    frames = [ln for ln in path.read_text(encoding="utf-8").splitlines() if "EVENT" not in ln]
    assert len(frames) == 2
    assert "ESP→EVSE forwarded $GV :01^XX\\r" in frames[0]
    assert "EVSE→ESP forwarded $OK 1\\r" in frames[1]
    t0, t1 = (int(f.split()[0]) for f in frames)
    assert 0 <= t0 <= t1


@arun
async def test_response_timeout():
    async with Rig() as rig:
        assert await rig.ctl("drop 1") == "ok"
        await rig.esp.send(b"$GS :05^XX\r")
        await rig.evse.wait_rx(b"$GS")
        await rig.evse.send(b"$OK 1 0\r")
        await asyncio.sleep(0.3)
        assert b"$OK" not in rig.esp.rx
        assert any("EVSE→ESP dropped $OK 1 0\\r" in ln for ln in rig.relay.log_lines)
        await rig.evse.send(b"$OK 2 0\r")  # only one response was to be dropped
        assert await rig.esp.wait_rx(b"$OK 2 0\r")


@arun
async def test_link_cut():
    async with Rig() as rig:
        t0 = time.monotonic()
        assert await rig.ctl("cut 2") == "ok"
        await rig.esp.send(b"$GV :01^XX\r")
        await rig.evse.send(b"$AT 1 0 0 0\r")
        await asyncio.sleep(1.0)
        assert not rig.evse.rx and not rig.esp.rx
        await asyncio.sleep(max(0, 2.1 - (time.monotonic() - t0)))
        await rig.esp.send(b"$GV :02^XX\r")
        assert await rig.evse.wait_rx(b"$GV :02^XX\r")
        assert b"$GV :01" not in rig.evse.rx  # bytes sent during the cut are lost, not queued
        status = await rig.ctl("status")
        assert "cut=0.0" in status


@arun
async def test_response_lost_in_a_cut_consumes_its_sequence_id():
    """Regression: without --augment a response dropped by a cut left its seq id queued,
    so every later response carried the previous request's id (charger_host.sh, L2)."""
    async with Rig(strict=True) as rig:
        await rig.esp.send(Rig.frame("$GS :07"))
        assert await rig.evse.wait_rx(Rig.frame("$GS"))
        assert await rig.ctl("cut 1") == "ok"
        await rig.evse.send(b"$OK FE 1 02 0140\r\n")  # answered during the cut: lost
        await asyncio.sleep(1.1)
        await rig.esp.send(Rig.frame("$GV :08"))
        assert await rig.evse.wait_rx(Rig.frame("$GV"))
        await rig.evse.send(b"$OK 8.2.3 5.0.1\r\n")
        assert await rig.esp.wait_rx(Rig.frame("$OK 8.2.3 5.0.1 :08"))
        assert b":07" not in rig.esp.rx


@arun
async def test_injected_controller_reboot():
    async with Rig() as rig:
        assert await rig.ctl("inject esp $AB 00 9.0.0.core") == "ok"
        body = b"$AB 00 9.0.0.core"
        assert await rig.esp.wait_rx(with_checksum(body) + b"\r")
        assert rig.esp.rx == with_checksum(body) + b"\r"
        assert any("EVSE→ESP injected" in ln for ln in rig.relay.log_lines)


@arun
async def test_sequence_id_echoed():
    async with Rig(strict=True) as rig:
        await rig.esp.send(Rig.frame("$GS :07"))
        assert await rig.evse.wait_rx(Rig.frame("$GS"))
        assert b":07" not in rig.evse.rx
        await rig.evse.send(b"$OK 1 0\r\n")  # simulator style: bad/absent checksum, CRLF
        expected = Rig.frame("$OK 1 0 :07")
        assert await rig.esp.wait_rx(expected)
        assert rig.esp.rx == expected  # CR only, no LF


@arun
async def test_strict_bad_checksum_gets_nk_without_seq():
    async with Rig(strict=True) as rig:
        await rig.esp.send(b"$GS :07^00\r")  # wrong checksum
        assert await rig.esp.wait_rx(b"$NK^21\r")
        assert b":07" not in rig.esp.rx
        await asyncio.sleep(0.2)
        assert not rig.evse.rx  # never reaches the simulator


@arun
async def test_over_long_command_silently_dropped():
    async with Rig(strict=True) as rig:
        long_cmd = Rig.frame("$SL " + "A" * 25 + " :03")  # 35+ bytes
        assert len(long_cmd) - 1 > 31
        await rig.esp.send(long_cmd)
        await asyncio.sleep(0.3)
        assert not rig.evse.rx and not rig.esp.rx
        assert any("ESP→EVSE dropped" in ln for ln in rig.relay.log_lines)
        # a 31-byte line still passes
        ok_cmd = Rig.frame("$GS :09")
        await rig.esp.send(ok_cmd)
        assert await rig.evse.wait_rx(Rig.frame("$GS"))


# ---- extra fault tests -------------------------------------------------
@arun
async def test_corrupt_next_response_checksum():
    async with Rig() as rig:
        await rig.ctl("corrupt-next")
        good = Rig.frame("$OK 1")
        await rig.evse.send(good)
        await asyncio.sleep(0.3)
        got = bytes(rig.esp.rx)
        assert got.startswith(b"$OK 1^") and got != good and got.endswith(b"\r")
        await rig.evse.send(good)  # only the next one
        assert await rig.esp.wait_rx(good)


@arun
async def test_delay_responses():
    async with Rig() as rig:
        await rig.ctl("delay 400")
        t0 = time.monotonic()
        await rig.evse.send(b"$OK\r")
        assert await rig.esp.wait_rx(b"$OK\r")
        assert time.monotonic() - t0 >= 0.38


@arun
async def test_garbage_and_inject_toward_evse():
    async with Rig() as rig:
        assert await rig.ctl("garbage evse 00ff0d") == "ok"
        assert await rig.evse.wait_rx(b"\x00\xff\r")
        assert await rig.ctl("inject evse $GV") == "ok"
        assert await rig.evse.wait_rx(Rig.frame("$GV"))
        assert (await rig.ctl("bogus")).startswith("err")
        assert (await rig.ctl("inject nowhere $GV")).startswith("err")


@arun
async def test_strict_async_passthrough_and_toggle():
    async with Rig() as rig:
        assert await rig.ctl("strict on") == "ok"
        await rig.evse.send(b"$AT 1 0 0 0^00\r\n")  # wrong checksum is recomputed
        expected = Rig.frame("$AT 1 0 0 0")
        assert await rig.esp.wait_rx(expected)
        assert "strict=on" in await rig.ctl("status")
        assert await rig.ctl("strict off") == "ok"
        assert "strict=off" in await rig.ctl("status")
