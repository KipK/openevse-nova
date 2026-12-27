//! The boot lock release under a pause, as the delivered bytes allow it (change
//! `m2-session-limits`, design D4b): what the controller said, never what the link concluded.
use rapi::{typed, ReplyKind};
// For the unit tests of `rapi`, a `no_std` crate.
use std::vec::Vec;

#[derive(Clone, Copy, Debug, Default)]
pub struct PauseRelease {
    /// A `$FS` was answered `$OK` since the controller's last known boot.
    slept: bool,
    /// The last `$FS` or `$FE` of the link is a `$FS`, answered or not.
    sleep_asked: bool,
    /// When the last `$GS` answered since the last `$FS`/`$FE` reply was sent, if it shows 0xFE with
    /// the lock and without the delay timer, no `$AT` showed anything else since, and no console
    /// frame was sent since.
    asleep_locked_ms: Option<u64>,
    /// When the last frame was sent.
    sent_ms: u64,
    /// The last capacity read or set in this boot, unless a `$SC` got no answer since. A `$GS` in
    /// 0x00 with the lock after a `$FS` may be another boot.
    capacity_a: Option<u8>,
    /// The last frame is a `$SC` with no answer yet.
    current_asked: bool,
    /// A pulse was missed and not cleared since.
    pulse_missed: bool,
}

impl PauseRelease {
    pub fn state_event(&mut self, state: u8, vflags: u16, capacity_a: u8) {
        if state == 0x00 && vflags & 0x4000 != 0 {
            // `Init()`: another boot.
            self.slept = false;
        }
        if !releasable(state, vflags) {
            self.asleep_locked_ms = None;
        }
        self.capacity_a = Some(capacity_a);
    }

    pub fn frame_sent(&mut self, body: &str, now_ms: u64, console: bool) {
        self.sent_ms = now_ms;
        if console {
            self.asleep_locked_ms = None;
        } else if matches!(body, "FS" | "FE") {
            self.sleep_asked = body == "FS";
        }
        if self.current_asked {
            self.capacity_a = None;
        }
        self.current_asked = body.starts_with("SC ");
    }

    /// The answer in time to the last frame, `body`.
    pub fn reply(&mut self, body: &str, kind: ReplyKind, data: &str) {
        self.current_asked = false;
        let ok = kind == ReplyKind::Ok;
        let tokens: Vec<&str> = body.split(' ').collect();
        match tokens[..] {
            ["FS" | "FE"] => {
                self.slept = ok && body == "FS";
                self.asleep_locked_ms = None;
            }
            ["GS"] if ok => {
                if let Ok(status) = typed::status(data) {
                    self.asleep_locked_ms =
                        releasable(status.state, status.vflags).then_some(self.sent_ms);
                    if self.sleep_asked && status.state == 0x00 && status.vflags & 0x4000 != 0 {
                        self.capacity_a = None;
                    }
                }
            }
            ["GC"] if ok => {
                if let Ok(range) = typed::current_range(data) {
                    self.capacity_a = Some(range.current_a);
                }
            }
            ["GE"] if ok => {
                if let Ok(settings) = typed::settings(data) {
                    self.capacity_a = Some(settings.current_a);
                }
            }
            ["SC", asked_a, ..] => {
                // The first field, whatever follows. The controller always prints the current in
                // force, on `$OK` and `$NK` (`open_evse` `rapi_proc.cpp:503-533`): without a readable
                // one, `$OK` means that `asked_a` is set, and `$NK` proves nothing.
                let printed = data.split(' ').next().and_then(|a| a.parse().ok());
                let set = printed.or(asked_a.parse().ok().filter(|_| ok));
                self.capacity_a = set.or(self.capacity_a);
            }
            ["GY"] if ok => {
                if let Ok(heartbeat) = typed::heartbeat(data) {
                    self.pulse_missed = heartbeat.trigger == 2;
                }
            }
            ["SY"] if !ok => self.pulse_missed = true,
            ["SY", _, _] => self.pulse_missed = false,
            _ => {}
        }
    }

    /// A `$SB` is taken under a pause whose cap is `cap_a`.
    pub fn check(&self, now_ms: u64, cap_a: u8) {
        assert!(self.slept, "SB under a pause without a $FS: {self:?}");
        assert!(
            self.asleep_locked_ms.is_some_and(|at| now_ms <= at + 1000),
            "SB under a pause at {now_ms}, not read asleep in the last second: {self:?}"
        );
        assert!(!self.pulse_missed, "SB before the clear: {self:?}");
        assert!(
            self.capacity_a.is_some_and(|a| a <= cap_a),
            "SB under a pause capped at {cap_a} A: {self:?}"
        );
    }
}

/// 0xFE, `ECVF_BOOT_LOCK` set, `ECVF_TIMER_ON` clear.
fn releasable(state: u8, vflags: u16) -> bool {
    state == 0xFE && vflags & 0x5000 == 0x4000
}
