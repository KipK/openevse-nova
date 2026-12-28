"""Controller augmentation: behaviour of the real OpenEVSE controller that the simulator lacks.

Pure state machine (no I/O, injectable clock). Implemented from the observable behaviour of the
controller firmware 8.2.x (rapi_proc.cpp, J1772EvseController.cpp): heartbeat supervision
(`$SY`, `$GY`), voltage (`$SV`), boot lock (`$SB`), feature flags (`$FF`, `$GE`), fault counters (`$GF`) and the
current lowered by a hot controller (`hot`). From 9.0: the maximum kept per service level (`$SC n`, `$SL`), the
hardware maximum (`$SC n M`), what the display shows (`$F0`, `$FP`, `$FB`), the checks that block a start (ground, stuck relay, GFCI self-test), an overheating, the
PP cable detection (`$FF P`), the ammeter calibration (`$GA`, `$SA`), the display type (`$S0`) and the counter reset
(`$FC`).
"""
from __future__ import annotations

import time
from collections.abc import Callable

HS_ACK_COOKIE = 165  # `$SY 165` acknowledges a missed pulse (restores the EEPROM max current)
HS_MISSEDPULSE = 1  # semi-permanent record: a pulse was missed and acknowledged
HS_MISSEDPULSE_NOACK = 2  # a pulse was missed and not acknowledged yet

ECF_L2 = 0x0001
ECF_GND_CHK_DISABLED = 0x0008
ECF_STUCK_RELAY_CHK_DISABLED = 0x0010
ECF_MONO_LCD = 0x0100
ECF_TEMP_CHK_DISABLED = 0x0400
ECF_AUTO_SVC_LEVEL_DISABLED = 0x0020
ECF_PP_AUTO_AMPACITY = 0x0040
ECF_GFI_TEST_DISABLED = 0x0200
FLAG_BOOT_LOCK_DISABLED = 0x2000
# `$FF <letter> <0|1>`: letter -> (flag bit, True when the bit means "disabled").
# Mapping of controller 8.2.x (J1772EvseController.h ECF_*). P is the one positive flag.
FF_FLAGS: dict[str, tuple[int, bool]] = {
    "B": (0x8000, True),  # front button
    "D": (0x0002, True),  # diode check
    "F": (0x0200, True),  # GFI self test
    "G": (0x0008, True),  # ground check
    "L": (0x2000, True),  # boot lock
    "O": (0x4000, True),  # overcurrent check
    "P": (0x0040, False),  # PP auto ampacity (bit set = enabled)
    "R": (0x0010, True),  # stuck relay check
    "T": (0x0400, True),  # temperature monitoring
    "V": (0x0004, True),  # vent required check
    "Z": (0x0800, True),  # zero-crossing relay switch
}
FF_NO_FLAG = "E"  # command echo: accepted, no persistent flag bit

AB_FW = b"8.2.3"  # firmware version announced by a simulated reboot (`$AB 00 <fw>`)
INTERCEPTED = (b"$GY", b"$SY", b"$SV", b"$SB", b"$FF", b"$SL", b"$GA", b"$SA", b"$S0", b"$FC")
VFLAG_HARD_FAULT = 0x0002  # a fault that blocks the main loop
VFLAG_BOOT_LOCK = 0x4000  # `$GS` / `$AT` vflags: locked at boot, shown until `$SB`
DISPLAY = (b"$F0", b"$FP", b"$FB")  # answered from the raw command, `display()`
MAX_WORDS = 10  # `ESRAPI_MAX_ARGS`: the command, its arguments and the sequence id
LCD_COLUMNS = 16
OWN_TEXT = "~" * LCD_COLUMNS  # a line the controller wrote itself: the relay has no model of its screen
REWRITTEN = (b"$GG", b"$GE", b"$GS", b"$GU", b"$GC", b"$GF", b"$GP", b"$GV")
# A hot controller, level -> (part of its maximum, ambient temperature in 0.1 degC): design F2 of m3-controller-health.
HOT_LEVELS = {"half": (2, 660), "quarter": (4, 690)}
MIN_AMPS = 6
PANIC_TEMPERATURE = 750  # 0.1 degC, read by `$GP` while overheating
L1_MAX_AMPS = 24
L2_MAX_AMPS = 80
L1_DEFAULT_AMPS = 12
SIM_MAX_AMPS = 32  # the simulator clamps `$SC` there: the relay answers above it itself
CABLE_RATINGS = (13, 20, 32, 63)
STATE_NO_GROUND = 0x07
STATE_STUCK_RELAY = 0x08
STATE_GFI_TEST_FAILED = 0x09
STATE_OVER_TEMPERATURE = 0x0A
STATE_PP_SHORTED = 0x0F
STATE_PP_MISSING = 0x10
# The switches of the controller's own menu; the boot lock, over-current and cable detection have none.
MENU_CHECKS = {"diode": "D", "vent": "V", "ground": "G", "relay": "R", "selftest": "F", "temp": "T"}
STATE_SLEEPING = 0xFE
VFLAG_EV_CONNECTED = 0x0100


def _int(token: bytes) -> int | None:
    try:
        return int(token, 10)
    except ValueError:
        return None


class ControllerState:
    def __init__(self, clock: Callable[[], float] = time.monotonic, max_amps: int = 32,
                 flags: int = ECF_L2, button: bool = True) -> None:
        self.clock = clock
        # False: built without `BTN_MENU`, as the 9.x Wi-Fi builds: no front button, `$FF B` is refused.
        self.button = button
        self.flags = flags & 0xFFFF
        # EEPROM: the maximum kept per service level, and the hardware maximum (unwritten: the build's).
        self.kept = {1: L1_DEFAULT_AMPS, 2: max_amps}
        self.hw_max, self.hw_written = L2_MAX_AMPS, False
        # What the tests set: a build with PP detection, the PP pin (rating, None no resistor, 0 shorted), the
        # GFCI self-test result and the version announced (None: the simulator's).
        self.pp_build = True
        self.cable: int | None = 32
        self.selftest_fails = self.ground_bad = self.relay_stuck = False
        self.overheat = self.overheat_slow = False  # a sensor reads too hot; deaf between two listens
        self.relay_welded = False  # a relay that stuck while running
        self.sa_signed = self.fc_build = self.rgb_build = self.lcd_build = True
        # EEPROM: the ammeter scale and offset. None for the counts: the simulator's, until set or reset.
        self.ammeter = (220, 0)
        self.faults: list[int] | None = None
        self.wh_seen: int | None = None  # the simulator's last energy total, and what `$FC` took off it
        self.wh_base: int | None = 0
        self.version: bytes | None = None
        self.modelled = False  # the current applied may differ from what the simulator reports
        self.sc_due = False  # the current was lowered at a plug-in: the simulator is to be told
        self.loop_ended = False  # a start loop just ended: the simulator is to be woken
        self.commanded: int | None = None  # last `$SC n` seen, to avoid raising on expiry
        self.hb_interval = self.hb_current = 0
        self.reboot(lock=None, volatile_hb=True)

    # ---- state ---------------------------------------------------------
    def reboot(self, lock: bool | None = True, volatile_hb: bool = False) -> None:
        """Simulated controller reboot: volatile state lost.

        The heartbeat interval and fallback current are EEPROM-persisted and kept (volatile_hb=True
        clears them); the missed-pulse trigger is cleared and supervision restarts at boot.

        lock=None keeps the boot-lock flag as is, True enables the boot lock (clears the
        disabled bit), False disables it (sets 0x2000).
        """
        if lock is True:
            self.flags &= ~FLAG_BOOT_LOCK_DISABLED
        elif lock is False:
            self.flags |= FLAG_BOOT_LOCK_DISABLED
        if volatile_hb:
            self.hb_interval = self.hb_current = 0
        self.own_screen()
        self.hb_trigger = 0
        self.hot: str | None = None  # a `HOT_LEVELS` key
        self.evse_state: int | None = None  # last state seen from the simulator ($GS / $AT)
        self.pilot_state, self.vflags = b"01", b"0000"  # likewise, for the relay's own `$AT`
        self.last_pulse = self.clock()
        self.voltage_mv: int | None = None
        # Both set at a start only. The flag is cleared by `$SB`; the wait also by the setting turned off.
        self.lock_flag = self.locked = self.boot_lock_enabled
        self.commanded = None
        self.cable_amps: int | None = None  # the rating read at plug-in
        self.plug_fault: int | None = None  # a PP fault that unplugging ends
        # A start that never gets to its main loop: what the state reads, and why.
        checks = ((self.ground_bad, ECF_GND_CHK_DISABLED, STATE_NO_GROUND),
                  (self.relay_stuck, ECF_STUCK_RELAY_CHK_DISABLED, STATE_STUCK_RELAY),
                  (self.selftest_fails, ECF_GFI_TEST_DISABLED, STATE_GFI_TEST_FAILED))
        self.start_fault: int | None = next(
            (code for failed, disabled, code in checks if failed and not self.flags & disabled), None)
        if self.start_fault is None and self.pp_enabled and self.cable == 0:
            self.start_fault = STATE_PP_SHORTED
        self.loop_state = self.start_fault
        self.hard_fault = False  # the loop state comes from a fault of the main loop, not of the start

    # ---- display -------------------------------------------------------
    def own_screen(self) -> None:
        """The controller writes its own screen: at a start and after `$F0 1`."""
        self.writer = "controller"
        self.lines = [OWN_TEXT, OWN_TEXT]
        self.colour: int | None = None  # the last `$FB`

    def display(self, body: bytes, sequenced: bool) -> tuple[bytes, bool]:
        """`$F0`, `$FP`, `$FB` as rapi_proc.cpp reads them: every space ends a word, and `$FP` puts the spaces of
        its text back. `body` is the raw command without sequence id and checksum. Returns the reply and whether it
        carries the sequence id (an 11th word fails the tokenizer, which answers without one)."""
        words = body.split(b" ")
        if len(words) + sequenced > MAX_WORDS:
            return b"$NK", False
        cmd, args = words[0].upper(), words[1:]
        if cmd == b"$F0":
            if len(args) != 1:
                return b"$NK", True
            if args[0].startswith(b"0"):
                self.writer = "nova"
            else:
                self.own_screen()
        elif not self.lcd_build:  # no 16x2 display in the build: both commands are unknown to it
            return b"$NK", True
        elif cmd == b"$FB":
            code = _int(args[0]) if len(args) == 1 else None
            if code is None or not 0 <= code <= 7:
                return b"$NK", True
            self.colour = code
        else:  # $FP <column> <row> <text, spaces included>
            if len(args) < 3 or self.hard_fault:
                return b"$NK", True
            x, y = _int(args[0]), _int(args[1])
            if x is None or y not in (0, 1) or not 0 <= x < LCD_COLUMNS:
                return b"$NK", True
            text = b" ".join(args[2:]).decode("latin-1")
            line = self.lines[y]
            self.lines[y] = (line[:x] + text + line[x + len(text):])[:LCD_COLUMNS]
        return b"$OK", True

    def screen(self) -> dict:
        return {"writer": self.writer, "colour": self.colour, "lines": list(self.lines)}

    @property
    def boot_lock_enabled(self) -> bool:
        return not self.flags & FLAG_BOOT_LOCK_DISABLED

    @property
    def expired(self) -> bool:
        """A heartbeat miss is outstanding (trigger 2, not acknowledged)."""
        return self.hb_trigger == HS_MISSEDPULSE_NOACK

    @property
    def in_fault(self) -> bool:
        """EVSE_FAULT_STATE_BEGIN..END: states 0x04 (D) to 0x11 (EEPROM failure)."""
        return self.state is not None and 0x04 <= self.state <= 0x11

    @property
    def state(self) -> int | None:
        """The state reported: a fault modelled here, else the simulator's (`evse_state`)."""
        if self.loop_state is not None:
            return self.loop_state
        # The main loop looks at the temperature: not while a boot lock holds the start.
        if self.overheat and not self.locked and not self.flags & ECF_TEMP_CHK_DISABLED:
            return STATE_OVER_TEMPERATURE
        return self.evse_state if self.plug_fault is None else self.plug_fault

    @property
    def level(self) -> int:
        return 2 if self.flags & ECF_L2 else 1

    @property
    def pp_enabled(self) -> bool:
        return self.pp_build and bool(self.flags & ECF_PP_AUTO_AMPACITY)

    @property
    def level_cap(self) -> int:
        """The hardware bound of the level, which `$GC` gives second."""
        return L1_MAX_AMPS if self.level == 1 else self.hw_max

    @property
    def max_amps(self) -> int:
        """The maximum in force (`GetMaxCurrentCapacity`): the level's kept one, under the cable while a vehicle
        is connected, and the hardware bound."""
        amps = self.kept[self.level]
        if self.pp_enabled and self.cable_amps and self.evse_state in (2, 3):
            amps = min(amps, self.cable_amps)
        return max(MIN_AMPS, min(amps, self.level_cap))

    def note_sc(self, amps: int) -> None:
        self.commanded = amps

    @property
    def applied(self) -> int:
        """The current in force: the last one commanded, the maximum before any."""
        return self.max_amps if self.commanded is None else self.commanded

    def sc(self, amps: int, mode: bytes | None = b"V") -> bytes | None:
        """A `$SC` from the ESP (mode None: kept in EEPROM, `V`: volatile, `M`: hardware maximum). Returns the
        reply when the relay answers it, None to forward it to the simulator (noted)."""
        if mode == b"M":
            if self.hw_written or not MIN_AMPS <= amps <= L2_MAX_AMPS:
                return b"$NK %d" % self.hw_max
            applied = self.applied
            self.set_hw_max(amps, written=True)
            if applied > amps:  # lowers, never raises
                self.commanded = min(amps, self.max_amps)
            return b"$OK %d" % self.hw_max
        if self.hot and amps > self.applied:
            return b"$NK %d" % self.applied
        cap = self.level_cap if mode is None else self.max_amps
        clamped = max(MIN_AMPS, min(amps, cap))
        if mode is None:
            self.kept[self.level] = self.commanded = clamped
            self.modelled = True
        elif amps > cap:
            self.commanded, self.modelled = cap, True
        else:
            self.note_sc(amps)
            if amps <= SIM_MAX_AMPS:
                return None
            self.modelled = True
        return (b"$OK " if clamped == amps else b"$NK ") + b"%d" % clamped

    def set_hw_max(self, amps: int, written: bool = False) -> None:
        self.hw_max, self.hw_written, self.modelled = amps, written, True

    def set_level(self, level: int) -> None:
        """`$SL 1|2`: ends the automatic detection, puts the default voltage back and applies the maximum kept for
        the level, whole even when hot."""
        self.flags = self.flags & ~ECF_L2 | (ECF_L2 if level == 2 else 0) | ECF_AUTO_SVC_LEVEL_DISABLED
        self.voltage_mv = 240_000 if level == 2 else 120_000
        self.commanded, self.modelled = self.max_amps, True

    def run_command(self, name: bytes) -> None:
        """`$FS` / `$FE`: in a start loop they write over the state shown; `$FS` also ends a plug-in PP fault."""
        if name == b"$FS":
            self.plug_fault = None
            if self.loop_state is not None:
                self.loop_state = STATE_SLEEPING
        elif self.loop_state == STATE_SLEEPING:
            self.loop_state = 0

    def set_rgb_build(self, rgb: bool) -> None:
        self.rgb_build = rgb
        if not rgb:
            self.flags |= ECF_MONO_LCD

    def weld_relay(self) -> None:
        self.relay_stuck = self.relay_welded = True

    def look(self) -> bool:
        """The main loop's stuck relay check, on an open relay: true when it finds it now."""
        if (not self.relay_welded or self.locked or self.loop_state is not None or self.evse_state == 3
                or self.flags & ECF_STUCK_RELAY_CHK_DISABLED):
            return False
        self.loop_state, self.hard_fault = STATE_STUCK_RELAY, True
        return True

    def menu(self, name: str, value: str) -> bool:
        """A setting changed on the controller's own menu. False when it has no such choice."""
        if name in MENU_CHECKS and value in ("on", "off"):
            self._ff([MENU_CHECKS[name].encode(), b"1" if value == "on" else b"0"])
        elif name == "display" and value in ("mono", "rgb") and self.rgb_build:
            self.flags = self.flags & ~ECF_MONO_LCD | (ECF_MONO_LCD if value == "mono" else 0)
        else:
            return False
        return True

    @property
    def deaf_between_listens(self) -> bool:
        """An overheated controller without a vehicle listens once, then not for 5 s, again and again."""
        return self.overheat_slow and self.state == STATE_OVER_TEMPERATURE and self.evse_state not in (2, 3)

    def ab_body(self) -> bytes:
        return b"$AB 00 " + (self.version or AB_FW)

    def set_hot(self, level: str) -> int | None:
        """Go hot (`half`, `quarter`) or cool down (`off`), whatever was commanded before. Returns the current to
        force, None when it does not change."""
        before, was = self.applied, self.hot
        self.hot = None if level == "off" else level
        if self.hot == was:
            return None
        self.commanded = max(MIN_AMPS, self.max_amps // HOT_LEVELS[level][0]) if self.hot else self.max_amps
        return None if self.commanded == before else self.commanded

    def at_body(self) -> bytes:
        """`$AT <state> <pilot> <amps> <vflags>` for a change of current."""
        state = 1 if self.state is None else self.state
        return b"$AT %02x %s %d %s" % (state, self.pilot_state, self.applied, self._shown_vflags(self.vflags))

    def triple(self) -> bytes:
        return b"%d %d %d" % (self.hb_interval, self.hb_current, self.hb_trigger)

    def state_text(self) -> str:
        return (f"hb_interval={self.hb_interval} hb_current={self.hb_current} hb_trigger={self.hb_trigger} "
                f"hb_expired={int(self.expired)} locked={int(self.locked)} lock_flag={int(self.lock_flag)} "
                f"boot_lock={int(self.boot_lock_enabled)} "
                f"voltage_mv={'-' if self.voltage_mv is None else self.voltage_mv} flags={self.flags:04x} "
                f"evse_state={'-' if self.state is None else format(self.state, '02x')} "
                f"hot={self.hot or 'off'} commanded={'-' if self.commanded is None else self.commanded} "
                f"level={self.level} kept_l1={self.kept[1]} kept_l2={self.kept[2]} hw_max={self.hw_max} "
                f"hw_written={int(self.hw_written)} "
                f"cable={ {None: 'none', 0: 'short'}.get(self.cable, self.cable)} "
                f"selftest={'fail' if self.selftest_fails else 'ok'} ground={'fail' if self.ground_bad else 'ok'} "
                f"stuck_relay={'on' if self.relay_stuck else 'off'} overheat={'on' if self.overheat else 'off'} "
                f"ammeter={self.ammeter[0]},{self.ammeter[1]} "
                f"faults={'-' if self.faults is None else ','.join(map(str, self.faults))}")

    # ---- heartbeat expiry ----------------------------------------------
    def tick(self) -> tuple[bool, int | None]:
        """Expiry check (controller HsExpirationCheck): (expired now, current to force or None)."""
        if self.hb_interval == 0 or self.clock() - self.last_pulse <= self.hb_interval:
            return False, None
        self.hb_trigger = HS_MISSEDPULSE_NOACK
        self.last_pulse = self.clock()
        if self.commanded is None or self.hb_current < self.commanded:
            self.commanded = self.hb_current
            return True, self.hb_current
        return True, None

    def _restore(self) -> int | None:
        """HsRestoreAmpacity: only when a miss ever happened; returns the current to force."""
        if self.hb_trigger == 0:
            return None
        self.commanded = self.max_amps
        return self.max_amps

    # ---- commands --------------------------------------------------------
    def handle(self, body: bytes) -> tuple[bytes, int | None] | None:
        """Answer an augmented command. Returns (reply body, `$SC n V` to forward) or None.

        `body` is the command without sequence id and checksum, e.g. b"$SY 15 6".
        """
        tokens = body.split()
        if not tokens:
            return None
        cmd, args = tokens[0].upper(), tokens[1:]
        if cmd == b"$GY":
            return b"$OK " + self.triple(), None
        if cmd == b"$SY":
            return self._sy(args)
        if cmd == b"$SV":
            mv = _int(args[0]) if len(args) == 1 else None
            if mv is None:
                return b"$NK", None
            self.voltage_mv = mv
            return b"$OK", None
        if cmd == b"$SB":
            if self.in_fault:
                return b"$OK 1", None  # refused: the lock stays
            self.lock_flag = self.locked = False
            return b"$OK 0", None
        if cmd == b"$FF":
            return self._ff(args), None
        if cmd == b"$GA":
            return b"$OK %d %d" % self.ammeter, None
        if cmd == b"$SA":
            return self._sa(args), None
        if cmd == b"$S0":
            if len(args) != 1 or not self.rgb_build:
                return b"$NK", None
            self.flags = self.flags & ~ECF_MONO_LCD | (ECF_MONO_LCD if args[0].startswith(b"0") else 0)
            return b"$OK", None
        if cmd == b"$FC":
            if not self.fc_build:
                return b"$NK", None
            self.faults, self.wh_base = [0, 0, 0], self.wh_seen
            return b"$OK", None
        if cmd == b"$SL":
            if len(args) != 1 or args[0] not in (b"1", b"2", b"A"):
                return b"$NK", None
            if args[0] == b"A":
                self.flags &= ~ECF_AUTO_SVC_LEVEL_DISABLED
                return b"$OK", None
            self.set_level(int(args[0]))
            return b"$OK", self.applied
        return None

    def _sy(self, args: list[bytes]) -> tuple[bytes, int | None]:
        sc = None
        rc = 0
        if len(args) == 0:  # pulse; a pending unacknowledged miss is reported with $NK
            rc = 1 if self.hb_trigger == HS_MISSEDPULSE_NOACK else 0
            self.last_pulse = self.clock()
        elif len(args) == 2:
            interval, current = _int(args[0]), _int(args[1])
            interval = (interval or 0) & 0xFFFF
            current = (current or 0) & 0xFF
            if interval == 0:
                sc = self._restore()
            self.hb_interval, self.hb_current = interval, current
            self.hb_trigger = 0
            self.last_pulse = self.clock()
        elif len(args) == 1:  # acknowledge a missed pulse
            rc = 1
            if (_int(args[0]) or 0) & 0xFF == HS_ACK_COOKIE:
                rc = 0
                if self.hb_trigger == HS_MISSEDPULSE_NOACK:
                    sc = self._restore()
                    self.hb_trigger = HS_MISSEDPULSE
        else:
            rc = 1
        return (b"$OK " if rc == 0 else b"$NK ") + self.triple(), sc

    def _sa(self, args: list[bytes]) -> bytes:
        """Two 16-bit values, unchecked. A build older than the signed parser counts `-` as a digit (-3)."""
        if len(args) != 2 or any(_int(a) is None for a in args):
            return b"$NK"
        values = []
        for arg in args:
            value = int(arg)
            if not self.sa_signed:
                value = 0
                for char in arg:
                    value = value * 10 + char - ord("0")
            values.append((value + 0x8000) % 0x10000 - 0x8000)
        self.ammeter = (values[0], values[1])
        return b"$OK"

    def _ff(self, args: list[bytes]) -> bytes:
        if len(args) != 2 or len(args[0]) != 1 or len(args[1]) != 1 or args[1] not in (b"0", b"1"):
            return b"$NK"
        letter, on = args[0].decode("ascii", "replace").upper(), args[1] == b"1"
        if letter == FF_NO_FLAG:
            return b"$OK"
        if letter not in FF_FLAGS or (letter == "B" and not self.button) or (letter == "P" and not self.pp_build):
            return b"$NK"
        bit, disabled_bit = FF_FLAGS[letter]
        if disabled_bit == on:  # bit set means disabled: clear it when enabling
            self.flags &= ~bit
        else:
            self.flags |= bit
        if letter == "L" and not on:
            self.locked = False  # `IsBootLocked` reads the setting first: the wait at start ends at once
        if letter == "P" and not on and self.start_fault == STATE_PP_SHORTED and self.loop_state is not None:
            self.loop_state = self.start_fault = None  # the detection off ends the loop, at once
            self.loop_ended = True
        return b"$OK"

    # ---- rewriting the simulator's replies -------------------------------
    def rewrite_gg(self, body: bytes) -> bytes:
        """`$OK <mA> <mV> ...`: report the voltage given with `$SV`."""
        parts = body.split(b" ")
        if parts[0] == b"$OK" and len(parts) >= 3:
            if self.voltage_mv is not None:
                parts[2] = b"%d" % self.voltage_mv
            if self.loop_state is not None or self.plug_fault is not None or self.state == STATE_OVER_TEMPERATURE:
                parts[1] = b"0"  # relay open
            return b" ".join(parts)
        return body

    def rewrite_gv(self, body: bytes) -> bytes:
        """`$OK <firmware> <rapi>`: the firmware version given to the relay, if any."""
        parts = body.split(b" ")
        if self.version and parts[0] == b"$OK" and len(parts) >= 3:
            parts[1] = self.version
            return b" ".join(parts)
        return body

    def rewrite_gc(self, body: bytes) -> bytes:
        """`$OK <min> <hw max> <pilot> <max>`: the fourth field is the controller's configured maximum (EEPROM,
        changed only by `$SC n M`, `rapi_proc.cpp` `$GC`). The simulator reports its last `$SC` instead (volatile
        or not, and the relay's own heartbeat fallback), so Nova would read each decrease as a lower controller
        maximum and never raise the current again. Report `max_amps` (32 unless changed). The second field is the
        hardware maximum (24 at level 1). While hot, or once the relay models the current, the third field is its
        current applied."""
        parts = body.split(b" ")
        if len(parts) == 5 and parts[0] == b"$OK":
            parts[2] = b"%d" % self.level_cap
            if self.hot or self.modelled:
                parts[3] = b"%d" % self.applied
            parts[4] = b"%d" % self.max_amps
            return b" ".join(parts)
        return body

    def rewrite_gu(self, body: bytes) -> bytes:
        """`$OK <Ws> <total Wh>` on a real controller (`rapi_proc.cpp` `$GU`); the simulator answers `$OK <Wh> <Ws>`
        (its session energy, then the same in watt-seconds), so Nova's session energy would read 0 Wh. A reply whose
        second field is exactly 3600 times its first is the simulator's: swap it to the controller's order (the
        session's Wh stands in for the lifetime total, which the simulator does not have). After a `$FC` the total
        counts from what it was then (from 0 again once the simulator starts a new session)."""
        parts = body.split(b" ")
        if len(parts) == 3 and parts[0] == b"$OK" and parts[1].isdigit() and parts[2].isdigit():
            wh, ws = int(parts[1]), int(parts[2])
            if wh > 0 and ws == wh * 3600:
                parts = [b"$OK", b"%d" % ws, b"%d" % wh]
            total = int(parts[2])
            self.wh_seen = total
            if self.wh_base is None:
                self.wh_base = total
            elif total < self.wh_base:
                self.wh_base = 0
            parts[2] = b"%d" % (total - self.wh_base)
            return b" ".join(parts)
        return body

    def _with_lock_vflag(self, field: bytes) -> bytes:
        try:
            v = int(field, 16)
        except ValueError:
            return field
        return b"%04x" % (v | VFLAG_BOOT_LOCK if self.lock_flag else v)

    def _shown_vflags(self, field: bytes) -> bytes:
        try:
            flags = int(field, 16)
            if self.loop_state is not None and not self.hard_fault:  # a failed start: the pilot is not read
                field = b"%04x" % (flags & ~VFLAG_EV_CONNECTED)
            elif self.hard_fault or self.state == STATE_OVER_TEMPERATURE:
                field = b"%04x" % (flags | VFLAG_HARD_FAULT)
        except ValueError:
            pass
        return self._with_lock_vflag(field)

    def _observe(self, field: bytes) -> bytes:
        """Note the simulator's state, reading the PP pin when a vehicle gets connected. Returns the state field to
        report."""
        try:
            new = int(field, 16)
        except ValueError:
            return field
        plug_in = new in (2, 3) and self.evse_state not in (2, 3)
        self.evse_state = new
        if new == 1:
            self.plug_fault = self.cable_amps = None
        elif plug_in and self.pp_enabled and self.loop_state is None:
            before = self.applied
            self.plug_fault = {0: STATE_PP_SHORTED, None: STATE_PP_MISSING}.get(self.cable)
            self.cable_amps = self.cable or None
            if self.cable_amps and self.cable_amps < before:
                self.commanded = max(MIN_AMPS, self.cable_amps)
                self.modelled = self.sc_due = True
        return field if self.state == new else b"%02x" % self.state

    def rewrite_gs(self, body: bytes) -> bytes:
        """`$OK <state> <elapsed> <pilot> <vflags>`: report the boot lock in the vflags (0x4000)."""
        parts = body.split(b" ")
        if parts[0] == b"$OK" and len(parts) == 5:
            parts[1] = self._observe(parts[1])
            self.pilot_state, self.vflags = parts[3], parts[4]
            parts[4] = self._shown_vflags(parts[4])
            return b" ".join(parts)
        return body

    def rewrite_at(self, body: bytes) -> bytes:
        """`$AT <state> <pilot> <amps> <vflags>` (async): same; while hot, the amps are the lowered current."""
        parts = body.split(b" ")
        if parts[0] == b"$AT" and len(parts) == 5:
            parts[1] = self._observe(parts[1])
            self.pilot_state, self.vflags = parts[2], parts[4]
            if self.hot or self.modelled:
                parts[3] = b"%d" % self.applied
            parts[4] = self._shown_vflags(parts[4])
            return b" ".join(parts)
        return body

    def rewrite_ge(self, body: bytes) -> bytes:
        """`$OK <amps> <flags>`: the flags word is the relay's (the simulator reports error flags there)."""
        parts = body.split(b" ")
        if parts[0] == b"$OK" and len(parts) >= 2:
            amps = b"%d" % self.applied if self.hot or self.modelled else parts[1]
            return b"$OK " + amps + b" %04x" % self.flags
        return body

    def rewrite_gp(self, body: bytes) -> bytes:
        """`$OK <ds3231> <mcp9808> <tmp007>`: while hot, the two ambient sensors read the hot temperature."""
        parts = body.split(b" ")
        if (self.hot or self.overheat) and parts[0] == b"$OK" and len(parts) >= 3:
            parts[1] = parts[2] = b"%d" % (PANIC_TEMPERATURE if self.overheat else HOT_LEVELS[self.hot][1])
            return b" ".join(parts)
        return body

    def rewrite_gf(self, body: bytes) -> bytes:
        """The controller prints its three fault counts in hexadecimal (`rapi_proc.cpp` `$GF`, `%x %x %x`); the
        simulator prints decimal."""
        parts = body.split(b" ")
        if len(parts) == 4 and parts[0] == b"$OK" and all(p.isdigit() for p in parts[1:]):
            counts = [int(p) for p in parts[1:]] if self.faults is None else self.faults
            return b"$OK " + b" ".join(b"%x" % n for n in counts)
        return body
