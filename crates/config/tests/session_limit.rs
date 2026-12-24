//! The session limit in the user record (change `m2-session-limits`, spec `config`, design D6).
//! L1.
//!
//! Oracles: records are built by the independent builders of `common` (own CRC, own postcard
//! encoding) and by the golden files; the manager is driven against a real `Charger`, a fake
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
    decode, decode_user, decode_user_record, encode, ConfigManager, DecodeError, Op, Record,
    RecordKey, RecordStatus, Step, UserRecord, LIMIT_WRITE_DELAY_MS,
};
use evse_core::charger::{Command, LimitValue, Mode, SessionLimit, TemporarySetting, UserSettings};
use evse_core::constraints::Gate;
use link_support::FakeController;
use proptest::prelude::*;

const DEVICE_ID: [u8; 3] = [0xa1, 0xb2, 0xc3];

/// The stored index of a limit's kind: 0 = time, 1 = energy.
const TIME: u64 = 0;
const ENERGY: u64 = 1;

/// A forged v2 user record with a limit and no temporary limit.
fn v2_bytes(off: bool, ma: u32, kind: u64, target: u32, from: u32, reached: u8) -> Vec<u8> {
    let mut p = varint(u64::from(off));
    p.extend(varint(u64::from(ma)));
    p.push(0);
    p.push(1);
    p.extend(varint(kind));
    p.extend(varint(u64::from(target)));
    p.extend(varint(u64::from(from)));
    p.push(reached);
    envelope(1, 2, &p)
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
fn scenario_unit_that_never_used_a_session_limit_writes_the_v1_record() {
    let temporary = TemporarySetting {
        limit_ma: 10_000,
        set_at_unix_s: 1_767_225_600,
        until_unix_s: 1_767_229_200,
    };
    for (mode, stored) in [(Mode::Normal, 0), (Mode::Off, 1), (Mode::Solar, 2)] {
        for t in [None, Some(temporary)] {
            let settings = UserSettings {
                temporary: t,
                ..settings(mode, 16_000)
            };
            let v1 = user_mode_bytes(
                stored,
                16_000,
                t.map(|t| (t.limit_ma, t.set_at_unix_s, t.until_unix_s)),
            );
            let record = Record::User(settings.into());
            assert_eq!(encode(&record).expect("valid").to_vec(), v1);
        }
    }
    // The released v1 bytes read with no limit, and are written back unchanged.
    for name in ["user_v1_off_12000.bin", "user_v1_temporary.bin"] {
        let bytes = golden(name);
        let record = decode_user_record(&bytes).expect("golden");
        assert_eq!(record.limit, None);
        assert_eq!(
            encode(&Record::User(record)).expect("valid").to_vec(),
            bytes
        );
    }
}

#[test]
fn golden_user_v2_record() {
    let bytes = golden("user_v2_limit.bin");
    let record = UserRecord {
        settings: settings(Mode::Off, 12_000),
        limit: Some(energy_limit(10_000, 6_000, true)),
    };
    assert_eq!(decode_user_record(&bytes), Ok(record));
    assert_eq!(decode_user(&bytes), Ok(record.settings));
    assert_eq!(
        encode(&Record::User(record)).expect("valid").to_vec(),
        bytes
    );
    assert_eq!(bytes, v2_bytes(true, 12_000, ENERGY, 10_000, 6_000, 1));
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
            let bytes = v2_bytes(false, 16_000, kind, target, from, reached);
            assert_eq!(decode_user(&bytes).is_ok(), ok, "{kind} {target} {from}");
        }
    }
    // Not a boolean.
    let bytes = v2_bytes(false, 16_000, TIME, 3_600, 0, 2);
    assert_eq!(decode_user(&bytes), Err(DecodeError::Payload));
    // And never written.
    let record = Record::User(UserRecord {
        settings: settings(Mode::Normal, 16_000),
        limit: Some(energy_limit(999, 0, false)),
    });
    assert!(encode(&record).is_err());

    // By the rules of "Unreadable or missing records fail safe".
    let bytes = v2_bytes(false, 16_000, TIME, 299, 0, 0);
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

proptest! {
    /// Arbitrary v2 payloads: no panic, and whatever reads is in range.
    #[test]
    fn arbitrary_v2_bytes(head in proptest::collection::vec(0u8..3, 0..8),
                          tail in proptest::collection::vec(any::<u8>(), 0..64)) {
        let mut p = head;
        p.extend(tail);
        if let Ok(record) = decode_user_record(&envelope(1, 2, &p)) {
            match record.limit.map(|l| l.value) {
                Some(LimitValue::DurationS(s)) => prop_assert!((300..=86_400).contains(&s)),
                Some(LimitValue::EnergyWh(wh)) => prop_assert!((1_000..=200_000).contains(&wh)),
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
        self.m.observe_user(self.h.now, &settings, limit);
        let energy = self.h.ch.state(self.h.now).energy;
        let _ = self.m.observe_energy(self.h.now, self.h.now, &energy);
    }

    fn flush(&mut self) {
        self.observe();
        for _ in 0..20 {
            let now = self.h.now;
            let op = match self.m.poll_write(now) {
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
            self.m.done(now, key, true);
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

    fn stored_version(&self) -> u8 {
        self.flash[&(RecordKey::User as u8)][1]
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
    assert!(
        (reached - 10_000..=reached + LIMIT_WRITE_DELAY_MS).contains(&at[1]),
        "{at:?}"
    );
    assert!(
        (unplugged..=unplugged + 15_000 + LIMIT_WRITE_DELAY_MS).contains(&at[2]),
        "{at:?}"
    );
    assert_eq!(n.stored().limit, None);
    assert_eq!(n.stored_version(), 1);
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
}

#[test]
fn scenario_limit_gone_before_going_back() {
    let mut n = Nova::new();
    n.set_limit(LimitValue::EnergyWh(10_000));
    n.advance(31_000);
    assert_eq!(n.stored_version(), 2);
    n.command(Command::ClearSessionLimit);
    n.advance(31_000);
    assert_eq!(
        n.flash[&(RecordKey::User as u8)],
        user_bytes(false, 16_000, None)
    );
}

#[test]
fn scenario_limit_in_force_when_going_back() {
    let mut n = Nova::new();
    n.set_limit(LimitValue::EnergyWh(10_000));
    n.advance(31_000);
    // The image before this change knows user version 1 only, and reads this one by the rule of a
    // record from a newer firmware.
    assert_eq!(n.stored_version(), 2);
    let mut flash = n.flash;
    let newer = config::current_version(RecordKey::User) + 1;
    let v2 = flash[&(RecordKey::User as u8)].clone();
    flash.insert(
        RecordKey::User as u8,
        envelope(1, newer, &v2[2..v2.len() - 4]),
    );
    let m = load(&flash);
    assert_eq!(m.boot_settings(), settings(Mode::Off, 6_000));
    assert_eq!(m.boot_session_limit(), None);
    assert!(m.warnings().user_settings_lost);
}

#[test]
fn scenario_unit_that_never_used_a_session_limit_goes_back() {
    let mut n = Nova::new();
    n.command(Command::SetPermanentLimit { limit_ma: 20_000 });
    n.advance(31_000);
    n.command(Command::SetMode(Mode::Off));
    n.advance(31_000);
    n.command(Command::SetMode(Mode::Normal));
    n.advance(31_000);
    let written: Vec<&[u8]> = n.writes.iter().map(|w| w.1.as_slice()).collect();
    assert_eq!(
        written,
        [
            user_bytes(false, 20_000, None),
            user_bytes(true, 20_000, None),
            user_bytes(false, 20_000, None),
        ]
    );
}

#[test]
fn scenario_off_before_the_image_mark() {
    let mut n = Nova::boot_at(commissioned(), charging_car(), 0, false);
    n.advance(10_000);
    n.set_limit(LimitValue::EnergyWh(10_000));
    n.command(Command::SetMode(Mode::Off));
    assert_eq!(n.writes.len(), 1);
    n.advance(120_000);
    // Only the Off, in v1: the limit waits for the mark, and no write is retried for it.
    assert_eq!(n.writes.len(), 1);
    assert_eq!(
        n.flash[&(RecordKey::User as u8)],
        user_bytes(true, 16_000, None)
    );
    assert!(!n.m.user_write_pending());
    // The previous image starts from these bytes.
    let previous = load(&n.flash);
    assert_eq!(previous.boot_settings(), settings(Mode::Off, 16_000));
    assert!(!previous.warnings().user_settings_lost);
    // The mark instead of a rollback: the limit is unsaved again.
    n.confirm();
    n.advance(LIMIT_WRITE_DELAY_MS);
    assert_eq!(n.writes.len(), 2);
    assert_eq!(n.stored().limit, n.limit());
    assert_eq!(n.stored().settings, settings(Mode::Off, 16_000));
}

/// A `from` above the restored session moves back (D5): a change, stored once, and no more after
/// further restarts.
#[test]
fn a_start_moved_back_at_boot_is_stored_once() {
    let mut flash = commissioned();
    flash.insert(
        RecordKey::User as u8,
        v2_bytes(false, 16_000, ENERGY, 10_000, 8_000, 0),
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
    m.observe_user(0, &m.boot_settings(), limit);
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
    V1,
    V2,
    Absent,
    Unreadable,
}

#[derive(Clone, Copy, Debug)]
enum Event {
    Settings(u8, u32),
    /// A limit as the charger could give it, or not at all (`ok` false).
    Limit(Option<(bool, u32, bool)>),
    Confirm,
    Wait(u64),
    Poll,
    Done(bool),
}

fn event() -> impl Strategy<Value = Event> {
    prop_oneof![
        3 => (0u8..3, 6u32..=32).prop_map(|(m, a)| Event::Settings(m, a * 1_000)),
        3 => proptest::option::of((any::<bool>(), 0u32..300_000, any::<bool>()))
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
        read in prop_oneof![Just(Read::V1), Just(Read::V2), Just(Read::Absent),
                            Just(Read::Unreadable)],
        events in proptest::collection::vec(event(), 0..40),
    ) {
        let mut flash = commissioned();
        match read {
            Read::V1 => {}
            Read::V2 => {
                flash.insert(1, v2_bytes(false, 16_000, TIME, 7_200, 100, 0));
            }
            Read::Absent => {
                flash.remove(&1);
            }
            Read::Unreadable => {
                flash.insert(1, vec![1, 1, 0]);
            }
        }
        let mut m = load(&flash);
        let mut now = 0;
        let mut observed = m.boot_settings();
        let mut limit = m.boot_session_limit();
        let mut confirmed = false;
        let mut in_flight: Option<Vec<u8>> = None;
        let mut failed = false;
        m.observe_user(now, &observed, limit);
        for e in events {
            match e {
                Event::Settings(mode, ma) => {
                    let mode = [Mode::Normal, Mode::Off, Mode::Solar][usize::from(mode)];
                    observed = settings(mode, ma);
                }
                Event::Limit(l) => {
                    limit = l.map(|(time, target, reached)| SessionLimit {
                        value: if time {
                            LimitValue::DurationS(target)
                        } else {
                            LimitValue::EnergyWh(target)
                        },
                        from: target / 2,
                        reached,
                    });
                }
                Event::Confirm => {
                    confirmed = true;
                    m.image_confirmed();
                }
                Event::Wait(ms) => now += ms,
                Event::Poll => {
                    if let Some(Step::Run(Op::Write { bytes, .. })) = m.poll_write(now) {
                        in_flight = Some(bytes.to_vec());
                    }
                }
                Event::Done(ok) => {
                    if let Some(bytes) = in_flight.take() {
                        m.done(now, RecordKey::User, ok);
                        failed = !ok;
                        if ok {
                            flash.insert(1, bytes);
                        }
                    }
                }
            }
            m.observe_user(now, &observed, limit);
        }
        observed.mode = Mode::Off;
        m.observe_user(now, &observed, limit);
        if let Some(bytes) = in_flight.take() {
            m.done(now, RecordKey::User, true);
            failed = false;
            flash.insert(1, bytes);
        }
        let wait = if failed { config::RETRY_MS } else { 0 };
        let stored_off = |flash: &Flash| {
            flash.get(&1).and_then(|b| decode_user(b).ok()).is_some_and(|s| s.mode == Mode::Off)
        };
        match m.poll_write(now + wait) {
            Some(Step::Run(Op::Write { key, bytes })) => {
                prop_assert_eq!(key, RecordKey::User);
                prop_assert_eq!(decode_user(&bytes).map(|s| s.mode), Ok(Mode::Off));
                // Before the mark, a format that the previous image reads, unless it was read.
                if !confirmed && !matches!(read, Read::V2) {
                    prop_assert_eq!(bytes[1], 1);
                }
            }
            // Nothing to write only when an Off is already stored.
            other => prop_assert!(stored_off(&flash), "{:?}", other),
        }
    }
}

// ---- a v2 record read before the mark ----

/// An image that reads a limit and is not marked valid yet: the limit ends or is removed, with or
/// without an Off in the same turn.
#[test]
fn a_limit_gone_before_the_mark_leaves_the_v1_record() {
    for unplugged in [false, true] {
        for off in [false, true] {
            let mut flash = commissioned();
            flash.insert(
                RecordKey::User as u8,
                v2_bytes(false, 16_000, ENERGY, 10_000, 0, 0),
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
            let v1 = user_bytes(off, 16_000, None);
            let case = (unplugged, off);
            if off {
                // At once, whatever the format.
                assert_eq!(n.writes[0].0, at, "{case:?}");
            }
            // An unplug is seen a few seconds after the Off, which was then stored with the
            // limit still in force.
            let writes = 1 + usize::from(off && unplugged);
            assert_eq!(n.writes.len(), writes, "{case:?}");
            assert_eq!(n.writes[writes - 1].1, v1, "{case:?}");
            n.confirm();
            n.advance(60_000);
            assert!(!n.m.user_write_pending(), "{case:?}");
            assert_eq!(n.writes.len(), writes, "{case:?}");
            assert_eq!(n.flash[&(RecordKey::User as u8)], v1, "{case:?}");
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
        let mut changes = 0;
        let mut count = |n: &Nova, changes: &mut usize| {
            let value = value_of(n);
            *changes += usize::from(value != last);
            last = value;
        };
        for (command, wait_10_s) in steps {
            match command {
                Some(Some(s)) => n.set_limit(LimitValue::DurationS(s)),
                Some(None) => n.command(Command::ClearSessionLimit),
                None => {}
            }
            count(&n, &mut changes);
            for _ in 0..wait_10_s {
                n.advance(10_000);
                count(&n, &mut changes);
            }
        }
        prop_assert!(n.writes.len() <= changes, "{} writes, {changes} changes", n.writes.len());
    }
}
