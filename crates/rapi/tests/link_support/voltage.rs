//! An independent model of the voltage check (change `m2-grid-voltage`, design D3), kept
//! by the harness from the frames, the replies and the events it sees, when a test sets
//! [`super::Harness::voltage_model`]. It predicts every lost reboot the `$GG` voltage must
//! report and checks every synced `$SV` against the spec rules, so it is only meaningful
//! where the voltage check is the only lost-reboot detector (boot lock disabled, no state
//! 0x03): any other lost-reboot event fails it.
use rapi::link::LinkEvent;
use rapi::ReplyKind;

/// Known controller boot defaults; a `$SV` never carries one.
pub const CONTROLLER_DEFAULTS_MV: [u32; 3] = [120_000, 230_000, 240_000];

/// The value on the wire for an effective voltage.
pub fn sent_value(mv: u32) -> u32 {
    if CONTROLLER_DEFAULTS_MV.contains(&mv) {
        mv - 1
    } else {
        mv
    }
}

#[derive(Clone, Debug, Default)]
pub struct Model {
    /// The check is on in this controller boot (resync `$SV` accepted, no rejection, fewer
    /// than 3 synced `$SV` unanswered in a row, breaker not tripped).
    armed: bool,
    reference: Option<u32>,
    unresolved: Option<u32>,
    unanswered: u8,
    /// The `$SV` in flight: (value, sent while synced).
    pending_sv: Option<(u32, bool)>,
    /// The last reply was a `$GG` that matched while armed.
    window: bool,
    /// A lost reboot the link must report before its next frame.
    expect_detection: bool,
    last_hit_ms: Option<u64>,
    pub tripped: bool,
    /// Lost reboots predicted (and reported).
    pub detections: u32,
    /// Synced `$SV` frames seen.
    pub synced_svs: u32,
}

impl Model {
    /// A link frame `body` was taken; `synced`: the link was up; `input_mv`: the effective
    /// voltage handed to the link.
    pub fn frame_sent(&mut self, body: &str, synced: bool, input_mv: u32) {
        assert!(
            !self.expect_detection,
            "{body} sent while a lost reboot is due"
        );
        self.close_pending_sv();
        let window = core::mem::take(&mut self.window);
        let Some(value) = body.strip_prefix("SV ") else {
            return;
        };
        let mv: u32 = value.parse().expect("SV value");
        if synced {
            self.synced_svs += 1;
            assert!(self.armed, "{body} while the voltage check is off");
            assert!(window, "{body} not right after a matching GG reply");
            match self.unresolved {
                Some(u) => assert_eq!(mv, u, "unanswered SV {u} not re-sent first"),
                None => {
                    let reference = self.reference.expect("a reference");
                    assert_eq!(mv, sent_value(input_mv), "{body} for input {input_mv}");
                    assert!(
                        input_mv.abs_diff(reference) >= 1000,
                        "{body}: input {input_mv} within 1000 mV of {reference}"
                    );
                }
            }
        } else {
            assert_eq!(
                mv,
                sent_value(input_mv),
                "resync {body} for input {input_mv}"
            );
        }
        self.pending_sv = Some((mv, synced));
    }

    /// A console frame was taken: an `$SV` before it ended without a final answer.
    pub fn console_frame_sent(&mut self) {
        self.close_pending_sv();
        self.window = false;
    }

    /// A reply with the sequence id of the last link frame `body`, within its timeout.
    /// `gg_from_nova`: ground truth of the controller for the last `$GG` it answered.
    pub fn reply(
        &mut self,
        body: &str,
        kind: ReplyKind,
        data: &str,
        now_ms: u64,
        gg_from_nova: Option<bool>,
    ) {
        if let Some((mv, synced)) = self.pending_sv.take() {
            self.unanswered = 0;
            match (kind, synced) {
                (ReplyKind::Ok, false) => {
                    self.armed = !self.tripped;
                    self.reference = Some(mv);
                    self.unresolved = None;
                }
                (ReplyKind::Ok, true) if self.armed => {
                    self.reference = Some(mv);
                    self.unresolved = None;
                }
                (ReplyKind::Ok, true) => {}
                (ReplyKind::Nk, _) => self.armed = false,
            }
            return;
        }
        if body != "GG" || kind != ReplyKind::Ok || !self.armed {
            return;
        }
        let Some(mv) = data
            .split(' ')
            .nth(1)
            .and_then(|v| v.parse::<i64>().ok())
            .and_then(|v| u32::try_from(v).ok())
        else {
            return;
        };
        if Some(mv) == self.reference || Some(mv) == self.unresolved {
            // Ground truth: a controller back at its default never shows a reference (L6).
            assert_ne!(
                gg_from_nova,
                Some(false),
                "GG {mv} from a reverted controller matches the check"
            );
            self.window = true;
            return;
        }
        // Ground truth: a controller holding a value Nova sent never reaches here (the
        // references are values Nova sent, and the unresolved one too).
        assert_ne!(
            gg_from_nova,
            Some(true),
            "GG {mv} from a value Nova sent does not match {:?}/{:?}",
            self.reference,
            self.unresolved
        );
        self.expect_detection = true;
        self.detections += 1;
        match self.last_hit_ms {
            Some(prev) if now_ms.saturating_sub(prev) <= 60_000 => self.tripped = true,
            _ => self.last_hit_ms = Some(now_ms),
        }
    }

    /// A `$NK` without sequence id closed the frame in flight.
    pub fn bare_nak(&mut self) {
        self.close_pending_sv();
    }

    /// A link event, drained. `gg_from_nova`: ground truth of the last `$GG` answered;
    /// `disabled`: the link's `voltage_check_disabled`.
    pub fn event(&mut self, event: &LinkEvent, gg_from_nova: Option<bool>, disabled: bool) {
        match event {
            LinkEvent::ControllerRebooted { lost_notice } => {
                if *lost_notice {
                    assert!(
                        self.expect_detection,
                        "lost reboot reported, none predicted"
                    );
                    // Spec "Random voltage sequences": never while the controller kept a
                    // value Nova sent.
                    assert_eq!(gg_from_nova, Some(false), "false lost reboot");
                    self.expect_detection = false;
                }
                assert_eq!(disabled, self.tripped, "loop breaker state");
                self.reset();
            }
            // The resync that follows sets the voltage again.
            LinkEvent::Down | LinkEvent::InstallerResync => self.reset(),
            _ => {}
        }
    }

    /// End of a test: nothing predicted is left unreported.
    pub fn finish(&self) {
        assert!(
            !self.expect_detection,
            "a predicted lost reboot was not reported"
        );
    }

    /// Liveness after a healthy line long enough for a re-send: while the check is on, no
    /// `$SV` is left unresolved and the effective voltage is within 1000 mV of the reference.
    pub fn assert_settled(&self, input_mv: u32) {
        if !self.armed {
            return;
        }
        assert_eq!(self.unresolved, None, "an unanswered SV is still pending");
        let reference = self.reference.expect("a reference while armed");
        assert!(
            input_mv.abs_diff(reference) < 1000,
            "input {input_mv} still {} mV from the reference {reference}",
            input_mv.abs_diff(reference)
        );
    }

    /// Nova restarts: a new link, the breaker included.
    pub fn restart(&mut self) {
        *self = Model::default();
    }

    fn reset(&mut self) {
        self.armed = false;
        self.reference = None;
        self.unresolved = None;
        self.unanswered = 0;
        self.pending_sv = None;
        self.window = false;
    }

    /// The `$SV` in flight got no final answer (timeout, bare `$NK`, unusable reply).
    fn close_pending_sv(&mut self) {
        let Some((mv, synced)) = self.pending_sv.take() else {
            return;
        };
        if synced && self.armed {
            self.unanswered += 1;
            if self.unanswered >= 3 {
                self.armed = false;
            } else {
                self.unresolved = Some(mv);
            }
        }
    }
}
