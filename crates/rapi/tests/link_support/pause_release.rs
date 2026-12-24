//! The boot lock release under a pause, as the delivered bytes allow it (change
//! `m2-session-limits`, design D4b): what the controller said, never what the link concluded.
use rapi::{typed, ReplyKind};

#[derive(Clone, Copy, Debug, Default)]
pub struct PauseRelease {
    /// A `$FS` was answered `$OK` since the controller's last known boot.
    slept: bool,
    /// The last `$GS` answered since the last `$FS`/`$FE` reply shows 0xFE with the lock, and no
    /// `$AT` showed anything else since.
    asleep_locked: bool,
    /// The last capacity read, unless a `$SC` got no answer since.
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
        self.asleep_locked &= state == 0xFE && vflags & 0x4000 != 0;
        self.capacity_a = Some(capacity_a);
    }

    pub fn frame_sent(&mut self, body: &str) {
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
                self.asleep_locked = false;
            }
            ["GS"] if ok => {
                if let Ok(status) = typed::status(data) {
                    self.asleep_locked = status.state == 0xFE && status.vflags & 0x4000 != 0;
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
            ["SC", ..] => {
                if let Ok(a) = data.parse() {
                    self.capacity_a = Some(a);
                }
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
    pub fn check(&self, cap_a: u8) {
        assert!(self.slept, "SB under a pause without a $FS: {self:?}");
        assert!(self.asleep_locked, "SB under a pause, not asleep: {self:?}");
        assert!(!self.pulse_missed, "SB before the clear: {self:?}");
        assert!(
            self.capacity_a.is_some_and(|a| a <= cap_a),
            "SB under a pause capped at {cap_a} A: {self:?}"
        );
    }
}
