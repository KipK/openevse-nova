import asyncio
import json

import pytest

from conftest import Rig, arun
from nova_rapi_relay import Relay
from nova_rapi_relay.augment import ControllerState


class FakeClock:
    def __init__(self) -> None:
        self.t = 100.0

    def __call__(self) -> float:
        return self.t


def reply_lines(rx: bytearray) -> list[bytes]:
    return [x for x in bytes(rx).split(b"\r") if x]


async def ask(rig: Rig, body: str, seq: str = "01") -> bytes:
    """Send a strict command with seq id; return the (single) new reply line from the ESP side."""
    n = len(reply_lines(rig.esp.rx))
    await rig.esp.send(Rig.frame(f"{body} :{seq}"))
    for _ in range(300):
        if len(reply_lines(rig.esp.rx)) > n:
            break
        await asyncio.sleep(0.01)
    return reply_lines(rig.esp.rx)[n]


def body_of(line: bytes) -> str:
    return line.rsplit(b"^", 1)[0].decode()


# ---- state machine -----------------------------------------------------
def test_sy_set_get_pulse_formats():
    clk = FakeClock()
    c = ControllerState(clk)
    assert c.handle(b"$GY") == (b"$OK 0 0 0", None)
    assert c.handle(b"$SY 15 6") == (b"$OK 15 6 0", None)
    assert c.handle(b"$SY") == (b"$OK 15 6 0", None)
    assert c.handle(b"$GY") == (b"$OK 15 6 0", None)
    assert c.handle(b"$SY 1 2 3")[0].startswith(b"$NK")


def test_expiry_missed_pulse_and_ack():
    clk = FakeClock()
    c = ControllerState(clk, max_amps=32)
    c.handle(b"$SY 15 6")
    c.note_sc(16)
    clk.t += 15
    assert c.tick() == (False, None)  # not strictly past the interval
    clk.t += 0.1
    assert c.tick() == (True, 6)
    assert c.expired and c.hb_trigger == 2
    assert c.handle(b"$GY")[0] == b"$OK 15 6 2"
    assert c.handle(b"$SY")[0] == b"$NK 15 6 2"  # pulse reports the miss, still resets the timer
    clk.t += 14
    assert c.tick() == (False, None)
    # wrong cookie
    assert c.handle(b"$SY 7")[0].startswith(b"$NK")
    # ack: restores EEPROM max, leaves the semi-permanent record 1
    assert c.handle(b"$SY 165") == (b"$OK 15 6 1", 32)
    assert not c.expired
    assert c.handle(b"$SY")[0] == b"$OK 15 6 1"


def test_expiry_does_not_raise_current():
    clk = FakeClock()
    c = ControllerState(clk)
    c.handle(b"$SY 10 6")
    c.note_sc(6)
    clk.t += 11
    assert c.tick() == (True, None)
    assert c.hb_trigger == 2


def test_sy_reconfig_clears_trigger_and_zero_restores():
    clk = FakeClock()
    c = ControllerState(clk)
    c.handle(b"$SY 5 6")
    clk.t += 6
    c.tick()
    assert c.handle(b"$SY 5 6") == (b"$OK 5 6 0", None)  # re-arming clears the flag
    clk.t += 6
    c.tick()
    assert c.handle(b"$SY 0 0") == (b"$OK 0 0 0", 32)  # disabling restores ampacity after a miss
    clk.t += 1000
    assert c.tick() == (False, None)


def test_sb_boot_lock_and_reboot():
    c = ControllerState(FakeClock())
    assert c.locked
    assert c.handle(b"$SB") == (b"$OK 0", None)
    assert not c.locked
    c.handle(b"$SY 15 6")
    c.handle(b"$SV 230000")
    c.reboot()
    assert c.locked and c.voltage_mv is None
    assert c.handle(b"$GY")[0] == b"$OK 15 6 0"  # EEPROM-persisted
    c.reboot(volatile_hb=True)
    assert c.handle(b"$GY")[0] == b"$OK 0 0 0"
    c.reboot(lock=False)
    assert not c.locked and c.flags & 0x2000
    c.reboot(lock=True)
    assert c.locked


def test_reboot_keeps_heartbeat_restarts_timer_clears_trigger():
    clk = FakeClock()
    c = ControllerState(clk)
    c.handle(b"$SY 10 6")
    clk.t += 11
    c.tick()
    assert c.hb_trigger == 2
    clk.t += 5
    c.reboot()
    assert c.handle(b"$GY")[0] == b"$OK 10 6 0"
    clk.t += 9
    assert c.tick() == (False, None)
    clk.t += 2
    assert c.tick()[0]  # supervised from boot, no pulse


def test_sb_refused_in_fault_state():
    c = ControllerState(FakeClock())
    c.rewrite_gs(b"$OK 04 0 01 0000")
    assert c.handle(b"$SB") == (b"$OK 1", None) and c.locked
    c.rewrite_at(b"$AT 03 01 16 0000")
    assert c.handle(b"$SB") == (b"$OK 0", None) and not c.locked
    for st, fault in ((b"01", 0), (b"11", 1), (b"12", 0), (b"fe", 0)):
        c.rewrite_at(b"$AT " + st + b" 01 16 0000")
        assert c.in_fault == bool(fault)


def test_vflags_boot_lock():
    c = ControllerState(FakeClock())
    assert c.rewrite_gs(b"$OK 01 0 01 0000") == b"$OK 01 0 01 4000"
    assert c.rewrite_at(b"$AT 01 01 16 0010") == b"$AT 01 01 16 4010"
    c.handle(b"$SB")
    assert c.rewrite_gs(b"$OK 01 0 01 0000") == b"$OK 01 0 01 0000"
    assert c.rewrite_at(b"$AT 01 01 16 4010") == b"$AT 01 01 16 4010"


def test_sv():
    c = ControllerState(FakeClock())
    assert c.handle(b"$SV 230000") == (b"$OK", None)
    assert c.voltage_mv == 230000
    assert c.handle(b"$SV")[0] == b"$NK"
    assert c.handle(b"$SV abc")[0] == b"$NK"
    assert c.rewrite_gg(b"$OK 0 240000 1 0") == b"$OK 0 230000 1 0"


def test_gu_simulator_order_is_swapped_to_the_controllers():
    c = ControllerState(FakeClock())
    assert c.rewrite_gu(b"$OK 19 68400") == b"$OK 68400 19"  # simulator: Wh then Ws
    assert c.rewrite_gu(b"$OK 0 0") == b"$OK 0 0"
    assert c.rewrite_gu(b"$OK 68400 5000") == b"$OK 68400 5000"  # a controller's own order is left alone
    assert c.rewrite_gu(b"$NK") == b"$NK"


def test_gc_reports_the_configured_maximum_not_the_last_sc():
    c = ControllerState(FakeClock())
    assert c.rewrite_gc(b"$OK 6 80 32 10") == b"$OK 6 80 32 32"
    assert c.rewrite_gc(b"$NK") == b"$NK"


def test_ff_flags_and_ge():
    c = ControllerState(FakeClock(), flags=0x0001)
    assert c.handle(b"$FF D 0") == (b"$OK", None)
    assert c.flags == 0x0003
    c.handle(b"$FF D 1")
    assert c.flags == 0x0001
    c.handle(b"$FF L 0")
    assert c.flags & 0x2000 and not c.boot_lock_enabled
    c.handle(b"$FF P 1")
    assert c.flags & 0x0040
    c.handle(b"$FF P 0")
    assert not c.flags & 0x0040
    assert c.handle(b"$FF E 0")[0] == b"$OK" and c.flags == 0x2001
    for bad in (b"$FF", b"$FF D", b"$FF D 2", b"$FF Q 0", b"$FF DD 0"):
        assert c.handle(bad)[0] == b"$NK"
    assert c.rewrite_ge(b"$OK 32 0") == b"$OK 32 2001"


# ---- relay with a fake simulator ---------------------------------------
@arun
async def test_augmented_commands_answered_with_framing():
    async with Rig(strict=True, augment=True) as rig:
        r = await ask(rig, "$SY 15 6", "0A")
        assert r.endswith(b"\r") is False  # split removed the CR
        assert body_of(r) == "$OK 15 6 0 :0A"
        assert Rig.frame("$OK 15 6 0 :0A")[:-1] == r
        assert body_of(await ask(rig, "$GY", "0B")) == "$OK 15 6 0 :0B"
        assert body_of(await ask(rig, "$SV 230000", "0C")) == "$OK :0C"
        assert body_of(await ask(rig, "$SB", "0D")) == "$OK 0 :0D"
        assert body_of(await ask(rig, "$FF D 0", "0E")) == "$OK :0E"
        assert rig.evse.rx == b""  # nothing forwarded to the simulator


@arun
async def test_no_button_refuses_only_the_button_letter():
    """A controller without a front button: `$NK` with the sequence id, no flag moved, whichever way it is asked."""
    async with Rig(strict=True, augment=True, button=False) as rig:
        assert await ask(rig, "$FF B 0", "0A") == Rig.frame("$NK :0A")[:-1]
        assert await ask(rig, "$FF B 1", "0B") == Rig.frame("$NK :0B")[:-1]
        assert "flags=0001" in await rig.ctl("state")
        assert body_of(await ask(rig, "$FF D 0", "0C")) == "$OK :0C"


@arun
async def test_augmented_command_logged_before_its_answer():
    async with Rig(strict=True, augment=True) as rig:
        await ask(rig, "$SB", "0D")
        lines = rig.relay.log_lines
        cmd = next(i for i, ln in enumerate(lines) if "ESP→EVSE answered $SB :0D^" in ln)
        reply = next(i for i, ln in enumerate(lines) if "EVSE→ESP injected $OK 0 :0D^" in ln)
        assert cmd < reply


@arun
async def test_bad_checksum_still_nk_and_forwarding_unchanged():
    async with Rig(strict=True, augment=True) as rig:
        await rig.esp.send(b"$SY 15 6 :01^00\r")
        for _ in range(100):
            if rig.esp.rx:
                break
            await asyncio.sleep(0.01)
        assert bytes(rig.esp.rx) == b"$NK^21\r"
        assert rig.evse.rx == b""
        await rig.esp.send(Rig.frame("$GV :02"))
        assert await rig.evse.wait_rx(Rig.frame("$GV"))
        await rig.evse.send(b"$OK 8.2.3 5.0.1\r")
        assert await rig.esp.wait_rx(Rig.frame("$OK 8.2.3 5.0.1 :02"))
        assert (await rig.ctl("state")).startswith("ok hb_interval=0")


@arun
async def test_gg_and_ge_rewritten():
    async with Rig(strict=True, augment=True) as rig:
        await ask(rig, "$SV 230000", "01")
        await ask(rig, "$FF B 0", "02")
        await rig.esp.send(Rig.frame("$GG :03"))
        assert await rig.evse.wait_rx(Rig.frame("$GG"))
        await rig.evse.send(b"$OK 0 240000 1 0\r")
        assert await rig.esp.wait_rx(Rig.frame("$OK 0 230000 1 0 :03"))
        await rig.esp.send(Rig.frame("$GE :04"))
        assert await rig.evse.wait_rx(Rig.frame("$GE"))
        await rig.evse.send(b"$OK 32 0\r")
        assert await rig.esp.wait_rx(Rig.frame("$OK 32 8001 :04"))


@arun
async def test_expiry_forwards_sc_and_swallows_reply():
    clk = FakeClock()
    async with Rig(strict=True, augment=True, clock=clk) as rig:
        await rig.esp.send(Rig.frame("$SC 16 V :01"))
        assert await rig.evse.wait_rx(Rig.frame("$SC 16 V"))
        await rig.evse.send(b"$OK 16\r")
        assert await rig.esp.wait_rx(Rig.frame("$OK 16 :01"))
        await ask(rig, "$SY 15 6", "02")
        clk.t += 16
        await rig.relay.tick()
        assert await rig.evse.wait_rx(with_chk(b"$SC 6 V") + b"\r")
        before = bytes(rig.esp.rx)
        await rig.evse.send(b"$OK 6\r")  # reply to our own command
        await asyncio.sleep(0.2)
        assert bytes(rig.esp.rx) == before  # swallowed
        st = await rig.ctl("state")
        assert "hb_trigger=2" in st and "hb_expired=1" in st
        assert body_of(await ask(rig, "$SY", "03")) == "$NK 15 6 2 :03"
        # a forwarded command's reply is still matched to its seq id afterwards
        await rig.esp.send(Rig.frame("$GS :04"))
        assert await rig.evse.wait_rx(Rig.frame("$GS"))
        await rig.evse.send(b"$OK 1 0\r")
        assert await rig.esp.wait_rx(Rig.frame("$OK 1 0 :04"))
        # ack
        assert body_of(await ask(rig, "$SY 165", "05")) == "$OK 15 6 1 :05"
        assert await rig.evse.wait_rx(with_chk(b"$SC 32 V") + b"\r")
        assert any("$SY 165" in ln for ln in rig.relay.log_lines)  # logged loudly


def with_chk(b: bytes) -> bytes:
    from nova_rapi_relay import with_checksum
    return with_checksum(b)


@arun
async def test_expiry_during_cut_still_reaches_simulator_and_real_timer_runs():
    async with Rig(strict=True, augment=True) as rig:
        await ask(rig, "$SY 1 6", "01")
        assert await rig.ctl("cut 3") == "ok"
        await rig.esp.send(Rig.frame("$SY :02"))  # dropped by the cut
        assert await rig.evse.wait_rx(with_chk(b"$SC 6 V") + b"\r", timeout=3)
        assert "hb_trigger=2" in await rig.ctl("state")


@arun
async def test_reboot_control_command():
    async with Rig(strict=True, augment=True) as rig:
        await ask(rig, "$SY 15 6", "01")
        await ask(rig, "$SB", "02")
        await ask(rig, "$SV 230000", "03")
        assert "locked=0" in await rig.ctl("state")
        assert await rig.ctl("reboot") == "ok"
        assert await rig.esp.wait_rx(Rig.frame("$AB 00 8.2.3")[:-1])
        st = await rig.ctl("state")
        assert "hb_interval=15 hb_current=6 hb_trigger=0" in st
        assert "locked=1" in st and "voltage_mv=-" in st
        assert await rig.ctl("reboot nolock") == "ok"
        st = await rig.ctl("state")
        assert "locked=0" in st and "boot_lock=0" in st and "flags=2001" in st
        assert (await rig.ctl("reboot bogus")).startswith("err")


@arun
async def test_reboot_no_ab_forgets_voltage_applies_lock_and_sends_no_ab():
    """`reboot ... no-ab` is a lost reboot notice: the volatile state goes as for `reboot`, no `$AB` is emitted."""
    async with Rig(strict=True, augment=True) as rig:
        await ask(rig, "$SY 15 6", "01")
        await ask(rig, "$SB", "02")
        await ask(rig, "$SV 236400", "03")
        st = await rig.ctl("state")
        assert "voltage_mv=236400" in st and "locked=0" in st

        assert await rig.ctl("reboot nolock no-ab") == "ok"
        st = await rig.ctl("state")
        assert "voltage_mv=-" in st  # the $SV voltage is forgotten: the simulator's own value shows again
        assert "boot_lock=0" in st and "locked=0" in st and "flags=2001" in st  # lock flag as asked
        assert "hb_interval=15 hb_current=6 hb_trigger=0" in st  # EEPROM heartbeat kept, as for `reboot`

        assert await rig.ctl("reboot lock no-ab") == "ok"
        st = await rig.ctl("state")
        assert "boot_lock=1" in st and "locked=1" in st and "flags=0001" in st
        await asyncio.sleep(0.2)
        assert b"$AB" not in bytes(rig.esp.rx)  # no `$AB` for either reboot

        assert await rig.ctl("reboot") == "ok"  # control: without the option the `$AB` is sent
        assert await rig.esp.wait_rx(Rig.frame("$AB 00 8.2.3")[:-1])
        assert (await rig.ctl("reboot bogus no-ab")).startswith("err")


@arun
async def test_fr_reboots_the_controller_after_the_delay():
    """The simulator answers `$FR` with `$OK` and never boots; with `--augment` the relay sends the `$AB` that the real
    controller's reboot produces, and re-locks (the boot lock is back until `$SB`)."""
    async with Rig(strict=True, augment=True, fr_boot_delay_s=0.3) as rig:
        await ask(rig, "$SB", "01")
        assert "locked=0" in await rig.ctl("state")
        await rig.esp.send(Rig.frame("$FR :02"))
        assert await rig.evse.wait_rx(Rig.frame("$FR"))  # still forwarded
        await rig.evse.send(b"$OK\r")
        assert await rig.esp.wait_rx(Rig.frame("$OK :02"))
        assert b"$AB" not in bytes(rig.esp.rx)  # not before the delay
        assert await rig.esp.wait_rx(Rig.frame("$AB 00 8.2.3")[:-1])
        assert bytes(rig.esp.rx).index(b"$AT 00 00 16 4000") < bytes(rig.esp.rx).index(b"$AB")  # Init() order
        assert "locked=1" in await rig.ctl("state")
        assert any("reboot after $FR" in ln for ln in rig.relay.log_lines)


@arun
async def test_fr_boot_can_be_turned_off():
    async with Rig(strict=True, augment=True, fr_boot_delay_s=None) as rig:
        await rig.esp.send(Rig.frame("$FR :01"))
        assert await rig.evse.wait_rx(Rig.frame("$FR"))
        await asyncio.sleep(0.5)
        assert b"$AB" not in bytes(rig.esp.rx)


@arun
async def test_augment_off_by_default_and_requires_strict():
    async with Rig(strict=True) as rig:
        assert (await rig.ctl("state")).startswith("err")
        await rig.esp.send(Rig.frame("$GY :01"))
        assert await rig.evse.wait_rx(Rig.frame("$GY"))  # forwarded as before
    with pytest.raises(ValueError):
        Relay(("127.0.0.1", 1), ("127.0.0.1", 2), augment=True)
    with pytest.raises(ValueError):
        Relay(("127.0.0.1", 1), ("127.0.0.1", 2), strict=True, button=False)


@arun
async def test_integration_fake_simulator_session():
    """Resync-like session: SY, SV, SC forwarded, GG/GE merged, SB last, then a link cut trips the heartbeat."""
    async with Rig(strict=True, augment=True) as rig:
        for i, body in enumerate(["$GY", "$SY 3 6", "$SV 230000", "$FF L 1"], 1):
            assert body_of(await ask(rig, body, f"{i:02X}")).startswith("$OK")
        await rig.esp.send(Rig.frame("$SC 10 V :10"))
        assert await rig.evse.wait_rx(Rig.frame("$SC 10 V"))
        await rig.evse.send(b"$OK 10\r")
        assert await rig.esp.wait_rx(Rig.frame("$OK 10 :10"))
        assert body_of(await ask(rig, "$SB", "11")) == "$OK 0 :11"
        st = await rig.ctl("state")
        assert "locked=0" in st and "voltage_mv=230000" in st and "commanded=10" in st
        await asyncio.sleep(3.5)  # no pulse
        st = await rig.ctl("state")
        assert "hb_expired=1" in st and "commanded=6" in st
        assert await rig.evse.wait_rx(with_chk(b"$SC 6 V") + b"\r")


# ---- m3-controller-health: `$GF` in hexadecimal and the "hot" controller ----------------------------------------
def test_gf_counts_in_hexadecimal():
    c = ControllerState(FakeClock())
    assert c.rewrite_gf(b"$OK 0 14 0") == b"$OK 0 e 0"
    assert c.rewrite_gf(b"$OK 254 255 16") == b"$OK fe ff 10"
    assert c.rewrite_gf(b"$NK") == b"$NK"


@pytest.mark.parametrize("max_amps,level,applied", [(32, "half", 16), (32, "quarter", 8), (24, "half", 12),
                                                   (24, "quarter", 6), (16, "quarter", 6)])
def test_hot_lowers_to_a_part_of_the_maximum(max_amps, level, applied):
    c = ControllerState(FakeClock(), max_amps=max_amps)
    assert c.set_hot(level) == applied and c.applied == applied
    assert c.set_hot(level) is None  # no change of current
    assert c.set_hot("off") == max_amps and c.applied == max_amps


def test_hot_raises_a_low_current_and_cooling_restores_the_maximum():
    c = ControllerState(FakeClock(), max_amps=24)
    assert c.sc(6) is None
    assert c.set_hot("half") == 12
    assert c.sc(8) is None and c.set_hot("off") == 24


def test_hot_refuses_a_raise_and_accepts_a_decrease():
    c = ControllerState(FakeClock())
    c.set_hot("half")
    assert c.sc(20) == b"$NK 16" and c.applied == 16
    assert c.sc(16) is None
    assert c.sc(10) is None and c.applied == 10
    assert c.sc(12) == b"$NK 10"
    c.set_hot("off")
    assert c.sc(20) is None and c.applied == 20


def test_hot_rewrites_gp_gc_ge_and_at():
    c = ControllerState(FakeClock())
    assert c.rewrite_gp(b"$OK 250 251 0 0") == b"$OK 250 251 0 0"  # cold: the simulator's
    c.set_hot("quarter")
    assert c.rewrite_gp(b"$OK 250 251 0 0") == b"$OK 690 690 0 0"
    assert c.rewrite_gc(b"$OK 6 80 32 32") == b"$OK 6 80 8 32"
    assert c.rewrite_ge(b"$OK 32 0") == b"$OK 8 0001"
    assert c.rewrite_at(b"$AT 03 03 32 0000").split()[3] == b"8"
    c.set_hot("half")
    assert c.rewrite_gp(b"$OK 250 251 0 0") == b"$OK 660 660 0 0"
    c.reboot()
    assert c.hot is None and c.rewrite_gp(b"$OK 250 251 0 0") == b"$OK 250 251 0 0"


@arun
async def test_hot_on_the_wire():
    """`hot` sends the simulator its current and the ESP an `$AT`; a raise is `$NK <applied>` with the sequence id and
    stays off the simulator; an accepted decrease is followed by an `$AT`; `hot off` restores the maximum."""
    async with Rig(strict=True, augment=True, clock=FakeClock()) as rig:
        await rig.esp.send(Rig.frame("$GS :01"))
        assert await rig.evse.wait_rx(b"$GS^")
        await rig.evse.send(b"$OK 03 10 03 0140\r")
        assert await rig.esp.wait_rx(b"$OK 03 10 03 4140 :01^")

        assert await rig.ctl("hot quarter") == "ok"
        assert await rig.evse.wait_rx(Rig.frame("$SC 8 V"))
        assert await rig.esp.wait_rx(Rig.frame("$AT 03 03 8 4140"))
        await rig.evse.send(b"$OK 8\r")  # the reply to the relay's own `$SC`

        assert body_of(await ask(rig, "$SC 16 V", "02")) == "$NK 8 :02"
        assert b"$SC 16" not in rig.evse.rx

        await rig.esp.send(Rig.frame("$SC 6 V :03"))
        assert await rig.evse.wait_rx(Rig.frame("$SC 6 V"))
        await rig.evse.send(b"$OK 6\r")
        assert await rig.esp.wait_rx(Rig.frame("$OK 6 :03") + Rig.frame("$AT 03 03 6 4140"))
        assert " hot=quarter " in await rig.ctl("state")

        assert await rig.ctl("hot off") == "ok"
        assert await rig.evse.wait_rx(Rig.frame("$SC 32 V"))
        assert await rig.esp.wait_rx(Rig.frame("$AT 03 03 32 4140"))


@arun
async def test_hot_needs_augment_and_a_known_level():
    async with Rig(strict=True, augment=True, clock=FakeClock()) as rig:
        assert (await rig.ctl("hot")).startswith("err usage")
        assert (await rig.ctl("hot very")).startswith("err usage")
    async with Rig(strict=True) as rig:
        assert await rig.ctl("hot half") == "err augment off"


# ---- m3-controller-installer-tools 1.1: the boot lock is set at a controller start -------------------------------
def test_enabling_the_boot_lock_locks_only_at_the_next_start():
    c = ControllerState(FakeClock(), flags=0x2001)
    assert not c.locked
    assert c.handle(b"$FF L 1") == (b"$OK", None) and c.boot_lock_enabled
    assert not c.locked and c.rewrite_gs(b"$OK 01 0 01 0000") == b"$OK 01 0 01 0000"
    c.reboot(lock=None)
    assert c.locked and c.rewrite_gs(b"$OK 01 0 01 0000") == b"$OK 01 0 01 4000"
    # The setting off ends the wait at once (`IsBootLocked`); only the flag stays, until `$SB` or a restart.
    assert c.handle(b"$FF L 0") == (b"$OK", None) and not c.locked and c.lock_flag
    assert " locked=0 lock_flag=1 " in c.state_text()
    assert c.rewrite_gs(b"$OK 01 0 01 0000") == b"$OK 01 0 01 4000"
    assert c.handle(b"$FF L 1") == (b"$OK", None) and not c.locked and c.lock_flag  # the wait is over
    assert c.handle(b"$SB") == (b"$OK 0", None) and not c.locked and not c.lock_flag
    c.handle(b"$FF L 0")
    c.reboot(lock=None)
    assert not c.locked and not c.lock_flag and c.rewrite_at(b"$AT 01 01 16 0000") == b"$AT 01 01 16 0000"


def test_turning_the_boot_lock_off_lets_the_controller_look_at_the_temperature():
    c = ControllerState(FakeClock())
    c.overheat = True
    assert c.locked and c.state is None
    c.handle(b"$FF L 0")
    assert c.state == 0x0A and c.lock_flag


@arun
async def test_fr_boot_with_the_lock_off_shows_no_lock():
    async with Rig(strict=True, augment=True, fr_boot_delay_s=0.1) as rig:
        await ask(rig, "$FF L 0", "01")
        await rig.esp.send(Rig.frame("$FR :02"))
        assert await rig.esp.wait_rx(Rig.frame("$AB 00 8.2.3")[:-1])
        assert Rig.frame("$AT 00 00 16 0000") in bytes(rig.esp.rx)


# ---- m3-controller-installer-tools 1.2: maximums, service level, GFCI self-test ----------------------------------
def gc(c: ControllerState) -> bytes:
    return c.rewrite_gc(b"$OK 6 80 32 32")


def test_sc_keeps_a_maximum_per_service_level_and_sl_applies_it():
    c = ControllerState(FakeClock(), max_amps=24)
    assert gc(c) == b"$OK 6 80 32 24"
    assert c.sc(32, None) == b"$OK 32"
    assert c.kept == {1: 12, 2: 32} and gc(c) == b"$OK 6 80 32 32"
    assert c.sc(16, b"V") is None and c.kept[2] == 32  # volatile: not kept
    assert c.handle(b"$SL 1") == (b"$OK", 12)
    assert c.flags & 0x0021 == 0x0020 and c.voltage_mv == 120000
    assert gc(c) == b"$OK 6 24 12 12"  # level 1: 24 A in place of the hardware maximum
    assert c.sc(30, None) == b"$NK 24" and c.kept == {1: 24, 2: 32}
    assert c.sc(5, None) == b"$NK 6" and c.kept[1] == 6
    assert c.handle(b"$SL 2") == (b"$OK", 32)
    assert c.voltage_mv == 240000 and c.applied == 32 and gc(c) == b"$OK 6 80 32 32"
    assert c.handle(b"$SL A") == (b"$OK", None) and not c.flags & 0x0020
    assert c.handle(b"$SL 3")[0] == b"$NK" and c.handle(b"$SL")[0] == b"$NK"


def test_volatile_sc_above_the_kept_maximum_is_clamped():
    c = ControllerState(FakeClock(), max_amps=24)
    assert c.sc(32) == b"$NK 24" and c.applied == 24
    c.sc(40, None)
    assert c.sc(40) == b"$OK 40" and c.applied == 40  # above what the simulator takes: answered here
    assert c.sc(32) is None and c.applied == 32


@pytest.mark.parametrize("build", [80, 32])
def test_hardware_maximum_is_written_once(build):
    c = ControllerState(FakeClock(), max_amps=24)
    c.set_hw_max(build)
    assert gc(c).split()[2] == b"%d" % build
    assert c.sc(3, b"M") == b"$NK %d" % build  # out of range: nothing written
    assert c.sc(20, b"M") == b"$OK 20" and c.applied == 20  # lowers the current applied
    assert gc(c) == b"$OK 6 20 20 20" and c.kept[2] == 24
    assert c.sc(30, b"M") == b"$NK 20" and c.sc(16, b"M") == b"$NK 20"
    c.reboot()
    assert gc(c).split()[2] == b"20"


def test_hardware_maximum_never_raises_the_current():
    c = ControllerState(FakeClock(), max_amps=24)
    c.sc(10)
    assert c.sc(20, b"M") == b"$OK 20" and c.applied == 10


def test_hot_refuses_sc_raise_but_not_sl():
    c = ControllerState(FakeClock(), max_amps=24)
    c.set_hot("half")
    assert c.sc(20, None) == b"$NK 12" and c.kept[2] == 24
    assert c.sc(10, None) == b"$OK 10" and c.kept[2] == 10
    assert c.sc(20, b"M") == b"$OK 20"  # no thermal check on the hardware maximum
    c.kept[1] = 24
    assert c.handle(b"$SL 1") == (b"$OK", 24) and c.applied == 24 and c.hot == "half"
    assert c.set_hot("off") is None


def test_failed_gfci_self_test_at_start_is_fault_09():
    c = ControllerState(FakeClock())
    c.selftest_fails = True
    assert c.rewrite_gs(b"$OK 01 0 01 0000") == b"$OK 01 0 01 4000"  # only a start runs the test
    c.reboot()
    assert c.rewrite_gs(b"$OK 02 0 02 0100") == b"$OK 09 0 02 4000"  # pilot not read: no vehicle flag
    assert c.handle(b"$SB") == (b"$OK 1", None)
    assert c.handle(b"$FF F 0") == (b"$OK", None) and c.flags & 0x0200
    assert c.state == 0x09  # until a restart
    c.reboot()
    assert c.state is None
    c.handle(b"$FF F 1")
    assert c.state is None
    c.reboot()
    assert c.state == 0x09


# ---- m3-cable-current-detection 1.1: PP detection -----------------------------------------------------------------
def test_ff_p_is_refused_by_a_build_without_detection():
    c = ControllerState(FakeClock())
    c.pp_build = False
    assert c.handle(b"$FF P 1") == (b"$NK", None) and not c.flags & 0x0040
    assert c.handle(b"$FF P 0") == (b"$NK", None)


def test_gv_and_version():
    c = ControllerState(FakeClock())
    assert c.rewrite_gv(b"$OK 8.2.3 5.0.1") == b"$OK 8.2.3 5.0.1"
    c.version = b"D9.0.0.legacy"
    assert c.rewrite_gv(b"$OK 8.2.3 5.0.1") == b"$OK D9.0.0.legacy 5.0.1"
    assert c.ab_body() == b"$AB 00 D9.0.0.legacy"


@pytest.mark.parametrize("rating", [13, 20, 32, 63])
def test_cable_rating_in_gc_after_a_plug_in(rating):
    c = ControllerState(FakeClock(), max_amps=40)
    c.cable = rating
    c.handle(b"$FF P 1")
    assert gc(c).split()[4] == b"40"  # no vehicle
    c.rewrite_at(b"$AT 02 02 32 0100")
    assert gc(c).split()[4] == b"%d" % min(rating, 40)
    assert c.applied == min(rating, 40) and c.sc_due == (rating < 40)
    c.rewrite_at(b"$AT 01 01 32 0000")
    assert gc(c).split()[4] == b"40"


def test_cable_ignored_with_detection_off():
    c = ControllerState(FakeClock())
    c.cable = 13
    c.rewrite_at(b"$AT 02 02 32 0100")
    assert gc(c).split()[4] == b"32" and not c.sc_due


@pytest.mark.parametrize("cable,fault", [(None, b"10"), (0, b"0f")])
def test_plug_in_without_resistor_or_shorted_is_a_fault_until_unplugged(cable, fault):
    c = ControllerState(FakeClock())
    c.handle(b"$SB")
    c.cable = cable
    c.handle(b"$FF P 1")
    c.rewrite_gs(b"$OK 01 0 01 0000")
    assert c.rewrite_gs(b"$OK 02 0 02 0100") == b"$OK %s 0 02 0100" % fault
    assert c.rewrite_gs(b"$OK 03 0 03 0140") == b"$OK %s 0 03 0140" % fault
    assert c.rewrite_gg(b"$OK 16000 240000 3 0").split()[1] == b"0"
    assert c.rewrite_gs(b"$OK 01 0 01 0000") == b"$OK 01 0 01 0000"


def test_short_circuit_at_start_shows_what_the_commands_write():
    c = ControllerState(FakeClock())
    c.cable = 0
    c.handle(b"$FF P 1")
    c.reboot()
    gs = b"$OK 02 0 02 0100"
    assert c.rewrite_gs(gs) == b"$OK 0f 0 02 4000"
    c.run_command(b"$FE")  # not sleeping: nothing
    assert c.state == 0x0F
    c.run_command(b"$FS")
    assert c.rewrite_gs(gs) == b"$OK fe 0 02 4000"
    c.run_command(b"$FE")
    assert c.rewrite_gs(gs) == b"$OK 00 0 02 4000"
    assert c.handle(b"$FF P 0") == (b"$OK", None) and c.loop_ended
    assert c.rewrite_gs(gs) == b"$OK 02 0 02 4100"  # the boot lock is still to be released


def test_no_resistor_at_start_is_no_fault():
    c = ControllerState(FakeClock())
    c.cable = None
    c.handle(b"$FF P 1")
    c.reboot()
    assert c.state is None


# ---- the control commands on the wire ----------------------------------------------------------------------------
@arun
async def test_installer_writes_on_the_wire():
    async with Rig(strict=True, augment=True) as rig:
        assert await rig.ctl("maximum 24") == "ok"
        assert await rig.evse.wait_rx(Rig.frame("$SC 24 V"))
        await rig.evse.send(b"$OK 24\r")
        assert body_of(await ask(rig, "$SC 32", "01")) == "$OK 32 :01"
        assert await rig.evse.wait_rx(Rig.frame("$SC 32 V"))
        await rig.evse.send(b"$OK 32\r")
        assert body_of(await ask(rig, "$SC 20 M", "02")) == "$OK 20 :02"
        assert await rig.evse.wait_rx(Rig.frame("$SC 20 V"))
        await rig.evse.send(b"$OK 20\r")
        await rig.esp.send(Rig.frame("$GC :03"))
        assert await rig.evse.wait_rx(Rig.frame("$GC"))
        await rig.evse.send(b"$OK 6 80 32 32\r")
        assert await rig.esp.wait_rx(Rig.frame("$OK 6 20 20 20 :03"))
        assert body_of(await ask(rig, "$SL 1", "04")) == "$OK :04"
        assert await rig.evse.wait_rx(Rig.frame("$SC 12 V"))
        assert " level=1 " in await rig.ctl("state")
        assert b"$SL" not in rig.evse.rx and b" M^" not in rig.evse.rx
        assert await rig.ctl("level 2") == "ok"
        assert await rig.ctl("hwmax 32") == "ok"
        assert " level=2 kept_l1=12 kept_l2=32 hw_max=32 hw_written=0 " in await rig.ctl("state")
        assert await rig.ctl("hwmax 40 written") == "ok"
        assert body_of(await ask(rig, "$SC 30 M", "05")) == "$NK 40 :05"


@arun
async def test_drop_write_loses_only_the_reply_of_the_next_write():
    async with Rig(strict=True, augment=True) as rig:
        assert await rig.ctl("drop-write") == "ok"
        assert " drop_write=1 " in await rig.ctl("status") + " "
        assert body_of(await ask(rig, "$GY", "01")) == "$OK 0 0 0 :01"  # a read is answered
        await rig.esp.send(Rig.frame("$SC 16 V :02"))  # nor is the link's own current a write
        assert await rig.evse.wait_rx(Rig.frame("$SC 16 V"))
        await rig.evse.send(b"$OK 16\r")
        assert await rig.esp.wait_rx(Rig.frame("$OK 16 :02"))
        await rig.esp.send(Rig.frame("$FF P 1 :03"))
        await asyncio.sleep(0.2)
        assert b":03^" not in bytes(rig.esp.rx) and "flags=0041" in await rig.ctl("state")  # applied all the same
        assert body_of(await ask(rig, "$FF P 0", "04")) == "$OK :04"


@arun
async def test_cable_version_and_short_circuit_on_the_wire():
    async with Rig(strict=True, augment=True) as rig:
        assert await rig.ctl("version D9.0.0.legacy") == "ok"
        await rig.esp.send(Rig.frame("$GV :01"))
        assert await rig.evse.wait_rx(Rig.frame("$GV"))
        await rig.evse.send(b"$OK 8.2.3 5.0.1\r")
        assert await rig.esp.wait_rx(Rig.frame("$OK D9.0.0.legacy 5.0.1 :01"))

        await ask(rig, "$FF P 1", "02")
        assert await rig.ctl("cable 20") == "ok"
        await rig.evse.send(Rig.frame("$AT 02 02 32 0100"))
        assert await rig.evse.wait_rx(Rig.frame("$SC 20 V"))
        assert await rig.esp.wait_rx(Rig.frame("$AT 02 02 20 4100"))
        await rig.evse.send(b"$OK 20\r")

        assert await rig.ctl("cable short") == "ok"
        assert await rig.ctl("reboot") == "ok"
        assert await rig.esp.wait_rx(Rig.frame("$AB 00 D9.0.0.legacy") + Rig.frame("$AT 0f 01 32 4000"))
        await rig.esp.send(Rig.frame("$FS :03"))
        assert await rig.evse.wait_rx(Rig.frame("$FS"))  # still forwarded
        await rig.evse.send(b"$OK\r")
        assert "evse_state=fe " in await rig.ctl("state")
        assert body_of(await ask(rig, "$FF P 0", "04")) == "$OK :04"
        assert await rig.evse.wait_rx(Rig.frame("$FE"))  # the loop over, the controller is awake
        assert (await rig.ctl("cable 25")).startswith("err")


@arun
async def test_selftest_and_pp_build_commands():
    async with Rig(strict=True, augment=True) as rig:
        assert await rig.ctl("selftest fail") == "ok"
        assert await rig.ctl("reboot") == "ok"
        assert await rig.esp.wait_rx(Rig.frame("$AB 00 8.2.3") + Rig.frame("$AT 09 01 32 4000"))
        assert await rig.ctl("selftest ok") == "ok"
        assert await rig.ctl("pp-build off") == "ok"
        assert body_of(await ask(rig, "$FF P 1", "01")) == "$NK :01"
        assert await rig.ctl("pp-build on") == "ok"
        assert body_of(await ask(rig, "$FF P 1", "02")) == "$OK :02"
        for bad in ("selftest", "pp-build maybe", "level 3", "maximum x", "hwmax 99", "version"):
            assert (await rig.ctl(bad)).startswith("err"), bad


# ---- m3-controller-installer-tools 1.3 ---------------------------------------------------------------------------
@pytest.mark.parametrize("attr,letter,code", [("ground_bad", b"G", 0x07), ("relay_stuck", b"R", 0x08)])
def test_failed_ground_or_relay_check_at_start_blocks_only_while_the_check_is_on(attr, letter, code):
    c = ControllerState(FakeClock())
    setattr(c, attr, True)
    assert c.state is None  # only a start runs the checks
    c.reboot()
    assert c.rewrite_gs(b"$OK 02 0 02 0100") == b"$OK %02x 0 02 4000" % code
    c.run_command(b"$FS")
    assert c.state == 0xFE
    c.run_command(b"$FE")
    assert c.state == 0x00
    assert c.handle(b"$FF " + letter + b" 0") == (b"$OK", None)
    assert c.state == 0x00 and not c.loop_ended  # until a restart
    c.reboot()
    assert c.state is None
    c.handle(b"$FF " + letter + b" 1")
    c.reboot()
    assert c.state == code


def test_overheating_is_a_fault_without_a_vehicle():
    c = ControllerState(FakeClock())
    c.overheat = True
    assert c.locked and c.rewrite_gs(b"$OK 01 0 01 0000") == b"$OK 01 0 01 4000"  # waiting for `$SB`: not looking
    assert c.handle(b"$SB") == (b"$OK 0", None)
    assert c.rewrite_gs(b"$OK 01 0 01 0000") == b"$OK 0a 0 01 0002"
    assert c.handle(b"$SB") == (b"$OK 1", None)
    assert c.rewrite_gs(b"$OK 02 0 02 0100") == b"$OK 0a 0 02 0102"  # the vehicle flag is a reading
    assert c.rewrite_gg(b"$OK 16000 240000 3 0").split()[1] == b"0"
    assert c.rewrite_gp(b"$OK 250 251 0 0") == b"$OK 750 750 0 0"
    c.handle(b"$FF T 0")
    assert c.rewrite_gs(b"$OK 01 0 01 0000") == b"$OK 01 0 01 0000"
    c.handle(b"$FF T 1")
    assert c.state == 0x0A
    c.overheat = False
    assert c.state == 0x01


def test_ga_and_sa_with_and_without_the_sign():
    c = ControllerState(FakeClock())
    assert c.handle(b"$GA") == (b"$OK 220 0", None)
    assert c.handle(b"$SA 214 -135") == (b"$OK", None)
    assert c.handle(b"$GA") == (b"$OK 214 -135", None)
    c.sa_signed = False
    assert c.handle(b"$SA 214 -135") == (b"$OK", None)
    assert c.handle(b"$GA") == (b"$OK 214 -2865", None)
    assert c.handle(b"$SA 200 40") == (b"$OK", None) and c.handle(b"$GA") == (b"$OK 200 40", None)
    c.reboot()
    assert c.handle(b"$GA") == (b"$OK 200 40", None)  # EEPROM
    for bad in (b"$SA", b"$SA 214", b"$SA x 0", b"$SA 1 2 3"):
        assert c.handle(bad) == (b"$NK", None), bad


def test_s0_sets_the_display_flag_and_a_mono_build_refuses_it():
    c = ControllerState(FakeClock())
    assert c.handle(b"$S0 0") == (b"$OK", None) and c.flags & 0x0100
    assert c.handle(b"$S0 1") == (b"$OK", None) and not c.flags & 0x0100
    assert c.handle(b"$S0")[0] == b"$NK"
    c.set_rgb_build(False)
    assert c.flags & 0x0100
    assert c.handle(b"$S0 1") == (b"$NK", None) and c.flags & 0x0100


def test_fc_zeroes_the_counters_and_the_energy_total():
    c = ControllerState(FakeClock())
    assert c.rewrite_gf(b"$OK 1 2 3") == b"$OK 1 2 3"
    c.faults = [1, 14, 255]
    assert c.rewrite_gf(b"$OK 0 0 0") == b"$OK 1 e ff"
    assert c.rewrite_gu(b"$OK 5000 18000000") == b"$OK 18000000 5000"
    assert c.handle(b"$FC") == (b"$OK", None)
    assert c.rewrite_gf(b"$OK 7 7 7") == b"$OK 0 0 0"
    assert c.rewrite_gu(b"$OK 5000 18000000") == b"$OK 18000000 0"  # the session energy stays
    assert c.rewrite_gu(b"$OK 5100 18360000") == b"$OK 18360000 100"
    assert c.rewrite_gu(b"$OK 20 72000") == b"$OK 72000 20"  # a new session in the simulator


def test_fc_before_any_energy_read_and_a_build_that_refuses_it():
    c = ControllerState(FakeClock())
    c.handle(b"$FC")
    assert c.rewrite_gu(b"$OK 5000 18000000") == b"$OK 18000000 0"
    old = ControllerState(FakeClock())
    old.fc_build, old.faults = False, [1, 0, 0]
    assert old.handle(b"$FC") == (b"$NK", None) and old.faults == [1, 0, 0]


@arun
async def test_new_writes_and_controls_on_the_wire():
    async with Rig(strict=True, augment=True) as rig:
        await ask(rig, "$SB", "01")
        assert await rig.ctl("ammeter 180 -135") == "ok"
        assert body_of(await ask(rig, "$GA", "02")) == "$OK 180 -135 :02"
        assert await rig.ctl("sa-build unsigned") == "ok"
        assert await rig.ctl("drop-write") == "ok"
        await rig.esp.send(Rig.frame("$SA 190 -135 :03"))
        await asyncio.sleep(0.2)
        assert b":03^" not in bytes(rig.esp.rx)
        assert body_of(await ask(rig, "$GA", "04")) == "$OK 190 -2865 :04"
        assert await rig.ctl("faults 1 2 3") == "ok"
        assert " faults=1,2,3 " in await rig.ctl("state") + " "
        assert await rig.ctl("fc-build off") == "ok"
        assert body_of(await ask(rig, "$FC", "05")) == "$NK :05"
        assert await rig.ctl("fc-build on") == "ok"
        assert body_of(await ask(rig, "$FC", "06")) == "$OK :06"
        assert await rig.ctl("rgb-build off") == "ok"
        assert body_of(await ask(rig, "$S0 1", "07")) == "$NK :07"
        assert rig.evse.rx == b""  # none of them reaches the simulator

        assert await rig.ctl("overheat on") == "ok"
        assert await rig.esp.wait_rx(Rig.frame("$AT 0a 01 32 0002"))
        assert await rig.ctl("overheat off") == "ok"
        assert await rig.esp.wait_rx(Rig.frame("$AT 01 01 32 0000"))
        assert await rig.ctl("ground fail") == "ok"
        assert await rig.ctl("reboot") == "ok"
        assert await rig.esp.wait_rx(Rig.frame("$AT 07 01 32 4000"))
        assert await rig.ctl("ground ok") == "ok"
        assert await rig.ctl("stuck-relay on") == "ok"
        assert await rig.ctl("reboot") == "ok"
        assert await rig.esp.wait_rx(Rig.frame("$AT 08 01 32 4000"))
        for bad in ("ammeter 1", "ammeter x 0", "faults 1 2", "faults 1 2 300", "ground", "stuck-relay maybe",
                    "overheat", "sa-build no", "fc-build", "rgb-build 1"):
            assert (await rig.ctl(bad)).startswith("err"), bad


# ---- m3-controller-installer-tools 1.4: the restart and the controller's own menu ---------------------------------
def test_stuck_relay_while_running_is_a_hard_fault_until_a_restart():
    c = ControllerState(FakeClock())
    c.handle(b"$SB")
    c.rewrite_gs(b"$OK 03 10 03 0140")
    c.weld_relay()
    assert not c.look() and c.state == 0x03  # looked for while the relay is open only
    c.rewrite_gs(b"$OK 02 0 02 0100")
    assert c.look() and not c.look()
    assert c.rewrite_gs(b"$OK 02 0 02 0100") == b"$OK 08 0 02 0102"  # 0x0002, and the vehicle flag is a reading
    c.run_command(b"$FS")
    assert c.rewrite_gs(b"$OK fe 0 01 0000") == b"$OK fe 0 01 0002"
    c.handle(b"$FF R 0")
    assert c.state == 0xFE and c.hard_fault  # until a restart
    c.reboot()
    assert not c.look() and c.state is None and not c.hard_fault  # check off: nothing sees it
    c.handle(b"$SB")
    c.handle(b"$FF R 1")
    assert c.look() and c.state == 0x08
    c.reboot()
    assert c.rewrite_gs(b"$OK 01 0 01 0000") == b"$OK 08 0 01 4000"  # a failed start: no 0x0002


def test_stuck_relay_is_not_looked_for_while_boot_locked():
    c = ControllerState(FakeClock())
    c.weld_relay()
    assert c.locked and not c.look()
    c.handle(b"$SB")
    assert c.look()


@pytest.mark.parametrize("name,bit", [("diode", 0x0002), ("vent", 0x0004), ("ground", 0x0008), ("relay", 0x0010),
                                      ("selftest", 0x0200), ("temp", 0x0400)])
def test_menu_switches_a_check(name, bit):
    c = ControllerState(FakeClock())
    assert c.menu(name, "off") and c.flags & bit
    assert c.menu(name, "on") and not c.flags & bit


def test_menu_display_and_what_has_no_menu():
    c = ControllerState(FakeClock())
    assert c.menu("display", "mono") and c.flags & 0x0100
    assert c.menu("display", "rgb") and not c.flags & 0x0100
    for name, value in (("bootlock", "off"), ("overcurrent", "off"), ("cable", "on"), ("diode", "mono"),
                        ("display", "off")):
        assert not c.menu(name, value), name
    c.set_rgb_build(False)
    assert not c.menu("display", "rgb")


async def wait_frame(rig: Rig, frame: bytes) -> None:
    assert await rig.esp.wait_rx(frame), bytes(rig.esp.rx)


@arun
async def test_real_fr_has_no_reply_and_is_deaf_until_the_boot():
    async with Rig(strict=True, augment=True) as rig:
        await ask(rig, "$SB", "01")
        assert await rig.ctl("fr-real on") == "ok"
        assert await rig.ctl("fr-delay 0.6") == "ok"
        await rig.esp.send(Rig.frame("$FR :02"))
        assert await rig.evse.wait_rx(Rig.frame("$FR"))  # the simulator resets too
        await rig.evse.send(b"$OK\r")
        await wait_frame(rig, Rig.frame("$AT 00 00 16 4000"))  # at once, before the slow part of the start
        await rig.esp.send(Rig.frame("$GY :03"))
        await asyncio.sleep(0.2)
        assert b":02^" not in bytes(rig.esp.rx) and b":03^" not in bytes(rig.esp.rx)
        assert b"$AB" not in bytes(rig.esp.rx)
        await wait_frame(rig, Rig.frame("$AB 00 8.2.3"))
        await wait_frame(rig, Rig.frame("$OK 0 0 0 :03"))  # waited in the controller's buffer
        rx = bytes(rig.esp.rx)
        assert rx.index(b"$AB") < rx.index(b":03^") and b":02^" not in rx


@arun
async def test_the_buffer_of_a_deaf_controller_overflows():
    async with Rig(strict=True, augment=True) as rig:
        await rig.ctl("fr-real on")
        await rig.ctl("fr-delay 0.5")
        await rig.esp.send(Rig.frame("$FR :01"))
        await wait_frame(rig, Rig.frame("$AT 00 00 16 4000"))
        for i in range(10):
            await rig.esp.send(Rig.frame(f"$GY :{i + 16:02X}"))  # 12 bytes each: five fit in 63
        await wait_frame(rig, Rig.frame("$OK 0 0 0 :14"))
        await asyncio.sleep(0.2)
        assert b":15^" not in bytes(rig.esp.rx)


@arun
async def test_a_lost_fr_does_nothing():
    async with Rig(strict=True, augment=True, fr_boot_delay_s=0.1) as rig:
        await ask(rig, "$SB", "01")
        assert await rig.ctl("lose-fr") == "ok"
        await rig.esp.send(Rig.frame("$FR :02"))
        await asyncio.sleep(0.4)
        assert b"$AB" not in bytes(rig.esp.rx) and rig.evse.rx == b"" and "locked=0" in await rig.ctl("state")
        await rig.esp.send(Rig.frame("$FR :03"))  # the next one arrives
        assert await rig.evse.wait_rx(Rig.frame("$FR"))
        await wait_frame(rig, Rig.frame("$AB 00 8.2.3"))


@arun
async def test_fr_from_a_failed_start():
    async with Rig(strict=True, augment=True) as rig:
        for cmd in ("fr-real on", "fr-delay 0.1", "stuck-relay on", "reboot"):
            assert await rig.ctl(cmd) == "ok"
        fault = Rig.frame("$AT 08 01 32 4000")
        await wait_frame(rig, fault)
        rig.esp.rx.clear()
        await rig.esp.send(Rig.frame("$FR :01"))
        await wait_frame(rig, Rig.frame("$AB 00 8.2.3") + fault)  # still stuck: the start fails again
        rig.esp.rx.clear()
        assert await rig.ctl("menu relay off") == "ok"
        assert b"$" not in bytes(rig.esp.rx)  # not a word on the line
        await rig.esp.send(Rig.frame("$FR :02"))
        await wait_frame(rig, Rig.frame("$AB 00 8.2.3"))
        assert "evse_state=- " in await rig.ctl("state")


@arun
async def test_stuck_relay_now_and_slow_overheat_on_the_wire():
    async with Rig(strict=True, augment=True, deaf_s=0.6) as rig:
        await ask(rig, "$SB", "01")
        assert await rig.ctl("stuck-relay now") == "ok"
        await wait_frame(rig, Rig.frame("$AT 08 01 32 0002"))
        await rig.ctl("stuck-relay off")
        await rig.ctl("reboot nolock")

        assert await rig.ctl("overheat slow") == "ok"
        await wait_frame(rig, Rig.frame("$AT 0a 01 32 0002"))
        rig.esp.rx.clear()
        await rig.esp.send(Rig.frame("$GY :02"))
        await asyncio.sleep(0.3)
        assert b":02^" not in bytes(rig.esp.rx)  # deaf
        await wait_frame(rig, Rig.frame("$OK 0 0 0 :02"))
        await rig.evse.send(Rig.frame("$AT 02 02 32 0100"))  # with a vehicle it stays in the fault, listening
        await wait_frame(rig, Rig.frame("$AT 0a 02 32 0102"))
        await rig.esp.send(Rig.frame("$GY :03"))
        assert await rig.esp.wait_rx(Rig.frame("$OK 0 0 0 :03"), timeout=0.3)
        for bad in ("fr-real", "fr-delay x", "menu bootlock off", "lose-fr 2", "stuck-relay later"):
            assert (await rig.ctl(bad)).startswith("err"), bad


# ---- display (F17 of m4-controller-display) ----------------------------
def shown(c: ControllerState) -> tuple[str, list[str], int | None]:
    return c.screen()["writer"], c.screen()["lines"], c.screen()["colour"]


def test_display_writes_and_the_controller_takes_it_back():
    c = ControllerState(FakeClock())
    own = "~" * 16
    assert shown(c) == ("controller", [own, own], None)
    assert c.display(b"$F0 0", True) == (b"$OK", True)
    # Seven spaces in a row do not fit in one command: written in two.
    assert c.display(b"$FP 0 0 Ready       16 A", True) == (b"$NK", False)
    assert c.display(b"$FP 0 0 Ready     ", True) == (b"$OK", True)
    assert c.display(b"$FP 10 0   16 A", True) == (b"$OK", True)
    assert c.display(b"$FB 6", True) == (b"$OK", True)
    assert c.display(b"$FP 6 1 12.4 kWh  ", True) == (b"$OK", True)  # from a column, trailing spaces kept
    assert shown(c) == ("nova", ["Ready       16 A", "~~~~~~12.4 kWh  "], 6)
    c.display(b"$FP 10 0 too long for it", True)
    assert c.screen()["lines"][0] == "Ready     too lo"
    assert c.display(b"$F0 1", True) == (b"$OK", True)
    assert shown(c) == ("controller", [own, own], None)


def test_display_counts_every_space_as_a_new_word():
    c = ControllerState(FakeClock())
    # `$FP x y` and the sequence id leave 6 words of text: 5 spaces in it are read, a sixth is not.
    assert c.display(b"$FP 0 0 a" + b" " * 5 + b"b", True) == (b"$OK", True)
    assert c.display(b"$FP 0 0 a" + b" " * 6 + b"b", True) == (b"$NK", False)
    assert c.display(b"$FP 0 0 a" + b" " * 6 + b"b", False) == (b"$OK", True)
    assert c.screen()["lines"][0] == "a      b" + "~" * 8


def test_display_refusals_change_nothing():
    c = ControllerState(FakeClock())
    before = shown(c)
    for bad in (b"$F0", b"$F0 0 0", b"$FB", b"$FB 8", b"$FB x", b"$FP 0 0", b"$FP 0 2 a", b"$FP 16 0 a", b"$FP x 0 a"):
        assert c.display(bad, True)[0] == b"$NK", bad
    assert shown(c) == before
    c.lcd_build = False
    assert c.display(b"$FP 0 0 a", True) == (b"$NK", True) and c.display(b"$FB 1", True) == (b"$NK", True)
    assert c.display(b"$F0 0", True) == (b"$OK", True)
    c.lcd_build, c.hard_fault = True, True
    assert c.display(b"$FP 0 0 a", True) == (b"$NK", True) and c.display(b"$FB 1", True) == (b"$OK", True)
    c.reboot(lock=None)
    assert c.writer == "controller"


@arun
async def test_display_over_the_wire_and_on_the_control_port():
    async with Rig(strict=True, augment=True) as rig:
        assert await ask(rig, "$F0 0", "0A") == Rig.frame("$OK :0A")[:-1]
        assert await ask(rig, "$FP 0 1 Charge 12,4 kWh", "0B") == Rig.frame("$OK :0B")[:-1]
        screen = json.loads((await rig.ctl("screen")).removeprefix("ok "))
        assert screen == {"writer": "nova", "colour": None, "lines": ["~" * 16, "Charge 12,4 kWh~"]}
        # An 11th word: `$NK` without sequence id, the failed tokenizer's answer.
        assert await ask(rig, "$FP 0 0 a      b", "0C") == Rig.frame("$NK")[:-1]
        assert await rig.ctl("lcd-build off") == "ok"
        assert await ask(rig, "$FB 3", "0D") == Rig.frame("$NK :0D")[:-1]
        assert await rig.ctl("reboot") == "ok"
        assert json.loads((await rig.ctl("screen")).removeprefix("ok "))["writer"] == "controller"
        assert rig.evse.rx == b""  # none of it reaches the simulator
