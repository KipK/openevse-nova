//! The reset from the button of the board (change `m4-physical-recovery`, task 3.1, design D3), L1.
//! The real `Charger` in front of the fake controller, `Slots` and `ConfigManager`; [`Unit`] plays both
//! cores around `BoardReset` as `button.rs` and `control.rs` do. The rules that no real chain reaches
//! are on readings made by hand ([`Judged`]). What holds the command path is in `queue/installer.rs`
//! and `controller.rs`.
use api::reset::board::{BoardReset, Reading, Refusal, Turn, SETTLE_EVERY_MS};
use api::reset::restart_waits_for_reset;
use evse_core::board_button::{BoardButton, Gesture, ResetGesture};
use evse_core::charger::Rejected;
use proptest::prelude::*;
use rapi::link::{Health, Observed, Snapshot as LinkSnapshot};

use super::*;
use crate::charger_support;

/// The gesture itself, from the only thing that makes one: 12 s down, then 3 s.
pub fn gesture() -> ResetGesture {
    let mut button = BoardButton::new();
    let mut now_ms = 0;
    for (ms, pressed) in [(100, false), (12_000, true), (1_000, false), (3_000, true)] {
        for _ in 0..ms / 20 {
            assert_eq!(button.sample(now_ms, pressed), None);
            now_ms += 20;
        }
    }
    for _ in 0..10 {
        if let Some(Gesture::FactoryReset(gesture)) = button.sample(now_ms, false) {
            return gesture;
        }
        now_ms += 20;
    }
    panic!("no reset gesture");
}

/// How old a polled reading may be, as `control.rs` gives it.
const MAX_AGE_MS: u64 = 15_000;

/// The status requests as core 1 serves them (`control.rs`, `status_request` and `note_status`).
#[derive(Default)]
struct Requests {
    asked: u32,
    served: u32,
    pending: Option<(u32, u64)>,
    answered: u32,
}

impl Requests {
    fn turn(&mut self, h: &mut ChargerHarness) {
        if self.served != self.asked {
            self.served = self.asked;
            self.pending = Some((self.asked, h.ch.link().status_sends()));
            h.ch.request_status_now(h.now);
        }
        self.note(h);
    }

    fn note(&mut self, h: &ChargerHarness) {
        let reply_to = h.ch.link().snapshot().status_reply_to;
        if let Some((request, sends)) = self.pending {
            if reply_to.is_some_and(|n| n > sends) {
                self.answered = request;
                self.pending = None;
            }
        }
    }
}

struct Unit<'s> {
    h: ChargerHarness,
    slots: &'s Slots,
    requests: Requests,
}

type Verdict = Result<(), Refusal>;

impl<'s> Unit<'s> {
    /// Idle for a minute in mode Normal, nothing plugged in: state A.
    fn idle(slots: &'s Slots) -> Unit<'s> {
        let mut ctl = FakeController::idle_v9();
        ctl.at_events = true;
        ctl.ev_flag = true;
        let mut h = ChargerHarness::started(ctl, 16_000);
        h.advance(60_000);
        assert_eq!(h.ctl.state, 0x01);
        Unit::on(h, slots)
    }

    fn on(h: ChargerHarness, slots: &'s Slots) -> Unit<'s> {
        Unit {
            h,
            slots,
            requests: Requests::default(),
        }
    }

    /// Both cores for `ms`.
    fn advance(&mut self, ms: u64) {
        let end = self.h.now + ms;
        while self.h.now < end {
            self.requests.turn(&mut self.h);
            self.h.pump();
            self.requests.note(&self.h);
            self.h.advance(10.min(end - self.h.now));
        }
        self.requests.note(&self.h);
    }

    fn begin(&mut self) -> Result<(BoardReset<'s>, QueuedCommand), Refusal> {
        let link = self.h.ch.link();
        let reading = Reading {
            link: link.snapshot(),
            health: link.health(),
            max_age_ms: MAX_AGE_MS,
            answered: self.requests.answered,
        };
        BoardReset::begin(gesture(), true, reading, self.h.now, self.slots)
    }

    /// `begin`, and Off applied by the charger loop.
    fn begun(&mut self) -> BoardReset<'s> {
        let (flow, queued) = self.begin().expect("unplugged and at rest");
        assert_eq!(self.slots.latch(), Latch::Pausing);
        assert_eq!(queued.command, Command::SetMode(Mode::Off));
        let h = &mut self.h;
        assert!(self.slots.run(&queued, h.now, |cmd| {
            h.mode_off = true;
            h.ch.command(h.now, cmd)
        }));
        flow
    }

    fn settle(&mut self, flow: BoardReset<'s>) -> Result<Turn<'s>, Refusal> {
        let link = self.h.ch.link();
        let reading = Reading {
            link: link.snapshot(),
            health: link.health(),
            max_age_ms: MAX_AGE_MS,
            answered: self.requests.answered,
        };
        let asked = &mut self.requests.asked;
        flow.settle(&snapshot(&self.h), reading, self.h.now, || {
            *asked += 1;
            *asked
        })
    }

    /// To the verdict, as the `button` task runs it; the erase order is dropped at once.
    fn run(&mut self, mut flow: BoardReset<'s>) -> Verdict {
        for _ in 0..60 {
            self.advance(SETTLE_EVERY_MS);
            match self.settle(flow)? {
                Turn::Wait(next) => flow = next,
                Turn::Accepted(_order) => return Ok(()),
            }
        }
        panic!("no verdict in 15 s");
    }

    /// Nothing is erased, users act again, and an Off that was applied stays.
    fn assert_refused(&mut self, mode: Mode) {
        assert_eq!(self.slots.latch(), Latch::Open);
        assert_eq!(self.slots.free_count(), SLOTS);
        assert_eq!(self.h.ch.state(self.h.now).settings.mode, mode);
        let limit = Command::SetPermanentLimit { limit_ma: 10_000 };
        let path = "/api/v1/commands/permanent-limit";
        let ex = user_command(self.slots, &mut self.h, path, limit, "limit_after_refusal");
        assert_eq!(ex.status, 200);
        // No later action.
        self.advance(60_000);
        assert_eq!(self.slots.latch(), Latch::Open);
        assert_eq!(self.h.ch.state(self.h.now).settings.mode, mode);
    }

    /// The controller reports what it is now.
    fn report(&mut self) {
        let at = self.h.ctl.at_line();
        self.h.inject(&at);
    }

    /// A vehicle comes, whether the controller sleeps or not.
    fn plug_in(&mut self) {
        self.h.ctl.awake_state = 0x02;
        if self.h.ctl.state == 0x01 {
            self.h.ctl.state = 0x02;
        }
        self.report();
    }
}

// ---- the whole reset ---------------------------------------------------------------------------

/// A claimed unit, unplugged, in state A or already Off and asleep: Off, `$FS` if it was awake, then the
/// proof and the erase of everything. No `$FE`, no session, no PIN.
#[test]
fn scenario_forgotten_password() {
    for already_off in [false, true] {
        let slots = Slots::new();
        let mut unit = Unit::idle(&slots);
        if already_off {
            unit.h.command(Command::SetMode(Mode::Off)).unwrap();
            unit.h.advance(30_000);
            assert_eq!(unit.h.ctl.state, 0xFE);
        }
        let from = unit.h.sent.len();
        let started = unit.h.now;
        let flow = unit.begun();
        assert_eq!(unit.run(flow), Ok(()), "already off: {already_off}");
        assert!(unit.h.now - started <= 1_500, "at {}", unit.h.now - started);
        assert_eq!(unit.h.ctl.state, 0xFE);
        assert!(slots.erase_ordered());

        let mut rig = Rig::new();
        for _ in 0..50 {
            rig.run_flash_writer(&slots, unit.h.now);
            let resume = slots.submit(Command::Resume, unit.h.now);
            assert!(resume.is_none(), "latched to the restart");
            unit.h.advance(500);
        }
        assert!(rig.config.reset_complete());
        assert_eq!(unit.h.count(from, "FE"), 0);
    }
}

/// Power fails after each step of the erase, the one after the installer record included: the gesture
/// on the restarted unit starts again, and this time completes. The same with the credentials lost,
/// and then the unit stays in "recovery required" until nothing is left.
#[test]
fn a_reset_cut_after_any_step_is_completed_by_a_new_gesture() {
    for lost in [false, true] {
        cut_after_every_step(lost);
    }
}

fn cut_after_every_step(lost: bool) {
    let mut steps = 0;
    loop {
        let installer = encode(&Record::Installer(validate_installer(32_000, 1).unwrap())).unwrap();
        let credentials = Rig::new().config.credentials().unwrap().clone();
        let mut credentials = encode(&Record::Credentials(credentials)).unwrap().to_vec();
        if lost {
            credentials[0] ^= 0xFF;
        }
        let mut flash = std::collections::BTreeMap::from([
            (RecordKey::Installer as u8, installer.to_vec()),
            (RecordKey::Credentials as u8, credentials),
        ]);
        let reset = |flash: &mut std::collections::BTreeMap<u8, Vec<u8>>, steps: usize| {
            let stored: Vec<_> = [
                RecordKey::User,
                RecordKey::Installer,
                RecordKey::Credentials,
            ]
            .into_iter()
            .filter_map(|key| Some((key, flash.get(&(key as u8))?.as_slice())))
            .collect();
            let mut config = ConfigManager::load(&stored, [1, 2, 3]);
            let slots = Slots::new();
            let mut unit = Unit::idle(&slots);
            let expected = match (flash.is_empty(), lost) {
                (true, _) => PinStatus::Unclaimed,
                (false, true) => PinStatus::RecoveryRequired,
                (false, false) => PinStatus::Claimed,
            };
            assert_eq!(config.pin_status(), expected, "cut after {steps} steps");
            let (flow, queued) = unit.begin().expect("the gesture is taken");
            assert!(slots.run(&queued, unit.h.now, |cmd| apply(&mut unit.h, cmd)));
            assert_eq!(unit.run(flow), Ok(()));
            config.factory_reset(unit.h.now);
            let mut done = 0;
            while !config.reset_complete() && done < steps {
                let Some(Step::Run(op)) = config.poll_write(unit.h.now) else {
                    panic!("a step of the reset")
                };
                match &op {
                    config::Op::Write { key, bytes } => {
                        flash.insert(*key as u8, bytes.to_vec());
                    }
                    config::Op::Erase { key } => {
                        flash.remove(&(*key as u8));
                    }
                }
                config.done(unit.h.now, op.key(), OpResult::unlatched(true));
                done += 1;
            }
            config.reset_complete()
        };
        let complete = reset(&mut flash, steps);
        assert!(reset(&mut flash, usize::MAX), "cut after {steps} steps");
        assert!(flash.is_empty(), "cut after {steps} steps: {flash:?}");
        if complete {
            break;
        }
        steps += 1;
    }
    assert!(steps > 5, "{steps} steps");
}

/// Nova restarts alone, after a cut in Off or a reset that ended there: the controller sleeps, and no
/// `$FS` went out in this run. The gesture still gets its proof.
#[test]
fn a_controller_found_asleep_is_reset_too() {
    let mut ctl = FakeController::idle_v9();
    ctl.at_events = true;
    ctl.ev_flag = true;
    ctl.state = 0xFE;
    let mut h = ChargerHarness::started(ctl, 16_000);
    h.advance(1_000);
    assert_eq!(h.ctl.state, 0xFE);
    let slots = Slots::new();
    let mut unit = Unit::on(h, &slots);
    let flow = unit.begun();
    assert_eq!(unit.run(flow), Ok(()));
    assert_eq!(slots.latch(), Latch::Erasing);
}

/// A board on a desk: nothing ever answered.
fn no_controller(slots: &Slots) -> Unit<'_> {
    let mut ctl = FakeController::idle_v9();
    ctl.mute = true;
    let mut h = ChargerHarness::new(
        charger_support::config(),
        charger_support::normal(16_000),
        ctl,
    );
    h.start();
    Unit::on(h, slots)
}

/// Refused while Nova still looks for a controller, taken once the link is down.
#[test]
fn scenario_board_without_a_controller() {
    let slots = Slots::new();
    let mut unit = no_controller(&slots);
    assert_eq!(unit.h.health(), Health::Syncing);
    assert_eq!(unit.begin().unwrap_err(), Refusal::LinkNotUp);
    unit.h.advance_until(10_000, |h| h.health() == Health::Down);
    let flow = unit.begun();
    assert_eq!(unit.run(flow), Ok(()));
    assert!(slots.erase_ordered());
}

/// A controller that speaks before the erase is judged like any other. First with one line, and the
/// link still down; then with its answers, which show a vehicle.
#[test]
fn scenario_a_controller_appears() {
    for (answers, refusal) in [
        (false, Refusal::LinkNotUp),
        (true, Refusal::NotUnpluggedAtRest),
    ] {
        let slots = Slots::new();
        let mut unit = no_controller(&slots);
        unit.h.advance_until(10_000, |h| h.health() == Health::Down);
        let mut flow = unit.begun();
        flow = match unit.settle(flow) {
            Ok(Turn::Wait(flow)) => flow,
            other => panic!("{other:?}"),
        };
        if answers {
            unit.h.ctl.mute = false;
            unit.h.ctl.awake_state = 0x02;
            unit.h.ctl.state = 0x02;
            unit.h.advance_until(8_000, |h| h.health() == Health::Up);
        } else {
            unit.h.inject(b"$NK^21\r");
            assert_eq!(unit.h.health(), Health::Down);
        }
        assert_eq!(
            unit.settle(flow).unwrap_err(),
            refusal,
            "answers: {answers}"
        );
        unit.h.ctl.mute = false;
        unit.assert_refused(Mode::Off);
    }
}

// ---- refused at the gesture ----------------------------------------------------------------------

/// Whatever is not an unplugged charger at rest, by a current reading, on a link that is up: no Off,
/// and nothing later.
#[test]
fn scenario_a_vehicle_or_an_unknown_state() {
    type SetUp = fn(&mut Unit);
    let cases: [(&str, Refusal, SetUp); 7] = [
        ("vehicle", Refusal::NotUnpluggedAtRest, |u| u.plug_in()),
        ("asleep with a vehicle", Refusal::NotUnpluggedAtRest, |u| {
            u.h.command(Command::Pause).unwrap();
            u.h.advance(5_000);
            u.plug_in();
            assert_eq!(u.h.ctl.state, 0xFE);
        }),
        ("closed relay", Refusal::NotUnpluggedAtRest, |u| {
            u.h.ctl.extra_vflags = 0x0040;
            u.report();
        }),
        ("0xFE over a hard fault", Refusal::NotUnpluggedAtRest, |u| {
            u.h.command(Command::Pause).unwrap();
            u.h.advance(5_000);
            u.h.ctl.extra_vflags = 0x0002;
            u.report();
            assert_eq!(u.h.ctl.state, 0xFE);
        }),
        ("fault", Refusal::NotUnpluggedAtRest, |u| {
            u.h.ctl.state = 0x08;
            u.report();
        }),
        ("link down", Refusal::LinkNotUp, |u| {
            u.h.ctl.mute = true;
            u.h.advance_until(60_000, |h| h.health() == Health::Down);
        }),
        ("stale reading", Refusal::NotUnpluggedAtRest, |u| {
            u.h.now += MAX_AGE_MS + 1;
        }),
    ];
    for (name, refusal, set_up) in cases {
        let slots = Slots::new();
        let mut unit = Unit::idle(&slots);
        set_up(&mut unit);
        assert_eq!(unit.begin().unwrap_err(), refusal, "{name}");
        assert_eq!(slots.latch(), Latch::Open, "{name}");
        assert_eq!(slots.free_count(), SLOTS, "{name}: Off not queued");
        assert_eq!(
            unit.h.ch.state(unit.h.now).settings.mode,
            Mode::Normal,
            "{name}"
        );
    }
}

/// Read-only storage, or settings not loaded.
#[test]
fn a_unit_that_cannot_erase_refuses() {
    let slots = Slots::new();
    let unit = Unit::idle(&slots);
    let link = unit.h.ch.link();
    let reading = Reading {
        link: link.snapshot(),
        health: link.health(),
        max_age_ms: MAX_AGE_MS,
        answered: 0,
    };
    let refused = BoardReset::begin(gesture(), false, reading, unit.h.now, &slots);
    assert_eq!(refused.unwrap_err(), Refusal::StorageReadOnly);
    assert_eq!(slots.latch(), Latch::Open);
    assert_eq!(slots.free_count(), SLOTS);
}

// ---- the other reset -----------------------------------------------------------------------------

/// Both orders of the two resets. The one over HTTP never gets by without its PIN, and one whose PIN is
/// being checked loses to the board.
#[test]
fn scenario_remote_request_during_confirmation() {
    let slots = Slots::new();
    let mut unit = Unit::idle(&slots);
    let mut rig = Rig::new();
    let now = unit.h.now;
    let no_pin = r#"{"confirm":"factory-reset"}"#;
    let err = rig.begin(&slots, no_pin, now).unwrap_err();
    assert_eq!(err, ApiError::InvalidBody);
    let err = rig.begin_as(&slots, CONFIRMED, None, now).unwrap_err();
    assert_eq!(err, ApiError::Unauthorized);
    assert_eq!(slots.latch(), Latch::Open);

    let http = reset_until_off(&mut rig, &slots, &mut unit.h);
    unit.advance(500);
    assert_eq!(unit.begin().unwrap_err(), Refusal::Busy);
    assert_eq!(slots.latch(), Latch::Pausing, "still the first one's");
    drop(http);
    assert_eq!(slots.latch(), Latch::Open, "and nothing follows");

    let mut http = rig.begin(&slots, CONFIRMED, unit.h.now).unwrap();
    let flow = unit.begun();
    let lost = loop {
        let now = unit.h.now;
        match http.step(&mut rig.auth, &snapshot(&unit.h), now, STEP_ITERATIONS) {
            Ok(Progress::Yield) => {}
            other => break other.unwrap_err(),
        }
    };
    assert_eq!(lost, ApiError::Busy);
    let err = rig.begin(&slots, CONFIRMED, unit.h.now).unwrap_err();
    assert_eq!(err, ApiError::Busy);
    assert_eq!(slots.latch(), Latch::Pausing, "the board's");
    assert_eq!(unit.run(flow), Ok(()));
}

/// A restart: a client's is refused while the charger pauses, one that nobody asked for waits.
#[test]
fn a_restart_during_the_reset_never_cuts_it() {
    let slots = Slots::new();
    let mut unit = Unit::idle(&slots);
    let mut rig = Rig::new();
    let header = rig.header.clone();
    let flow = unit.begun();
    let refused = rig.restart(&slots, Some(&header), unit.h.now);
    assert_eq!(status_body(&refused), BUSY);
    slots.nova_restarts();
    assert!(restart_waits_for_reset(slots.latch(), false, false));
    assert_eq!(unit.run(flow), Ok(()));
    assert!(restart_waits_for_reset(slots.latch(), false, false));
}

// ---- Off -----------------------------------------------------------------------------------------

#[test]
fn off_that_is_not_applied_ends_the_reset() {
    // No room in the channel: the glue drops the flow.
    let slots = Slots::new();
    let mut unit = Unit::idle(&slots);
    let (flow, queued) = unit.begin().unwrap();
    drop(flow);
    assert!(!slots.run(&queued, unit.h.now, |_| unreachable!("dropped")));
    unit.assert_refused(Mode::Normal);

    // The charger loop does not answer: over at the first turn past the deadline, and the command that
    // it takes later is not applied.
    let (mut flow, queued) = unit.begin().unwrap();
    unit.h.advance(queued.deadline_ms - unit.h.now);
    flow = match unit.settle(flow) {
        Ok(Turn::Wait(flow)) => flow,
        other => panic!("{other:?}"),
    };
    unit.h.advance(1);
    assert_eq!(unit.settle(flow).unwrap_err(), Refusal::OffNotApplied);
    assert!(!slots.run(&queued, unit.h.now, |_| unreachable!("late")));
    assert_eq!(unit.requests.asked, 0);
    unit.assert_refused(Mode::Normal);

    // The charger loop answers with a refusal.
    let (flow, queued) = unit.begin().unwrap();
    assert!(
        slots.run(&queued, unit.h.now, |_| Err(Rejected::DurationOutOfRange {
            min_s: 1,
            max_s: 2
        }))
    );
    assert_eq!(unit.settle(flow).unwrap_err(), Refusal::OffNotApplied);
    unit.assert_refused(Mode::Normal);
}

// ---- after Off -----------------------------------------------------------------------------------

/// A vehicle, a hard fault under the sleep, or a lost link after Off: nothing is erased, Off stays, and
/// the commands are accepted again.
#[test]
fn scenario_link_lost_after_off() {
    type Event = fn(&mut Unit);
    let cases: [(&str, Refusal, Event); 4] = [
        ("vehicle after Off", Refusal::NotUnpluggedAtRest, |u| {
            u.plug_in()
        }),
        ("hard fault", Refusal::NotUnpluggedAtRest, |u| {
            u.h.pump();
            assert_eq!(u.h.ctl.state, 0xFE);
            u.h.ctl.extra_vflags = 0x0002;
        }),
        ("relay", Refusal::NotUnpluggedAtRest, |u| {
            u.h.pump();
            u.h.ctl.extra_vflags = 0x0040;
        }),
        ("link lost", Refusal::LinkNotUp, |u| u.h.ctl.mute = true),
    ];
    for (name, refusal, event) in cases {
        let slots = Slots::new();
        let mut unit = Unit::idle(&slots);
        let off_at = unit.h.now;
        let flow = unit.begun();
        event(&mut unit);
        assert_eq!(unit.run(flow), Err(refusal), "{name}");
        let took = unit.h.now - off_at;
        assert!(took <= PAUSE_WAIT_MS + 1_250, "{name}: {took} ms");
        unit.h.ctl.mute = false;
        unit.h.ctl.extra_vflags = 0;
        unit.assert_refused(Mode::Off);
    }
}

/// The plug-in comes first, in the reading that the controller did not send yet: the gesture is taken,
/// and the reading asked for after Off refuses.
#[test]
fn a_vehicle_plugged_in_before_off_and_not_read_yet_is_seen_after_it() {
    let slots = Slots::new();
    let mut unit = Unit::idle(&slots);
    unit.h.ctl.at_events = false;
    unit.h.ctl.awake_state = 0x02;
    unit.h.ctl.state = 0x02;
    let flow = unit.begun();
    assert_eq!(unit.run(flow), Err(Refusal::NotUnpluggedAtRest));
    unit.assert_refused(Mode::Off);
}

/// A `$GS` in flight when the gesture ends is answered after Off, by a controller asleep and unplugged:
/// it was asked before, and never counts. The line is cut after it.
#[test]
fn only_a_reading_requested_before_off() {
    let slots = Slots::new();
    let mut unit = Unit::idle(&slots);
    unit.h.command(Command::SetMode(Mode::Off)).unwrap();
    unit.h.advance(10_000);
    let answer = take_until(&mut unit.h, "GS", 10_000);
    let mut flow = unit.begun();
    // The reply to Off is collected first, so the answer is received after it.
    flow = match unit.settle(flow) {
        Ok(Turn::Wait(flow)) => flow,
        other => panic!("{other:?}"),
    };
    let since = unit.h.now;
    unit.requests.turn(&mut unit.h);
    unit.h.jump(1);
    for chunk in answer {
        unit.h.receive(&chunk);
    }
    unit.requests.note(&unit.h);
    let read = unit.h.ch.link().snapshot().state.unwrap();
    assert!(read.value == 0xFE && read.observed_at_ms > since);
    let confirmed = unit.h.ch.state(unit.h.now).pause_confirmed_at_ms;
    assert!(confirmed.unwrap() > since, "`stopped()` would take it");
    assert_eq!(unit.requests.answered, 0);
    unit.h.ctl.mute = true;
    assert!(unit.run(flow).is_err());
    unit.h.ctl.mute = false;
    unit.assert_refused(Mode::Off);
}

/// A controller that never sleeps, and answers every reading: the reset ends at the deadline.
#[test]
fn no_confirmed_pause_ends_at_the_deadline() {
    let slots = Slots::new();
    let mut unit = Unit::idle(&slots);
    for _ in 0..50 {
        unit.h.ctl.override_next("FS", Override::Nk(""));
    }
    let off_at = unit.h.now;
    let flow = unit.begun();
    assert_eq!(unit.run(flow), Err(Refusal::NotProvenInTime));
    // The reply is seen at the first turn, 250 ms after Off.
    assert_eq!(unit.h.now - off_at, SETTLE_EVERY_MS + PAUSE_WAIT_MS);
    assert!(unit.requests.asked >= 9, "asked every second");
    assert_eq!(unit.requests.answered, unit.requests.asked);
    unit.h.ctl.clear_overrides();
    unit.assert_refused(Mode::Off);
}

// ---- the rules of a turn, on readings made by hand -----------------------------------------------

/// The inputs of one turn after Off.
#[derive(Clone, Debug)]
struct Judged {
    snapshot: Snapshot,
    link: LinkSnapshot,
    health: Health,
    answered: u32,
    now_ms: u64,
}

/// The number of the flow's first request.
const REQUEST: u32 = 7;

/// When the reply to Off was seen, and the inputs of a turn 400 ms later that proves everything, from a
/// real charger.
fn proven() -> (u64, Judged) {
    let slots = Slots::new();
    let mut unit = Unit::idle(&slots);
    let since_ms = unit.h.now;
    let _flow = unit.begun();
    unit.h.advance(300);
    unit.h.ch.request_status_now(unit.h.now);
    unit.h.pump();
    let judged = Judged {
        snapshot: snapshot(&unit.h),
        link: unit.h.ch.link().snapshot().clone(),
        health: unit.h.health(),
        answered: REQUEST,
        now_ms: since_ms + 400,
    };
    assert_eq!(judged.link.state.unwrap().value, 0xFE);
    (since_ms, judged)
}

impl Judged {
    /// The same turn on a board alone.
    fn no_controller(&mut self) {
        self.link = LinkSnapshot::default();
        self.health = Health::Down;
        self.answered = 0;
        self.snapshot.state.link = LinkStatus::Down;
    }

    /// The time and every reading, `ms` later.
    fn later(&mut self, ms: u64) {
        self.now_ms += ms;
        self.snapshot.read_at_ms += ms;
        *self.snapshot.state.pause_confirmed_at_ms.as_mut().unwrap() += ms;
        self.observed(self.link.state.unwrap().observed_at_ms + ms);
    }

    fn observed(&mut self, at_ms: u64) {
        self.link.state.as_mut().unwrap().observed_at_ms = at_ms;
        self.link.vflags.as_mut().unwrap().observed_at_ms = at_ms;
    }

    fn vflags(&mut self, value: u16) {
        self.link.vflags.as_mut().unwrap().value = value;
    }

    fn state(&mut self, value: u8) {
        self.link.state.as_mut().unwrap().value = value;
    }

    /// The turn, by a flow of its own that saw the reply to Off at `since_ms`.
    fn turn(&self, since_ms: u64) -> Result<Judgement, Refusal> {
        let slots = Slots::new();
        let flow = proving(&slots, since_ms);
        self.settle(flow).map(|(outcome, _)| outcome)
    }

    fn settle<'s>(
        &self,
        flow: BoardReset<'s>,
    ) -> Result<(Judgement, Option<BoardReset<'s>>), Refusal> {
        let reading = Reading {
            link: &self.link,
            health: self.health,
            max_age_ms: MAX_AGE_MS,
            answered: self.answered,
        };
        let mut asked = false;
        let turn = flow.settle(&self.snapshot, reading, self.now_ms, || {
            asked = true;
            REQUEST + 1
        })?;
        Ok(match turn {
            Turn::Accepted(_order) => (Judgement::Accepted, None),
            Turn::Wait(flow) if asked => (Judgement::AskedAgain, Some(flow)),
            Turn::Wait(flow) => (Judgement::Waits, Some(flow)),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Judgement {
    Accepted,
    Waits,
    AskedAgain,
}

/// A flow that saw the reply to Off at `since_ms`, and asked for its reading [`REQUEST`] then.
fn proving(slots: &Slots, since_ms: u64) -> BoardReset<'_> {
    let seen = |value| {
        Some(Observed {
            value,
            observed_at_ms: since_ms,
        })
    };
    let link = LinkSnapshot {
        state: seen(1),
        vflags: Some(Observed {
            value: 0,
            observed_at_ms: since_ms,
        }),
        ..LinkSnapshot::default()
    };
    let reading = Reading {
        link: &link,
        health: Health::Up,
        max_age_ms: MAX_AGE_MS,
        answered: 0,
    };
    let (flow, queued) =
        BoardReset::begin(gesture(), true, reading, since_ms, slots).expect("at rest");
    assert!(slots.run(&queued, since_ms, |_| Ok(Accepted { settings_rev: 1 })));
    // The snapshot is not looked at in this turn.
    let h = ChargerHarness::started(FakeController::idle_v9(), 16_000);
    match flow.settle(&snapshot(&h), reading, since_ms, || REQUEST) {
        Ok(Turn::Wait(flow)) => flow,
        other => panic!("{other:?}"),
    }
}

/// Each condition of the proof alone, all the others met.
#[test]
fn each_condition_of_the_proof_is_needed() {
    use Judgement::{Accepted, Waits};
    use Refusal::{LinkNotUp, NotProvenInTime, NotUnpluggedAtRest};
    let (since_ms, good) = proven();
    type Edit = Box<dyn Fn(&mut Judged)>;
    let edit = |f: fn(&mut Judged)| -> Edit { Box::new(f) };
    let cases: Vec<(&str, Result<Judgement, Refusal>, Edit)> = vec![
        ("all met", Ok(Accepted), edit(|_| {})),
        (
            "an answer to an older request",
            Ok(Waits),
            edit(|j| j.answered = REQUEST - 1),
        ),
        (
            "mode not Off",
            Ok(Waits),
            edit(|j| j.snapshot.state.settings.mode = Mode::Normal),
        ),
        (
            "pause confirmed before Off",
            Ok(Waits),
            Box::new(move |j| j.snapshot.state.pause_confirmed_at_ms = Some(since_ms - 1)),
        ),
        (
            "hard fault under 0xFE",
            Err(NotUnpluggedAtRest),
            edit(|j| j.vflags(0x0002)),
        ),
        (
            "relay closed",
            Err(NotUnpluggedAtRest),
            edit(|j| j.vflags(0x0040)),
        ),
        (
            "vehicle",
            Err(NotUnpluggedAtRest),
            edit(|j| j.vflags(0x0100)),
        ),
        (
            "boot lock",
            Err(NotUnpluggedAtRest),
            edit(|j| j.vflags(0x4000)),
        ),
        ("fault", Err(NotUnpluggedAtRest), edit(|j| j.state(0x08))),
        (
            "controller restarted",
            Err(NotUnpluggedAtRest),
            edit(|j| j.state(0x00)),
        ),
        (
            "no vflags",
            Err(NotUnpluggedAtRest),
            edit(|j| j.link.vflags = None),
        ),
        // `stopped()` takes a link that is down for a pause: either cell may say so first.
        (
            "link down, not published yet",
            Err(LinkNotUp),
            edit(|j| j.health = Health::Down),
        ),
        (
            "link down in the snapshot",
            Err(LinkNotUp),
            edit(|j| j.snapshot.state.link = LinkStatus::Down),
        ),
        (
            "syncing",
            Err(LinkNotUp),
            edit(|j| j.health = Health::Syncing),
        ),
        ("no controller", Ok(Accepted), edit(Judged::no_controller)),
        (
            "no controller, mode not Off",
            Ok(Waits),
            edit(|j| {
                j.no_controller();
                j.snapshot.state.settings.mode = Mode::Normal;
            }),
        ),
        (
            "a controller that fell silent",
            Err(LinkNotUp),
            edit(|j| {
                j.no_controller();
                j.link.heard = true;
            }),
        ),
        (
            "a controller that starts to answer",
            Err(LinkNotUp),
            edit(|j| {
                j.no_controller();
                j.health = Health::Syncing;
            }),
        ),
        (
            "a controller that refuses",
            Err(LinkNotUp),
            edit(|j| {
                j.no_controller();
                j.health = Health::Unsupported;
            }),
        ),
        // A late turn, its readings as fresh as ever.
        (
            "last turn in time",
            Ok(Accepted),
            edit(|j| j.later(PAUSE_WAIT_MS - 1 - 400)),
        ),
        (
            "turn at the deadline",
            Err(NotProvenInTime),
            edit(|j| j.later(PAUSE_WAIT_MS - 400)),
        ),
        (
            "turn long after it",
            Err(NotProvenInTime),
            edit(|j| j.later(60_000)),
        ),
    ];
    for (name, expected, edit) in cases {
        let mut judged = good.clone();
        edit(&mut judged);
        assert_eq!(judged.turn(since_ms), expected, "{name}");
    }
}

/// The reading is the answer to its own request, but the turn comes late.
#[test]
fn the_answer_counts_for_2000_ms() {
    let (since_ms, mut judged) = proven();
    judged.later(3_000);
    judged.observed(judged.now_ms - 2_000);
    assert_eq!(judged.turn(since_ms), Ok(Judgement::Accepted));
    judged.observed(judged.now_ms - 2_001);
    assert_eq!(judged.turn(since_ms), Ok(Judgement::AskedAgain));
}

/// Asked again after 1000 ms, and from then on only the new answer counts.
#[test]
fn a_new_request_replaces_the_one_before() {
    let (since_ms, mut judged) = proven();
    let slots = Slots::new();
    let flow = proving(&slots, since_ms);
    // Not asleep yet: the answer proves nothing.
    judged.snapshot.state.pause_confirmed_at_ms = None;
    judged.now_ms = since_ms + 999;
    let (outcome, flow) = judged.settle(flow).unwrap();
    assert_eq!(outcome, Judgement::Waits);
    judged.now_ms += 1;
    let (outcome, flow) = judged.settle(flow.unwrap()).unwrap();
    assert_eq!(outcome, Judgement::AskedAgain);
    judged.snapshot.state.pause_confirmed_at_ms = Some(judged.now_ms);
    let (outcome, flow) = judged.settle(flow.unwrap()).unwrap();
    assert_eq!(outcome, Judgement::Waits, "the answer to the first");
    judged.answered = REQUEST + 1;
    let (outcome, _) = judged.settle(flow.unwrap()).unwrap();
    assert_eq!(outcome, Judgement::Accepted);
}

fn state() -> impl Strategy<Value = u8> {
    prop_oneof![8 => Just(0xFE), 2 => Just(0x01), 1 => any::<u8>()]
}

fn vflags() -> impl Strategy<Value = u16> {
    let bits = [0x0002, 0x0040, 0x0100, 0x4000, 0x0200, 0x0008, 0x0080];
    prop_oneof![
        6 => Just(0x0200),
        3 => prop::sample::subsequence(bits.to_vec(), 0..=3)
            .prop_map(|set| set.into_iter().fold(0, |all, bit| all | bit)),
        1 => any::<u16>(),
    ]
}

fn health() -> impl Strategy<Value = Health> {
    prop_oneof![
        12 => Just(Health::Up),
        6 => Just(Health::Down),
        1 => Just(Health::Syncing),
        1 => Just(Health::Unsupported),
    ]
}

proptest! {
    /// I3: the erase is ordered exactly when a link that is up shows, in the answer to the latest
    /// request made after Off, no vehicle, no fault and an open relay; or when Off is applied and no
    /// controller was ever heard.
    #[test]
    fn an_erase_needs_every_proof(
        (state, vflags, health) in (state(), vflags(), health()),
        (link_down, heard) in (prop::bool::weighted(0.3), prop::bool::weighted(0.6)),
        answered in prop_oneof![8 => Just(REQUEST), 1 => 0..REQUEST, 1 => any::<u32>()],
        off in prop::bool::weighted(0.95),
        (after_ms, age_ms) in (0u64..12_000, 0u64..2_600),
        published_ago_ms in 0u64..1_200,
    ) {
        let (since_ms, mut judged) = proven();
        judged.now_ms = since_ms + after_ms;
        let observed_ms = judged.now_ms - age_ms;
        judged.observed(observed_ms);
        judged.state(state);
        judged.vflags(vflags);
        judged.health = health;
        judged.answered = answered;
        judged.link.heard = heard;
        let shown = &mut judged.snapshot;
        shown.read_at_ms = judged.now_ms - published_ago_ms;
        shown.state.pause_confirmed_at_ms = Some(observed_ms);
        if !off {
            shown.state.settings.mode = Mode::Normal;
        }
        if link_down {
            shown.state.link = LinkStatus::Down;
        }
        let at_rest = health == Health::Up
            && !link_down
            && answered == REQUEST
            && matches!(state, 0x01 | 0xFE)
            && vflags & 0x4142 == 0
            && age_ms <= 2_000
            && age_ms <= after_ms;
        let alone = health == Health::Down && link_down && !heard;
        let proven = after_ms < 10_000
            && off
            && published_ago_ms <= 1_000.min(after_ms)
            && (at_rest || alone);
        prop_assert_eq!(judged.turn(since_ms) == Ok(Judgement::Accepted), proven);
    }
}
