//! What the charger publishes beside the settings, in the user record: the session limit (change
//! `m2-session-limits`, spec `config`, design D6) and the start given to a car
//! (`m5-manual-start` D7). L1.
//!
//! Oracles: records are built by the independent builders of `common` (own CRC, own postcard
//! encoding); the manager is driven against a real `Charger`, a fake
//! controller and a `BTreeMap` flash, and the charger is read from its state.
#[path = "../../evse-core/tests/charger_support/mod.rs"]
mod charger_support;
mod common;
#[path = "../../rapi/tests/link_support/mod.rs"]
mod link_support;

use std::collections::BTreeMap;

use charger_support::{flash::Stored, ChargerHarness};
use common::*;
use config::{
    decode, decode_user, decode_user_record, encode, ConfigManager, DecodeError, Op, OpResult,
    Record, RecordKey, RecordStatus, Step, SystemConfig, UserRecord, LIMIT_WRITE_DELAY_MS,
};
use evse_core::charger::{Command, LimitValue, Mode, SessionLimit, TemporarySetting, UserSettings};
use evse_core::constraints::Gate;
use evse_core::schedule::Schedule;
use link_support::FakeController;
use proptest::prelude::*;

const DEVICE_ID: [u8; 3] = [0xa1, 0xb2, 0xc3];

/// The stored index of a limit's kind: 0 = time, 1 = energy.
const TIME: u64 = 0;
const ENERGY: u64 = 1;

/// A forged user record with a limit, no temporary limit and no schedule.
fn forged(off: bool, ma: u32, kind: u64, target: u32, from: u32, reached: u8) -> Vec<u8> {
    let mut p = varint(u64::from(off));
    p.extend(varint(u64::from(ma)));
    p.push(0);
    p.push(1);
    p.extend(varint(kind));
    p.extend(varint(u64::from(target)));
    p.extend(varint(u64::from(from)));
    p.push(reached);
    p.extend(schedule_payload(&ScheduleFields::default()));
    stored(1, &p)
}

fn settings(mode: Mode, permanent_ma: u32) -> UserSettings {
    UserSettings {
        mode,
        permanent_ma,
        temporary: None,
    }
}

fn energy_limit(wh: u32, from: u32, reached: bool) -> SessionLimit {
    SessionLimit {
        value: LimitValue::EnergyWh(wh),
        from,
        reached,
    }
}

#[test]
fn a_session_limit_is_stored_with_every_mode_and_temporary_limit() {
    let temporary = TemporarySetting {
        limit_ma: 10_000,
        set_at_unix_s: 1_767_225_600,
        until_unix_s: 1_767_229_200,
    };
    for mode in [Mode::Normal, Mode::Off, Mode::Solar] {
        for temporary in [None, Some(temporary)] {
            for limit in [None, Some(energy_limit(10_000, 6_000, true))] {
                let record = UserRecord {
                    settings: UserSettings {
                        temporary,
                        ..settings(mode, 16_000)
                    },
                    limit,
                    schedule: Schedule::default(),
                    start_given: temporary.is_some(),
                };
                let bytes = encode(&Record::User(record)).expect("valid");
                assert_eq!(decode_user_record(&bytes), Ok(record));
                assert_eq!(decode_user(&bytes), Ok(record.settings));
            }
        }
    }
}

#[test]
fn a_record_with_a_session_limit_has_the_expected_bytes() {
    let record = UserRecord {
        settings: settings(Mode::Off, 12_000),
        limit: Some(energy_limit(10_000, 6_000, true)),
        schedule: Schedule::default(),
        start_given: false,
    };
    let bytes = forged(true, 12_000, ENERGY, 10_000, 6_000, 1);
    assert_eq!(
        encode(&Record::User(record)).expect("valid").to_vec(),
        bytes
    );
    assert!(matches!(
        decode(RecordKey::User, &bytes),
        Ok(Record::User(r)) if r == record
    ));
}

#[test]
fn scenario_limit_out_of_range_in_the_record() {
    // Each bound of each kind, and an unknown kind; `from` and `reached` are free.
    for (kind, target, ok) in [
        (TIME, 299, false),
        (TIME, 300, true),
        (TIME, 86_400, true),
        (TIME, 86_401, false),
        (ENERGY, 999, false),
        (ENERGY, 1_000, true),
        (ENERGY, 200_000, true),
        (ENERGY, 200_001, false),
        (2, 3_600, false),
    ] {
        for (from, reached) in [(0, 0), (u32::MAX, 1), (u32::MAX, 0)] {
            let bytes = forged(false, 16_000, kind, target, from, reached);
            assert_eq!(decode_user(&bytes).is_ok(), ok, "{kind} {target} {from}");
        }
    }
    // Not a boolean.
    let bytes = forged(false, 16_000, TIME, 3_600, 0, 2);
    assert_eq!(decode_user(&bytes), Err(DecodeError::Payload));
    // And never written.
    let record = Record::User(UserRecord {
        settings: settings(Mode::Normal, 16_000),
        limit: Some(energy_limit(999, 0, false)),
        schedule: Schedule::default(),
        start_given: false,
    });
    assert!(encode(&record).is_err());

    // By the rules of "Unreadable or missing records fail safe".
    let bytes = forged(false, 16_000, TIME, 299, 0, 0);
    let installer = installer_bytes(32_000);
    let m = ConfigManager::load(
        &[
            (RecordKey::User, &bytes),
            (RecordKey::Installer, &installer),
        ],
        DEVICE_ID,
    );
    assert!(matches!(
        m.boot_status(RecordKey::User),
        RecordStatus::Unreadable(DecodeError::Invalid(_))
    ));
    assert_eq!(m.boot_settings(), settings(Mode::Off, 6_000));
    assert!(m.warnings().user_settings_lost);
}

/// What follows the limit tag: the four fields near their bounds, or any bytes.
fn limit_bytes() -> impl Strategy<Value = Vec<u8>> {
    let fields =
        (0u64..3, 0u32..300_000, any::<u32>(), 0u8..3).prop_map(|(kind, target, from, reached)| {
            let mut p = varint(kind);
            p.extend(varint(u64::from(target)));
            p.extend(varint(u64::from(from)));
            p.push(reached);
            p
        });
    prop_oneof![
        4 => fields,
        1 => proptest::collection::vec(any::<u8>(), 0..24),
    ]
}

proptest! {
    /// Valid settings and the limit tag, then anything: no panic, and whatever reads is in range.
    #[test]
    fn arbitrary_limit_bytes(tail in limit_bytes(), empty_schedule in any::<bool>()) {
        let mut p = varint(0);
        p.extend(varint(16_000));
        p.extend([0, 1]);
        p.extend(tail);
        if empty_schedule {
            p.extend(schedule_payload(&ScheduleFields::default()));
        }
        if let Ok(record) = decode_user_record(&stored(1, &p)) {
            match record.limit.map(|l| l.value) {
                Some(LimitValue::DurationS(s)) => prop_assert!((300..=86_400).contains(&s)),
                Some(LimitValue::EnergyWh(wh)) => prop_assert!((1_000..=200_000).contains(&wh)),
                // Never in the fixed part.
                Some(other) => prop_assert!(false, "{:?}", other),
                None => {}
            }
        }
    }
}

// ---- the manager against a charger ----

type Flash = BTreeMap<u8, Vec<u8>>;

fn load(flash: &Flash) -> ConfigManager {
    let stored: Vec<(RecordKey, &[u8])> = flash
        .iter()
        .map(|(k, b)| (RecordKey::from_u8(*k).expect("known key"), b.as_slice()))
        .collect();
    ConfigManager::load(&stored, DEVICE_ID)
}

/// A commissioned, claimed unit: 32 A, user Normal at 16 A.
fn commissioned() -> Flash {
    [
        (RecordKey::User, user_bytes(false, 16_000, None)),
        (RecordKey::Installer, installer_bytes(32_000)),
        (RecordKey::Credentials, credentials_bytes(0xA5, 0x5A)),
    ]
    .into_iter()
    .map(|(k, b)| (k as u8, b))
    .collect()
}

fn charging_car() -> FakeController {
    let mut ctl = FakeController::charging_v9();
    ctl.ev_flag = true;
    ctl
}

/// Nova: flash, manager, charger and controller. The flash writer is run inline after each step.
struct Nova {
    flash: Flash,
    m: ConfigManager,
    h: ChargerHarness,
    confirmed: bool,
    /// The user records written, with their time.
    writes: Vec<(u64, Vec<u8>)>,
}

impl Nova {
    fn boot_at(flash: Flash, mut ctl: FakeController, now: u64, confirmed: bool) -> Nova {
        let mut m = load(&flash);
        if confirmed {
            m.image_confirmed();
        }
        ctl.tick(now);
        let mut h = ChargerHarness::new(m.charger_config(), m.boot_settings(), ctl);
        h.now = now;
        // As the glue boots the charger: the saved session, then the stored limit.
        h.stored = Stored {
            meter: m.boot_session(),
            limit: m.boot_session_limit(),
        };
        if m.system().wake.manual_start {
            h.set_manual_start(true);
            h.starts.stored_instead = Some(m.boot_start_given());
        }
        h.restart_nova(m.boot_settings());
        h.start();
        let mut n = Nova {
            flash,
            m,
            h,
            confirmed,
            writes: Vec::new(),
        };
        n.flush();
        n
    }

    /// Confirmed image, a car charging.
    fn new() -> Nova {
        let mut n = Nova::boot_at(commissioned(), charging_car(), 0, true);
        n.advance(10_000);
        n
    }

    /// Power cut: what was not written is lost.
    fn power_cut(self) -> Nova {
        Nova::boot_at(self.flash, self.h.ctl, self.h.now, self.confirmed)
    }

    fn confirm(&mut self) {
        self.confirmed = true;
        self.m.image_confirmed();
        self.flush();
    }

    fn limit(&self) -> Option<SessionLimit> {
        self.h.ch.session_limit().map(|v| v.limit)
    }

    fn observe(&mut self) {
        let settings = self.h.ch.state(self.h.now).settings;
        let limit = self.limit();
        let start_given = self.h.ch.start_given();
        self.m
            .observe_user(self.h.now, &settings, limit, start_given);
        let energy = self.h.ch.state(self.h.now).energy;
        let _ = self.m.observe_energy(self.h.now, self.h.now, &energy, None);
    }

    fn flush(&mut self) {
        self.observe();
        for _ in 0..20 {
            let now = self.h.now;
            let op = match self.m.poll_write(now) {
                Some(Step::History(op)) => panic!("no history here: {op:?}"),
                Some(Step::Certificate(op)) => panic!("no certificate here: {op:?}"),
                None => return,
                Some(Step::Report(_)) => continue,
                Some(Step::Run(op)) => op,
            };
            let key = op.key();
            match op {
                Op::Write { bytes, .. } => {
                    if key == RecordKey::User {
                        self.writes.push((now, bytes.to_vec()));
                    }
                    self.flash.insert(key as u8, bytes.to_vec());
                }
                Op::Erase { .. } => {
                    self.flash.remove(&(key as u8));
                }
            }
            self.m.done(now, key, OpResult::unlatched(true));
        }
        panic!("more than 20 flash operations at {} ms", self.h.now);
    }

    fn advance(&mut self, ms: u64) {
        let end = self.h.now + ms;
        while self.h.now < end {
            let step = (end - self.h.now).min(100);
            self.h.advance(step);
            self.flush();
        }
    }

    fn command(&mut self, cmd: Command) {
        self.h.command(cmd).expect("command accepted");
        self.flush();
    }

    fn set_limit(&mut self, value: LimitValue) {
        self.command(Command::SetSessionLimit(value));
    }

    fn unplug(&mut self) {
        self.h.ctl.awake_state = 0x01;
        let at = self.h.ctl.wake_by_itself(self.h.now);
        self.h.inject(&at);
        self.advance(15_000);
    }

    fn stored(&self) -> UserRecord {
        decode_user_record(&self.flash[&(RecordKey::User as u8)]).expect("a readable user record")
    }
}

#[test]
fn scenario_limit_stored() {
    let mut n = Nova::new();
    n.set_limit(LimitValue::EnergyWh(10_000));
    n.advance(31_000);
    let n = n.power_cut();
    assert_eq!(
        n.limit().map(|l| l.value),
        Some(LimitValue::EnergyWh(10_000))
    );
}

#[test]
fn scenario_off_right_after_a_limit() {
    let mut n = Nova::new();
    n.set_limit(LimitValue::DurationS(7_200));
    n.advance(100);
    assert!(n.writes.is_empty(), "a limit alone waits");
    let at = n.h.now;
    n.command(Command::SetMode(Mode::Off));
    // Stored at once, so within the 1000 ms of one write (the bound on the flash reads of a
    // write is `nova-nvs`'s wear test).
    assert_eq!(n.writes.len(), 1);
    assert_eq!(n.writes[0].0, at);
    let record = n.stored();
    assert_eq!(record.settings.mode, Mode::Off);
    assert_eq!(record.limit, n.limit());
    assert!(record.limit.is_some());
}

#[test]
fn scenario_whole_life_of_a_limit() {
    let mut n = Nova::new();
    let set = n.h.now;
    n.set_limit(LimitValue::DurationS(7_200));
    while !n.limit().expect("a limit").reached {
        assert!(n.h.now < set + 7_300_000, "not reached");
        n.advance(10_000);
    }
    let reached = n.h.now;
    n.advance(60_000);
    assert!(n.h.ch.state(n.h.now).closed.contains(Gate::SessionLimit));
    let unplugged = n.h.now;
    n.unplug();
    assert_eq!(n.limit(), None);
    n.advance(60_000);
    // Nothing while it counts, and each change at most 30 s late.
    let at: Vec<u64> = n.writes.iter().map(|w| w.0).collect();
    assert_eq!(at.len(), 3, "{at:?}");
    assert!(at[0] <= set + LIMIT_WRITE_DELAY_MS + 100, "{at:?}");
    // Reached: at once, within the 10 s step that saw it.
    assert!((reached - 10_000..=reached).contains(&at[1]), "{at:?}");
    assert!(
        (unplugged..=unplugged + 15_000 + LIMIT_WRITE_DELAY_MS).contains(&at[2]),
        "{at:?}"
    );
    assert_eq!(n.stored().limit, None);
}

#[test]
fn scenario_limit_changed_every_second() {
    let mut n = Nova::new();
    for i in 0..600 {
        n.set_limit(LimitValue::DurationS(3_600 + i % 2 * 60 + i));
        n.advance(1_000);
    }
    assert!(n.writes.len() <= 21, "{}", n.writes.len());
    assert!(n.writes.len() >= 19, "the last value is not starved");
    n.advance(LIMIT_WRITE_DELAY_MS);
    assert_eq!(n.stored().limit, n.limit());
}

#[test]
fn scenario_restart_right_after_the_limit_is_reached() {
    let mut n = Nova::new();
    n.set_limit(LimitValue::DurationS(300));
    // A limit that only counts holds no restart.
    assert!(!n.m.user_write_due(n.h.now));
    n.advance(31_000);
    while !n.limit().expect("a limit").reached {
        assert!(n.h.now < 400_000, "not reached");
        n.h.advance(100);
        if !n.limit().expect("a limit").reached {
            n.flush();
        }
    }
    // The restart sees it before the writer has run.
    n.observe();
    assert!(n.m.user_write_due(n.h.now));
    let writes = n.writes.len();
    n.flush();
    assert_eq!(n.writes.len(), writes + 1);
    assert_eq!(n.writes[writes].0, n.h.now);
    assert!(!n.m.user_write_due(n.h.now));
    n.advance(1_000);
    let mut n = n.power_cut();
    n.advance(60_000);
    assert!(n.limit().expect("a limit").reached);
    assert!(n.h.ch.state(n.h.now).closed.contains(Gate::SessionLimit));
    assert_ne!(n.h.ctl.state, 0x03, "charging again");
}

#[test]
fn a_reached_limit_holds_a_restart_while_it_is_not_stored() {
    let reached = Some(energy_limit(1_000, 0, true));
    // Before the mark as after it: the previous image reads it.
    let mut m = load(&commissioned());
    let settings = m.boot_settings();
    m.observe_user(0, &settings, reached, false);
    assert!(m.user_write_due(0));
    assert!(matches!(m.poll_write(0), Some(Step::Run(_))));
    m.done(0, RecordKey::User, OpResult::unlatched(false));
    assert!(m.user_write_due(0));
    assert_eq!(m.next_deadline_ms(), Some(config::RETRY_MS));
}

#[test]
fn a_removed_limit_leaves_no_trace_in_the_record() {
    let mut n = Nova::new();
    n.set_limit(LimitValue::EnergyWh(10_000));
    n.advance(31_000);
    assert_eq!(n.stored().limit, n.limit());
    n.command(Command::ClearSessionLimit);
    n.advance(31_000);
    assert_eq!(
        n.flash[&(RecordKey::User as u8)],
        user_bytes(false, 16_000, None)
    );
}

#[test]
fn scenario_off_before_the_image_mark() {
    let mut n = Nova::boot_at(commissioned(), charging_car(), 0, false);
    n.advance(10_000);
    n.set_limit(LimitValue::EnergyWh(10_000));
    n.command(Command::SetMode(Mode::Off));
    assert_eq!(n.writes.len(), 1);
    let limit = n.limit();
    n.advance(120_000);
    // One write holds both.
    assert_eq!(n.writes.len(), 1);
    assert!(!n.m.user_write_pending());
    // The previous image starts from these bytes.
    let previous = load(&n.flash);
    assert_eq!(previous.boot_settings(), settings(Mode::Off, 16_000));
    assert_eq!(previous.boot_session_limit(), limit);
    assert!(limit.is_some() && !previous.warnings().user_settings_lost);
    // The mark instead of a rollback: nothing is left to write.
    n.confirm();
    n.advance(LIMIT_WRITE_DELAY_MS);
    assert_eq!(n.writes.len(), 1);
}

/// A `from` above the restored session moves back (D5): a change, stored once, and no more after
/// further restarts.
#[test]
fn a_start_moved_back_at_boot_is_stored_once() {
    let mut flash = commissioned();
    flash.insert(
        RecordKey::User as u8,
        forged(false, 16_000, ENERGY, 10_000, 8_000, 0),
    );
    let mut n = Nova::boot_at(flash, charging_car(), 0, true);
    n.advance(60_000);
    assert_eq!(n.limit().map(|l| l.from), Some(0));
    assert_eq!(n.writes.len(), 1);
    assert_eq!(n.stored().limit, n.limit());
    let mut n = n.power_cut();
    n.advance(60_000);
    assert!(n.writes.is_empty());
}

#[test]
fn a_commissioning_keeps_the_session_limit() {
    // Claimed, not commissioned.
    let claimed = [(RecordKey::Credentials as u8, credentials_bytes(0xA5, 0x5A))];
    let mut m = load(&claimed.into_iter().collect());
    m.image_confirmed();
    let limit = Some(energy_limit(10_000, 0, false));
    m.observe_user(0, &m.boot_settings(), limit, false);
    m.stage_installer(0, 32_000, 1).expect("valid maximum");
    let Some(Step::Run(Op::Write { key, bytes })) = m.poll_write(0) else {
        panic!("no write");
    };
    assert_eq!(key, RecordKey::User);
    assert_eq!(decode_user_record(&bytes).expect("readable").limit, limit);
}

#[test]
fn the_off_of_a_factory_reset_carries_no_session_limit() {
    let mut n = Nova::new();
    n.set_limit(LimitValue::EnergyWh(10_000));
    n.advance(31_000);
    n.writes.clear();
    n.m.factory_reset(n.h.now);
    let Some(Step::Run(Op::Write { key, bytes })) = n.m.poll_write(n.h.now) else {
        panic!("no write");
    };
    assert_eq!(key, RecordKey::User);
    assert_eq!(bytes.to_vec(), user_bytes(true, 16_000, None));
}

// ---- INV7: Off never waits ----

/// The user record at boot.
#[derive(Clone, Copy, Debug)]
enum Read {
    Plain,
    WithLimit,
    WithCarLimit,
    Absent,
    Unreadable,
}

#[derive(Clone, Copy, Debug)]
enum Event {
    Settings(u8, u32),
    /// Its kind, its target, reached: as the charger could give it or, out of range, not at all.
    Limit(Option<(u8, u32, bool)>),
    Confirm,
    Wait(u64),
    Poll,
    Done(bool),
}

fn event() -> impl Strategy<Value = Event> {
    prop_oneof![
        3 => (0u8..3, 6u32..=32).prop_map(|(m, a)| Event::Settings(m, a * 1_000)),
        3 => proptest::option::of((
            0u8..5,
            prop_oneof![0u32..120, 0u32..300_000],
            any::<bool>(),
        ))
        .prop_map(Event::Limit),
        1 => Just(Event::Confirm),
        3 => (0u64..40_000).prop_map(Event::Wait),
        3 => Just(Event::Poll),
        3 => any::<bool>().prop_map(Event::Done),
    ]
}

proptest! {
    /// Whatever the record read, the image mark, the limit (one the record cannot hold included)
    /// and the writes before it, an Off observed is the next user write: at once, or
    /// [`config::RETRY_MS`] after a failed one.
    #[test]
    fn inv7_off_never_waits(
        read in prop_oneof![Just(Read::Plain), Just(Read::WithLimit), Just(Read::WithCarLimit),
                            Just(Read::Absent), Just(Read::Unreadable)],
        commissioned_unit in any::<bool>(),
        last_ok in any::<bool>(),
        events in proptest::collection::vec(event(), 0..40),
    ) {
        let mut flash = commissioned();
        match read {
            Read::Plain => {}
            Read::WithLimit => {
                flash.insert(1, forged(false, 16_000, TIME, 7_200, 100, 0));
            }
            Read::WithCarLimit => {
                let entry = car_limit_entry((0, 80, false, true));
                flash.insert(1, with_entries(&user_bytes(false, 16_000, None), &entry));
            }
            Read::Absent => {
                flash.remove(&1);
            }
            Read::Unreadable => {
                flash.insert(1, vec![1, 0x80, 0]);
            }
        }
        // Without an installer record the stored currents are held (`hold_limits`).
        if !commissioned_unit {
            flash.remove(&(RecordKey::Installer as u8));
        }
        let mut m = load(&flash);
        let mut now = 0;
        let mut observed = m.boot_settings();
        let mut limit = m.boot_session_limit();
        let mut in_flight: Option<Vec<u8>> = None;
        let mut failed = false;
        m.observe_user(now, &observed, limit, false);
        for e in events {
            match e {
                Event::Settings(mode, ma) => {
                    let mode = [Mode::Normal, Mode::Off, Mode::Solar][usize::from(mode)];
                    observed = settings(mode, ma);
                }
                Event::Limit(l) => {
                    limit = l.map(|(kind, target, reached)| SessionLimit {
                        value: match kind {
                            0 => LimitValue::DurationS(target),
                            1 => LimitValue::EnergyWh(target),
                            2 => LimitValue::SocPct(target),
                            3 => LimitValue::RangeKm(target),
                            _ => LimitValue::RangeMi(target),
                        },
                        // For a limit of the car: whether one was connected.
                        from: if kind < 2 { target / 2 } else { target % 2 },
                        reached,
                    });
                }
                Event::Confirm => m.image_confirmed(),
                Event::Wait(ms) => now += ms,
                Event::Poll => {
                    if let Some(Step::Run(Op::Write { bytes, .. })) = m.poll_write(now) {
                        in_flight = Some(bytes.to_vec());
                    }
                }
                Event::Done(ok) => {
                    if let Some(bytes) = in_flight.take() {
                        m.done(now, RecordKey::User, OpResult::unlatched(ok));
                        failed = !ok;
                        if ok {
                            flash.insert(1, bytes);
                        }
                    }
                }
            }
            m.observe_user(now, &observed, limit, false);
        }
        observed.mode = Mode::Off;
        m.observe_user(now, &observed, limit, false);
        if let Some(bytes) = in_flight.take() {
            m.done(now, RecordKey::User, OpResult::unlatched(last_ok));
            failed = !last_ok;
            if last_ok {
                flash.insert(1, bytes);
            }
        }
        let wait = if failed { config::RETRY_MS } else { 0 };
        let stored_off = |flash: &Flash| {
            flash.get(&1).and_then(|b| decode_user(b).ok()).is_some_and(|s| s.mode == Mode::Off)
        };
        match m.poll_write(now + wait) {
            Some(Step::Run(Op::Write { key, bytes })) => {
                prop_assert_eq!(key, RecordKey::User);
                prop_assert_eq!(decode_user(&bytes).map(|s| s.mode), Ok(Mode::Off));
                // With the limit, when the record can hold it.
                let expected = limit.filter(|l| config::validate_session_limit(l).is_ok());
                prop_assert_eq!(decode_user_record(&bytes).map(|r| r.limit), Ok(expected));
            }
            // Nothing to write only when an Off is already stored.
            other => prop_assert!(stored_off(&flash), "{:?}", other),
        }
    }
}

// ---- a limit that ends before the mark ----

/// An image that reads a limit and is not marked valid yet: the limit ends or is removed, with or
/// without an Off in the same turn.
#[test]
fn scenario_limit_gone_before_the_image_mark() {
    for unplugged in [false, true] {
        for off in [false, true] {
            let mut flash = commissioned();
            flash.insert(
                RecordKey::User as u8,
                forged(false, 16_000, ENERGY, 10_000, 0, 0),
            );
            let mut n = Nova::boot_at(flash, charging_car(), 0, false);
            n.advance(40_000);
            assert!(n.limit().is_some() && n.writes.is_empty());
            let at = n.h.now;
            if off {
                n.h.command(Command::SetMode(Mode::Off)).expect("accepted");
                // A removal comes in the same turn, before the writer sees either.
                if unplugged {
                    n.flush();
                }
            }
            if unplugged {
                n.unplug();
            } else {
                n.command(Command::ClearSessionLimit);
            }
            assert_eq!(n.limit(), None);
            n.advance(LIMIT_WRITE_DELAY_MS);
            let gone = user_bytes(off, 16_000, None);
            let case = (unplugged, off);
            if off {
                // At once.
                assert_eq!(n.writes[0].0, at, "{case:?}");
            }
            // An unplug is seen a few seconds after the Off, which was then stored with the
            // limit still in force.
            let writes = 1 + usize::from(off && unplugged);
            assert_eq!(n.writes.len(), writes, "{case:?}");
            assert_eq!(n.writes[writes - 1].1, gone, "{case:?}");
            n.confirm();
            n.advance(60_000);
            assert!(!n.m.user_write_pending(), "{case:?}");
            assert_eq!(n.writes.len(), writes, "{case:?}");
            assert_eq!(n.flash[&(RecordKey::User as u8)], gone, "{case:?}");
        }
    }
}

// ---- INV8: counting writes nothing ----

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]
    /// Over limits set, removed, reached and counting for any time, a write follows a change of
    /// the settings or of the limit, never the count.
    #[test]
    fn inv8_counting_writes_nothing(
        steps in proptest::collection::vec(
            (proptest::option::weighted(0.4, proptest::option::of(300u32..900)), 1u64..60),
            1..12),
    ) {
        let mut n = Nova::new();
        let value_of = |n: &Nova| (n.h.ch.state(n.h.now).settings, n.limit());
        let mut last = value_of(&n);
        let (mut changes, mut changed_at, mut seen) = (0, n.h.now, 0);
        let mut stored = n.flash[&(RecordKey::User as u8)].clone();
        // After each step: a write follows a change by at most 30 s, and stores another value.
        let mut check = |n: &Nova| -> Result<(), TestCaseError> {
            let value = value_of(n);
            if value != last {
                changes += 1;
                changed_at = n.h.now;
                last = value;
            }
            for (at, bytes) in &n.writes[seen..] {
                prop_assert!(
                    *at <= changed_at + LIMIT_WRITE_DELAY_MS,
                    "written at {}, unchanged since {}",
                    at,
                    changed_at
                );
                prop_assert_ne!(bytes, &stored);
                stored.clone_from(bytes);
            }
            seen = n.writes.len();
            prop_assert!(seen <= changes, "{} writes, {} changes", seen, changes);
            Ok(())
        };
        for (command, wait_10_s) in steps {
            match command {
                Some(Some(s)) => n.set_limit(LimitValue::DurationS(s)),
                Some(None) => n.command(Command::ClearSessionLimit),
                None => {}
            }
            check(&n)?;
            for _ in 0..wait_10_s {
                n.advance(10_000);
                check(&n)?;
            }
        }
    }
}

// ---- the manual start (`m5-manual-start` D7) ----

/// [`commissioned`] with the option on.
fn with_manual_start() -> Flash {
    let mut system = SystemConfig::fail_safe(DEVICE_ID);
    system.wake.manual_start = true;
    let mut flash = commissioned();
    flash.insert(
        RecordKey::System as u8,
        encode(&Record::System(system)).expect("valid").to_vec(),
    );
    flash
}

/// The option on and a car that has waited for longer than the minimum off time.
fn waiting() -> Nova {
    let mut n = Nova::boot_at(with_manual_start(), charging_car(), 0, true);
    n.advance(40_000);
    assert!(n.h.ch.state(n.h.now).closed.contains(Gate::ManualStart));
    assert_eq!(n.writes.len(), 0, "nothing while it waits");
    assert!(!n.stored().start_given);
    n
}

#[test]
fn scenario_power_cut_after_a_start() {
    let mut n = waiting();
    n.command(Command::Resume);
    n.advance(2_000);
    assert!(n.stored().start_given);
    let mut n = n.power_cut();
    n.advance(60_000);
    assert_eq!(n.h.ctl.state, 0x03, "goes on by itself");
    assert!(n.writes.is_empty(), "nothing while it does not change");
}

#[test]
fn scenario_restart_right_after_a_start() {
    let mut n = waiting();
    n.h.command(Command::Resume).expect("accepted");
    n.h.advance(100);
    // The restart sees it before the writer has run.
    n.observe();
    assert!(n.m.user_write_due(n.h.now));
    n.flush();
    assert_eq!(n.writes.len(), 1);
    assert_eq!(n.writes[0].0, n.h.now);
    assert!(!n.m.user_write_due(n.h.now));
    let mut n = n.power_cut();
    n.advance(60_000);
    assert_eq!(n.h.ctl.state, 0x03, "the charge goes on after it");
}

#[test]
fn scenario_start_right_after_a_change_of_mode() {
    let mut n = waiting();
    n.command(Command::SetMode(Mode::Off));
    n.command(Command::SetMode(Mode::Normal));
    n.advance(2_000);
    assert_eq!(n.stored().settings.mode, Mode::Normal);
    let writes = n.writes.len();
    let at = n.h.now;
    n.command(Command::Resume);
    assert_eq!(n.writes.len(), writes + 1, "a start does not wait");
    assert_eq!(n.writes[writes].0, at);
    assert!(n.stored().start_given);
}

/// Mode and start change together within the floor of the mode, as when Normal is chosen while the
/// car charges under Solar: the start still goes at once.
#[test]
fn scenario_start_with_a_mode_changed_within_its_floor() {
    let mut m = load(&with_manual_start());
    let normal = m.boot_settings();
    let solar = UserSettings {
        mode: Mode::Solar,
        ..normal
    };
    m.observe_user(0, &solar, None, false);
    assert!(matches!(m.poll_write(0), Some(Step::Run(_))));
    m.done(0, RecordKey::User, OpResult::unlatched(true));
    m.observe_user(2_000, &normal, None, true);
    let Some(Step::Run(Op::Write { bytes, .. })) = m.poll_write(2_000) else {
        panic!("the start waits for the floor of the mode");
    };
    let record = decode_user_record(&bytes).expect("readable");
    assert_eq!(
        (record.settings.mode, record.start_given),
        (Mode::Normal, true)
    );
}

#[test]
fn a_start_takes_a_waiting_limit_with_it() {
    let mut n = waiting();
    n.command(Command::Resume);
    n.advance(2_000);
    n.set_limit(LimitValue::DurationS(7_200));
    n.advance(1_000);
    let writes = n.writes.len();
    assert_eq!(n.stored().limit, None, "a limit alone waits");
    let at = n.h.now;
    n.unplug();
    assert!(!n.stored().start_given, "the end of a start is written too");
    assert!(n.writes[writes].0 < at + 15_000);
}

#[test]
fn scenario_no_car_seen_yet() {
    let mut ctl = charging_car();
    let _lost = ctl.boot(0, false);
    let mut n = Nova::boot_at(with_manual_start(), ctl, 0, true);
    n.advance(1_000);
    assert!(n.h.ctl.boot_locked);
    n.command(Command::Resume);
    assert!(!n.h.ch.state(n.h.now).closed.contains(Gate::ManualStart));
    assert!(!n.h.ch.start_given());
    assert!(n.writes.is_empty());
    n.advance(60_000);
    assert!(n.stored().start_given, "stored once the car is seen");
    assert_eq!(n.writes.len(), 1);
}

#[test]
fn scenario_write_failure_of_a_start() {
    let mut m = load(&with_manual_start());
    let settings = m.boot_settings();
    m.observe_user(0, &settings, None, true);
    let mut at = 0;
    for _ in 0..3 {
        assert!(m.user_write_due(at));
        assert!(matches!(m.poll_write(at), Some(Step::Run(_))), "at {at}");
        m.done(at, RecordKey::User, OpResult::unlatched(false));
        assert!(m.warnings().settings_not_saved);
        assert!(m.poll_write(at + 999).is_none());
        at += 1_000;
        assert_eq!(m.next_deadline_ms(), Some(at));
    }
    assert!(matches!(m.poll_write(at), Some(Step::Run(_))));
    m.done(at, RecordKey::User, OpResult::unlatched(true));
    assert!(!m.warnings().settings_not_saved);
    assert!(!m.user_write_due(at));
}

/// The Off observed while the start is being written goes right after it.
#[test]
fn scenario_off_right_after_a_start() {
    let mut m = load(&with_manual_start());
    let settings = m.boot_settings();
    m.observe_user(0, &settings, None, true);
    assert!(matches!(m.poll_write(0), Some(Step::Run(_))));
    let off = UserSettings {
        mode: Mode::Off,
        ..settings
    };
    m.observe_user(100, &off, None, true);
    m.done(150, RecordKey::User, OpResult::unlatched(true));
    let Some(Step::Run(Op::Write { bytes, .. })) = m.poll_write(150) else {
        panic!("the Off is not written at once");
    };
    let record = decode_user_record(&bytes).expect("readable");
    assert_eq!(
        (record.settings.mode, record.start_given),
        (Mode::Off, true)
    );
}

#[test]
fn scenario_unreadable_user_record_has_no_start() {
    let mut flash = with_manual_start();
    flash.insert(RecordKey::User as u8, vec![1, 0x80, 0]);
    let m = load(&flash);
    assert_eq!(m.boot_settings().mode, Mode::Off);
    assert!(!m.boot_start_given());
}

#[test]
fn a_factory_reset_drops_the_start() {
    let mut m = load(&with_manual_start());
    let settings = m.boot_settings();
    m.observe_user(0, &settings, None, true);
    m.factory_reset(0);
    let Some(Step::Run(Op::Write { key, bytes })) = m.poll_write(0) else {
        panic!("no Off");
    };
    assert_eq!(key, RecordKey::User);
    assert!(!decode_user_record(&bytes).expect("readable").start_given);
}
