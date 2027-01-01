//! Spec `config` scenarios of task group 3 (change `m1-config`): the sans-IO manager
//! (design D1, D4, D6, D8) driven against a real `Charger`, a fake controller and a
//! `BTreeMap` flash. L1.
//!
//! Oracles: stored bytes are compared with records built by the independent builders of
//! `common` (own CRC, own postcard encoding); charger behaviour is read from the fake
//! controller, the frames sent and the charger state, never from the manager.
#[path = "../../evse-core/tests/charger_support/mod.rs"]
mod charger_support;
mod common;
#[path = "../../rapi/tests/link_support/mod.rs"]
mod link_support;

use std::collections::{BTreeMap, BTreeSet};

use charger_support::ChargerHarness;
use common::*;
use config::{
    validate_system, Completion, ConfigManager, Credentials, InputVerifier, InstallerTicket,
    MqttMeasurements, Op, OpResult, Pages, PinRecord, PinStatus, RecordKey, RecordStatus, Secret,
    StageError, Step, SystemConfig, SystemInput, VehicleSettings, LOST_CREDENTIALS_RESET_ORDER,
    RESET_ORDER, RETRY_MS,
};
use evse_core::charger::{ChargeStatus, Command, Mode, PauseCause, UserSettings, WakeOptions};
use evse_core::constraints::{ControllerTarget, Gate};
use link_support::FakeController;

const DEVICE_ID: [u8; 3] = [0xa1, 0xb2, 0xc3];

type Flash = BTreeMap<u8, Vec<u8>>;

#[derive(Clone, Debug)]
struct Attempt {
    at_ms: u64,
    key: RecordKey,
    /// `None` for an erase.
    bytes: Option<Vec<u8>>,
    ok: bool,
}

/// Nova: flash, manager, charger and controller; the flash writer and the installer
/// applier are simulated inline (completions are applied at once).
struct Nova {
    flash: Flash,
    m: ConfigManager,
    h: ChargerHarness,
    /// Writes and erases of these keys fail.
    failing: BTreeSet<u8>,
    attempts: Vec<Attempt>,
    completions: Vec<(u64, Completion)>,
}

fn flash_of(records: &[(RecordKey, Vec<u8>)]) -> Flash {
    records.iter().map(|(k, b)| (*k as u8, b.clone())).collect()
}

fn load(flash: &Flash) -> ConfigManager {
    let keys: Vec<(RecordKey, &[u8])> = flash
        .iter()
        .map(|(k, b)| (RecordKey::from_u8(*k).expect("known key"), b.as_slice()))
        .collect();
    ConfigManager::load(&keys, DEVICE_ID)
}

/// A commissioned, claimed unit: installer `max_ma`, user Normal at `user_ma`.
fn commissioned(max_ma: u32, user_ma: u32) -> Flash {
    flash_of(&[
        (RecordKey::User, user_bytes(false, user_ma, None)),
        (RecordKey::Installer, installer_bytes(max_ma)),
        (RecordKey::Credentials, credentials_bytes(0xA5, 0x5A)),
    ])
}

/// Fresh (no installer record) but claimed: commissioning is allowed.
fn claimed_fresh() -> Flash {
    flash_of(&[(RecordKey::Credentials, credentials_bytes(0xA5, 0x5A))])
}

/// The operation `poll_write` starts now (panics on a report or nothing due).
fn run(m: &mut ConfigManager, now: u64) -> Op {
    match m.poll_write(now) {
        Some(Step::Run(op)) => op,
        other => panic!("expected an operation, got {other:?}"),
    }
}

fn corrupt(mut bytes: Vec<u8>) -> Vec<u8> {
    let i = bytes.len() / 2;
    bytes[i] ^= 0x01;
    bytes
}

impl Nova {
    /// Boot from `flash` at `now`, with `ctl` (which keeps running across Nova restarts).
    fn boot_at(flash: Flash, ctl: FakeController, now: u64) -> Nova {
        let m = load(&flash);
        let mut h = ChargerHarness::new(m.charger_config(), m.boot_settings(), ctl);
        h.now = now;
        h.nova_start_ms = now;
        h.ctl.tick(now);
        h.start();
        let mut n = Nova {
            flash,
            m,
            h,
            failing: BTreeSet::new(),
            attempts: Vec::new(),
            completions: Vec::new(),
        };
        n.flush();
        n
    }

    fn boot(flash: Flash, ctl: FakeController) -> Nova {
        Nova::boot_at(flash, ctl, 0)
    }

    /// Power cut: whatever was not written is lost; Nova boots again from the flash.
    fn power_cut(self) -> Nova {
        let now = self.h.now;
        Nova::boot_at(self.flash, self.h.ctl, now)
    }

    fn now(&self) -> u64 {
        self.h.now
    }

    fn settings(&self) -> UserSettings {
        self.h.ch.state(self.h.now).settings
    }

    fn observe(&mut self) {
        let s = self.settings();
        // As the firmware does, from one published state.
        if self.h.ch.settings_asked() {
            self.m.user_settings_asked();
        }
        let start = self.h.ch.start_given();
        self.m.observe_user(self.h.now, &s, None, start);
    }

    /// Run every operation due now: the firmware flash-writer loop.
    fn flush(&mut self) {
        self.observe();
        for _ in 0..100 {
            let now = self.h.now;
            let op = match self.m.poll_write(now) {
                Some(Step::History(op)) => panic!("no history here: {op:?}"),
                Some(Step::Certificate(op)) => panic!("no certificate here: {op:?}"),
                None => return,
                Some(Step::Report(c)) => {
                    self.completions.push((now, c));
                    self.apply(c);
                    continue;
                }
                Some(Step::Run(op)) => op,
            };
            let key = op.key();
            let ok = !self.failing.contains(&(key as u8));
            let bytes = match &op {
                Op::Write { bytes, .. } => Some(bytes.to_vec()),
                Op::Erase { .. } => None,
            };
            if ok {
                match &bytes {
                    Some(b) => self.flash.insert(key as u8, b.clone()),
                    None => self.flash.remove(&(key as u8)),
                };
            }
            self.attempts.push(Attempt {
                at_ms: now,
                key,
                bytes,
                ok,
            });
            if let Some(c) = self.m.done(now, key, OpResult::unlatched(ok)) {
                self.completions.push((now, c));
                self.apply(c);
            }
            self.observe();
        }
        panic!("more than 100 flash operations at {} ms", self.h.now);
    }

    /// The installer applier, with an immediate core reply (`m1-api-v1` D3).
    fn apply(&mut self, c: Completion) {
        match c {
            Completion::InstallerStored {
                max_ma,
                phases,
                commissioning,
                ..
            } => {
                self.h.set_installer(max_ma, phases);
                if commissioning {
                    self.h
                        .command(Command::SetPermanentLimit { limit_ma: max_ma })
                        .expect("the new maximum is a valid limit");
                }
            }
            Completion::InstallerUnsaved { max_ma, phases, .. } => {
                self.h.set_installer(max_ma, phases)
            }
            _ => {}
        }
    }

    /// Advance in 100 ms steps, running the flash writer after each.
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

    fn stage_installer(&mut self, max_ma: u32) -> InstallerTicket {
        self.stage_installer_phases(max_ma, 1)
    }

    fn stage_installer_phases(&mut self, max_ma: u32, phases: u8) -> InstallerTicket {
        let now = self.h.now;
        let ticket = self
            .m
            .stage_installer(now, max_ma, phases)
            .expect("valid maximum");
        self.flush();
        ticket
    }

    /// The completion of `ticket`'s job, if delivered (never more than one).
    fn verdict(&self, ticket: InstallerTicket) -> Option<Completion> {
        let ours = |c: &Completion| match c {
            Completion::InstallerStored { ticket: t, .. }
            | Completion::InstallerUnsaved { ticket: t, .. } => *t == Some(ticket),
            Completion::InstallerRefused { ticket: t, .. } => *t == ticket,
            _ => false,
        };
        let mut it = self.completions.iter().map(|c| c.1).filter(ours);
        let first = it.next();
        assert!(it.next().is_none(), "one completion per ticket");
        first
    }

    fn user_writes(&self, from_ms: u64) -> Vec<&Attempt> {
        self.attempts
            .iter()
            .filter(|a| a.key == RecordKey::User && a.at_ms >= from_ms)
            .collect()
    }

    fn stored(&self, key: RecordKey) -> Option<&Vec<u8>> {
        self.flash.get(&(key as u8))
    }

    fn closed(&self, gate: Gate) -> bool {
        self.h.ch.state(self.h.now).closed.contains(gate)
    }
}

/// Mode byte of an encoded user record: right after key and version (varint 0 or 1).
fn stored_mode_off(bytes: &[u8]) -> bool {
    bytes[2] == 1
}

fn connected() -> FakeController {
    let mut ctl = FakeController::charging_v9();
    ctl.state = 0x02;
    ctl.awake_state = 0x02;
    ctl
}

// ---- 3.1 load and fail-safes (design D4) ----

#[test]
fn scenario_fresh_unit_does_not_charge() {
    let mut n = Nova::boot(Flash::new(), connected());
    n.advance(10_000);
    assert!(n.closed(Gate::InstallerConfigInvalid));
    assert_eq!(n.h.ch.state(n.now()).requested, ControllerTarget::Pause);
    assert_ne!(n.h.ctl.state, 0x03, "never charging");
    for s in &n.h.sent {
        assert!(!matches!(s.body.as_str(), "FE" | "SB"), "{}", s.body);
    }
    assert!(!n.m.is_commissioned());
    assert_eq!(n.m.pin_status(), PinStatus::Unclaimed);
    assert_eq!(
        n.m.warnings(),
        config::Warnings {
            ap_password_default: true,
            ..Default::default()
        }
    );
    let settings = n.settings();
    assert_eq!(
        (settings.mode, settings.permanent_ma),
        (Mode::Normal, 6_000)
    );
}

#[test]
fn scenario_unreadable_user_record() {
    let mut flash = commissioned(32_000, 16_000);
    flash.insert(1, corrupt(user_bytes(false, 16_000, None)));
    let mut n = Nova::boot(flash, FakeController::charging_v9());
    assert_eq!(
        n.settings(),
        UserSettings {
            mode: Mode::Off,
            permanent_ma: 6_000,
            temporary: None
        }
    );
    assert!(n.m.warnings().user_settings_lost);
    assert!(matches!(
        n.m.boot_status(RecordKey::User),
        RecordStatus::Unreadable(_)
    ));
    n.advance(5_000);
    assert_eq!(n.h.ctl.state, 0xFE, "charging paused");
    // The fail-safe replaces the unreadable record within 1000 ms of the start.
    let w = n.user_writes(0);
    assert!(w[0].at_ms <= 1_000);
    assert_eq!(
        n.stored(RecordKey::User),
        Some(&user_bytes(true, 6_000, None))
    );
}

#[test]
fn scenario_missing_user_record_on_a_commissioned_unit() {
    let mut flash = commissioned(32_000, 16_000);
    flash.remove(&1);
    let n = Nova::boot(flash, FakeController::idle_v9());
    let s = n.settings();
    assert_eq!(
        (s.mode, s.permanent_ma, s.temporary),
        (Mode::Off, 6_000, None)
    );
    assert!(n.m.warnings().user_settings_lost);
    assert_eq!(n.m.boot_status(RecordKey::User), RecordStatus::Absent);
}

#[test]
fn scenario_unreadable_installer_record_while_charging() {
    let mut flash = commissioned(32_000, 32_000);
    flash.insert(2, corrupt(installer_bytes(32_000)));
    let mut n = Nova::boot(flash, FakeController::charging_v9());
    n.advance(5_000);
    assert_eq!(n.h.ctl.state, 0xFE, "the charge is paused");
    assert!(n.closed(Gate::InstallerConfigInvalid));
    assert_eq!(
        n.h.ch.state(n.now()).status,
        ChargeStatus::Paused {
            cause: PauseCause::Gate
        }
    );
    assert!(n.m.warnings().installer_unreadable);
    assert!(n.m.is_commissioned(), "present, so not fresh");
    assert_eq!(n.m.pin_status(), PinStatus::Claimed);
}

/// Manager half of spec "Corrupted byte" (codec half: `codec_corrupted_byte`).
#[test]
fn scenario_corrupted_byte() {
    let good = installer_bytes(32_000);
    for i in 0..good.len() {
        let mut flash = commissioned(32_000, 16_000);
        let mut bad = good.clone();
        bad[i] ^= 0x80;
        flash.insert(2, bad);
        let m = load(&flash);
        assert!(m.warnings().installer_unreadable, "byte {i}");
        assert_eq!(m.charger_config().installer_max_ma, 0, "byte {i}");
    }
}

// ---- a user record of a newer format (m6-github-update 2.7) ----

/// Mode Scheduled at 20000 mA with night slots, as this format and the next one store it.
fn scheduled() -> Vec<u8> {
    user_schedule_bytes(3, 20_000, None, &ScheduleFields::nights())
}

fn newer(record: &[u8]) -> Vec<u8> {
    let version = config::current_version(RecordKey::User) + 1;
    envelope(1, version, payload_of(record))
}

/// A commissioned unit whose user record is [`scheduled`], of a newer format, just booted with a car
/// that waits to charge.
fn on_a_newer_user_record() -> Nova {
    let mut flash = commissioned(32_000, 16_000);
    flash.insert(1, newer(&scheduled()));
    let n = Nova::boot(flash, FakeController::charging_v9());
    assert_eq!(
        n.m.boot_status(RecordKey::User),
        RecordStatus::Unreadable(config::DecodeError::NewerVersion(0x81))
    );
    assert!(n.m.warnings().user_settings_lost);
    n
}

/// Manager half of spec "Record from a newer firmware": left alone by an image that is not confirmed,
/// over a restart too, and read whole by the newer image; no charge meanwhile.
#[test]
fn scenario_record_from_a_newer_firmware() {
    let mut n = on_a_newer_user_record();
    for _ in 0..2 {
        n.advance(120_000);
        let settings = n.settings();
        assert_eq!((settings.mode, settings.permanent_ma), (Mode::Off, 6_000));
        assert_ne!(n.h.ctl.state, 0x03, "no charge");
        assert!(n.attempts.is_empty(), "{:?}", n.attempts);
        assert!(!n.m.user_write_due(n.now()) && !n.m.user_write_pending());
        assert_eq!(n.stored(RecordKey::User), Some(&newer(&scheduled())));
        n = n.power_cut();
    }
    // The newer image reads the same content: here this one, with the version it knows.
    let mut flash = n.flash;
    flash.insert(1, stored(1, payload_of(&flash[&1])));
    let m = load(&flash);
    assert_eq!(m.boot_settings().mode, Mode::Scheduled);
    assert_eq!(m.boot_settings().permanent_ma, 20_000);
    assert_eq!(Some(*m.schedule()), ScheduleFields::nights().value());
}

/// Every command about the stored settings is stored at once, the ones that ask for what the
/// fail-safe values already are included: an Off above all.
#[test]
fn a_command_over_a_newer_user_record_is_stored() {
    let commands = [
        (Command::SetMode(Mode::Off), user_bytes(true, 6_000, None)),
        (
            Command::SetPermanentLimit { limit_ma: 6_000 },
            user_bytes(true, 6_000, None),
        ),
        (
            Command::SetPermanentLimit { limit_ma: 10_000 },
            user_bytes(true, 10_000, None),
        ),
        (Command::ClearTemporaryLimit, user_bytes(true, 6_000, None)),
        (Command::ClearSessionLimit, user_bytes(true, 6_000, None)),
        (
            Command::SetMode(Mode::Normal),
            user_bytes(false, 6_000, None),
        ),
    ];
    for (command, record) in commands {
        let mut n = on_a_newer_user_record();
        n.advance(5_000);
        n.command(command);
        assert_eq!(n.stored(RecordKey::User), Some(&record), "{command:?}");
        n.advance(60_000);
        assert_eq!(n.attempts.len(), 1, "{command:?}: once");
        // What the newer image reads too, which knows the format of this one.
        assert_eq!(load(&n.flash).boot_settings(), n.settings());
    }
}

/// A command for the moment only is stored by no image, so it changes nothing here.
#[test]
fn a_pause_over_a_newer_user_record_leaves_it() {
    let mut n = on_a_newer_user_record();
    n.command(Command::Pause);
    n.command(Command::StopBoost);
    n.advance(60_000);
    assert!(n.attempts.is_empty());
}

/// The option "manual start" turned on with a car there gives it a start, without a command about the
/// stored settings: the record is left, and a restart does not wait. The start is stored with the
/// first change asked for.
#[test]
fn a_start_over_a_newer_user_record_leaves_it() {
    let mut n = on_a_newer_user_record();
    n.advance(5_000);
    n.h.ch.set_wake_options(WakeOptions {
        manual_start: true,
        ..WakeOptions::default()
    });
    n.advance(60_000);
    assert!(n.h.ch.start_given() && !n.h.ch.settings_asked());
    assert!(n.attempts.is_empty(), "{:?}", n.attempts);
    assert!(!n.m.user_write_due(n.now()));
    n.command(Command::SetMode(Mode::Off));
    assert_eq!(n.attempts.len(), 1);
    assert!(load(&n.flash).boot_start_given());
}

/// A restart right after the Off waits for its store, and one that fails is tried again, back to the
/// fail-safe values or not.
#[test]
fn an_off_over_a_newer_user_record_survives_failures() {
    let mut n = on_a_newer_user_record();
    n.failing.insert(1);
    n.command(Command::SetMode(Mode::Normal));
    assert_eq!(n.attempts.len(), 1);
    n.command(Command::SetMode(Mode::Off));
    assert!(n.m.user_write_due(n.now()), "the restart waits");
    n.advance(5_000);
    assert_eq!(n.stored(RecordKey::User), Some(&newer(&scheduled())));
    assert!(n.m.warnings().settings_not_saved);
    n.failing.clear();
    n.advance(RETRY_MS);
    let off = user_bytes(true, 6_000, None);
    assert_eq!(n.stored(RecordKey::User), Some(&off));

    // By the difference alone, before the manager is told of a command.
    let mut flash = commissioned(32_000, 16_000);
    flash.insert(1, newer(&scheduled()));
    let mut m = load(&flash);
    let careful = m.boot_settings();
    let normal = UserSettings {
        mode: Mode::Normal,
        ..careful
    };
    m.observe_user(0, &normal, None, false);
    run(&mut m, 0);
    m.done(0, RecordKey::User, OpResult::unlatched(false));
    m.observe_user(10, &careful, None, false);
    let Op::Write { bytes, .. } = run(&mut m, RETRY_MS) else {
        panic!("the Off is written")
    };
    assert_eq!(bytes.to_vec(), off);
}

/// The schedule is a change of the user too, the one in force included.
#[test]
fn a_schedule_over_a_newer_user_record_is_stored() {
    let nights = ScheduleFields::nights();
    for schedule in [nights, ScheduleFields::default()] {
        let mut n = on_a_newer_user_record();
        let now = n.now();
        let value = schedule.value().expect("valid");
        n.m.set_schedule(now, &value).expect("accepted");
        n.advance(30_000);
        let stored = n.stored(RecordKey::User).expect("a record");
        assert_eq!(stored, &user_schedule_bytes(1, 6_000, None, &schedule));
    }
}

/// With nothing to go back to, the record is replaced by itself, as an unreadable one.
#[test]
fn a_confirmed_image_replaces_a_newer_user_record() {
    let mut n = on_a_newer_user_record();
    n.advance(5_000);
    assert!(n.attempts.is_empty());
    n.m.image_confirmed();
    n.advance(100);
    assert_eq!(
        n.stored(RecordKey::User),
        Some(&user_bytes(true, 6_000, None))
    );
}

/// A damaged record is no record of a newer image: replaced at once, as before.
#[test]
fn a_damaged_user_record_is_still_replaced_at_once() {
    let mut flash = commissioned(32_000, 16_000);
    flash.insert(1, corrupt(newer(&scheduled())));
    let n = Nova::boot(flash, FakeController::idle_v9());
    let off = user_bytes(true, 6_000, None);
    assert_eq!(n.stored(RecordKey::User), Some(&off));
}

/// The installer record is of a newer format too: no current, nothing written by itself, limits
/// refused, and an Off is stored.
#[test]
fn newer_user_and_installer_records_are_both_left() {
    let mut flash = commissioned(32_000, 16_000);
    flash.insert(1, newer(&scheduled()));
    let installer = envelope(2, 0x81, payload_of(&installer_bytes(32_000)));
    flash.insert(2, installer.clone());
    let mut n = Nova::boot(flash, FakeController::charging_v9());
    n.advance(60_000);
    assert!(n.attempts.is_empty(), "{:?}", n.attempts);
    assert!(n.closed(Gate::InstallerConfigInvalid));
    assert_ne!(n.h.ctl.state, 0x03, "no charge");
    let now = n.now();
    assert_eq!(
        n.m.stage_installer(now, 32_000, 1).err(),
        Some(StageError::ImageNotConfirmed)
    );
    n.command(Command::SetMode(Mode::Off));
    assert_eq!(
        n.stored(RecordKey::User),
        Some(&user_bytes(true, 6_000, None))
    );
    assert_eq!(n.stored(RecordKey::Installer), Some(&installer));
}

/// A factory reset erases it.
#[test]
fn a_factory_reset_over_a_newer_user_record() {
    let mut n = on_a_newer_user_record();
    let now = n.now();
    n.m.factory_reset(now);
    n.advance(5_000);
    assert!(n.m.reset_complete());
    assert!(n.flash.is_empty());
}

#[test]
fn scenario_corrupted_credentials_on_a_commissioned_unit() {
    let mut flash = commissioned(32_000, 32_000);
    flash.insert(4, corrupt(credentials_bytes(0xA5, 0x5A)));
    let mut n = Nova::boot(flash, FakeController::charging_v9());
    assert_eq!(n.m.pin_status(), PinStatus::RecoveryRequired);
    let first_pin = Credentials {
        installer_pin: PinRecord {
            alg: 1,
            iterations: 10_000,
            salt: [1; 16],
            hash: [2; 32],
        },
        open_pages: Pages::DEFAULT,
    };
    assert_eq!(
        n.m.stage_credentials(first_pin),
        Err(StageError::RecoveryRequired)
    );
    n.advance(5_000);
    assert_eq!(n.h.ctl.state, 0x03, "charging continues");
    let st = n.h.ch.state(n.now());
    assert!(st.closed.is_empty());
    assert_eq!(st.permitted_ma, 32_000);
    assert!(n.attempts.iter().all(|a| a.key != RecordKey::Credentials));
}

#[test]
fn scenario_credentials_missing_on_a_commissioned_unit() {
    let mut flash = commissioned(32_000, 32_000);
    flash.remove(&4);
    let m = load(&flash);
    assert_eq!(m.pin_status(), PinStatus::RecoveryRequired);
    // Without an installer record, missing credentials mean unclaimed.
    flash.remove(&2);
    assert_eq!(load(&flash).pin_status(), PinStatus::Unclaimed);
    // Unreadable credentials are recovery even on a fresh unit.
    flash.insert(4, corrupt(credentials_bytes(1, 2)));
    assert_eq!(load(&flash).pin_status(), PinStatus::RecoveryRequired);
}

#[test]
fn system_record_absent_or_unreadable_gives_the_fail_safe() {
    for (bytes, warned) in [(None, false), (Some(vec![3, 1, 0, 0, 0, 0]), true)] {
        let mut flash = commissioned(32_000, 32_000);
        if let Some(b) = bytes {
            flash.insert(3, b);
        }
        let m = load(&flash);
        let s = m.system();
        assert_eq!(s.hostname.as_str(), "nova-a1b2c3");
        assert_eq!(s.sntp_server.as_str(), "pool.ntp.org");
        assert_eq!(s.wifi_ssid.as_str(), "");
        assert!(!s.wifi_psk.is_set());
        assert_eq!(m.charger_config().link.voltage_mv, 230_000);
        assert_eq!(m.warnings().system_unreadable, warned);
    }
}

/// Manager half of spec "Installer maximum too high": nothing is stored.
#[test]
fn scenario_installer_maximum_too_high() {
    let mut n = Nova::boot(commissioned(32_000, 32_000), FakeController::idle_v9());
    let before = n.flash.clone();
    let now = n.now();
    assert!(matches!(
        n.m.stage_installer(now, 100_000, 1),
        Err(StageError::Invalid(config::FieldError {
            field: "max_current_ma",
            ..
        }))
    ));
    n.advance(2_000);
    assert_eq!(n.flash, before);
    assert_eq!(n.h.ch.config().installer_max_ma, 32_000);
}

// ---- 3.2 user settings persistence (design D6) ----

#[test]
fn scenario_limit_restored_after_restart() {
    let mut n = Nova::boot(commissioned(32_000, 32_000), FakeController::idle_v9());
    n.advance(1_000);
    let t0 = n.now();
    n.command(Command::SetPermanentLimit { limit_ma: 10_000 });
    n.advance(29_900);
    assert!(n.user_writes(t0).is_empty(), "coalesced for 30000 ms");
    n.advance(100);
    assert_eq!(
        n.stored(RecordKey::User),
        Some(&user_bytes(false, 10_000, None))
    );
    let n = n.power_cut();
    assert_eq!(n.settings().permanent_ma, 10_000);
    assert_eq!(n.h.ch.state(n.now()).user_limit_ma, 10_000);
}

#[test]
fn scenario_mode_stored_promptly() {
    let mut n = Nova::boot(commissioned(32_000, 32_000), FakeController::idle_v9());
    n.advance(20_000);
    // Off, Normal, Off within 300 ms: the last Normal is rate-limited, the Off is not.
    n.command(Command::SetMode(Mode::Off));
    n.advance(100);
    n.command(Command::SetMode(Mode::Normal));
    n.advance(100);
    n.command(Command::SetMode(Mode::Normal));
    n.command(Command::SetMode(Mode::Off));
    n.advance(100);
    n.command(Command::SetMode(Mode::Normal));
    n.advance(100);
    let t_off = n.now();
    n.command(Command::SetMode(Mode::Off));
    n.advance(1_000);
    assert!(stored_mode_off(n.stored(RecordKey::User).unwrap()));
    assert!(n
        .user_writes(t_off)
        .iter()
        .all(|w| w.at_ms <= t_off + 1_000));
    n.advance(500);
    let n = n.power_cut();
    assert_eq!(n.settings().mode, Mode::Off);
}

#[test]
fn scenario_automation_tracking_a_limit() {
    let mut n = Nova::boot(commissioned(32_000, 32_000), FakeController::idle_v9());
    n.advance(1_000);
    let t0 = n.now();
    let mut latest = 0;
    for i in 0..600u32 {
        latest = 8_000 + (i % 20) * 1_000;
        n.command(Command::SetPermanentLimit { limit_ma: latest });
        n.advance(1_000);
    }
    n.advance(30_000);
    let writes = n.user_writes(t0);
    assert!(writes.len() <= 21, "{} user writes", writes.len());
    assert_eq!(
        writes.last().unwrap().bytes.as_ref(),
        Some(&user_bytes(false, latest, None))
    );
    assert_eq!(
        n.stored(RecordKey::User),
        Some(&user_bytes(false, latest, None))
    );
}

#[test]
fn scenario_mode_toggling_flood() {
    let mut n = Nova::boot(commissioned(32_000, 32_000), FakeController::idle_v9());
    n.advance(1_000);
    let t0 = n.now();
    let mut off = false;
    while n.now() < t0 + 60_000 {
        off = !off;
        n.command(Command::SetMode(if off { Mode::Off } else { Mode::Normal }));
        n.advance(100);
    }
    if !off {
        n.command(Command::SetMode(Mode::Off));
    }
    let last_change = n.now();
    n.advance(1_000);
    assert!(stored_mode_off(n.stored(RecordKey::User).unwrap()));
    n.advance(20_000);
    let writes = n.user_writes(t0);
    assert!(writes.len() <= 15, "{} user writes", writes.len());
    let offs = writes
        .iter()
        .filter(|w| stored_mode_off(w.bytes.as_ref().unwrap()))
        .count();
    assert!(
        offs <= writes.len() - offs + 1,
        "{offs} Off writes of {}",
        writes.len()
    );
    assert!(writes.iter().all(|w| w.at_ms <= last_change + 1_000));
}

#[test]
fn scenario_change_survives_a_dropped_event() {
    let mut n = Nova::boot(commissioned(32_000, 32_000), FakeController::idle_v9());
    n.advance(1_000);
    n.h.drain = false;
    n.h.command(Command::SetMode(Mode::Off)).unwrap();
    for i in 0..40u32 {
        n.h.command(Command::SetPermanentLimit {
            limit_ma: 7_000 + i * 100,
        })
        .unwrap();
    }
    let st = n.h.ch.state(n.now());
    assert!(st.events_dropped > 0, "the event queue overflowed");
    n.flush();
    assert!(stored_mode_off(n.stored(RecordKey::User).unwrap()));
}

#[test]
fn scenario_write_recovers() {
    let mut n = Nova::boot(commissioned(32_000, 32_000), FakeController::idle_v9());
    n.advance(1_000);
    n.failing.insert(RecordKey::User as u8);
    let t0 = n.now();
    n.command(Command::SetMode(Mode::Off));
    assert!(n.m.warnings().settings_not_saved);
    n.command(Command::SetPermanentLimit { limit_ma: 12_000 });
    n.advance(500);
    n.failing.clear();
    n.advance(1_000);
    let w = n.user_writes(t0);
    assert_eq!(w.iter().filter(|a| !a.ok).count(), 1, "{w:?}");
    assert!(w[1].ok && w[1].at_ms - w[0].at_ms <= RETRY_MS);
    assert_eq!(
        n.stored(RecordKey::User),
        Some(&user_bytes(true, 12_000, None))
    );
    assert!(!n.m.warnings().settings_not_saved);
}

/// Review fix: "settings not saved" stays exposed while the retry is in flight (the
/// candidate then equals the in-flight value) and clears only on a successful `done`.
#[test]
fn settings_not_saved_stays_until_the_retry_write_succeeds() {
    let mut n = Nova::boot(commissioned(32_000, 32_000), FakeController::idle_v9());
    n.advance(1_000);
    n.failing.insert(RecordKey::User as u8);
    n.command(Command::SetMode(Mode::Off));
    assert!(n.m.warnings().settings_not_saved);
    n.failing.clear();
    // Step by hand until the retry write starts, without completing it.
    let mut op = None;
    for _ in 0..30 {
        n.h.advance(100);
        n.observe();
        if let Some(Step::Run(o)) = n.m.poll_write(n.now()) {
            op = Some(o);
            break;
        }
    }
    let op = op.expect("the retry starts");
    assert_eq!(op.key(), RecordKey::User);
    assert!(n.m.warnings().settings_not_saved, "write in flight");
    n.observe();
    assert!(n.m.warnings().settings_not_saved, "still in flight");
    n.m.done(n.now(), RecordKey::User, OpResult::unlatched(true));
    assert!(!n.m.warnings().settings_not_saved);
}

#[test]
fn failed_user_writes_are_retried_every_second() {
    let mut n = Nova::boot(commissioned(32_000, 32_000), FakeController::idle_v9());
    n.advance(1_000);
    n.failing.insert(RecordKey::User as u8);
    let t0 = n.now();
    n.command(Command::SetPermanentLimit { limit_ma: 12_000 });
    n.advance(35_000);
    let w = n.user_writes(t0);
    assert!(w.len() >= 5);
    for pair in w.windows(2) {
        assert!(pair[1].at_ms - pair[0].at_ms <= RETRY_MS, "{pair:?}");
    }
    assert!(n.m.warnings().settings_not_saved);
}

/// A new `Charger` restarts `settings_rev` at 0: the value reference still sees the change.
#[test]
fn settings_rev_restart_with_changed_values_still_writes() {
    let flash = commissioned(32_000, 16_000);
    let mut m = load(&flash);
    let changed = UserSettings {
        mode: Mode::Normal,
        permanent_ma: 20_000,
        temporary: None,
    };
    let ch = evse_core::charger::Charger::new(m.charger_config(), changed);
    assert_eq!(ch.state(0).settings_rev, 0);
    m.observe_user(0, &ch.state(0).settings, None, false);
    assert!(m.poll_write(29_999).is_none());
    let Op::Write { key, bytes } = run(&mut m, 30_000) else {
        panic!("a write is due")
    };
    assert_eq!(key, RecordKey::User);
    assert_eq!(bytes.to_vec(), user_bytes(false, 20_000, None));
}

// ---- 3.3 installer, system, credentials (design D4, D6) ----

#[test]
fn scenario_commissioning_opens_the_gate() {
    let mut n = Nova::boot(claimed_fresh(), connected());
    n.advance(2_000);
    assert!(n.closed(Gate::InstallerConfigInvalid));
    let from = n.attempts.len();
    let t0 = n.now();
    let ticket = n.stage_installer(32_000);
    assert_eq!(
        n.verdict(ticket),
        Some(Completion::InstallerStored {
            ticket: Some(ticket),
            max_ma: 32_000,
            phases: 1,
            commissioning: true
        })
    );
    let order: Vec<_> = n.attempts[from..].iter().map(|a| a.key).collect();
    assert_eq!(order, [RecordKey::User, RecordKey::Installer]);
    assert_eq!(
        n.attempts[from].bytes.as_ref(),
        Some(&user_bytes(false, 32_000, None))
    );
    assert_eq!(
        n.attempts[from + 1].bytes.as_ref(),
        Some(&installer_bytes(32_000))
    );
    assert!(!n.closed(Gate::InstallerConfigInvalid), "the gate opens");
    assert!(n.m.is_commissioned());
    n.advance(30_000);
    assert_eq!(n.settings().permanent_ma, 32_000);
    assert_eq!(
        n.stored(RecordKey::User),
        Some(&user_bytes(false, 32_000, None))
    );
    assert_eq!(n.user_writes(t0).len(), 1, "6000 mA is never written back");
    // The closed gate had paused the controller; it resumes after the 60 s dwell.
    assert_eq!(n.h.ctl.state, 0xFE);
    n.advance(40_000);
    let fe = n.h.sent.iter().find(|s| s.body == "FE" && s.at_ms >= t0);
    let fe_at = fe.expect("resumed").at_ms;
    assert!((t0 + 30_000..=t0 + 40_000).contains(&fe_at), "{fe_at}");
    assert_eq!(n.h.ctl.state, 0x02, "awake, vehicle connected");
    assert_eq!(
        n.h.ch.state(n.now()).requested,
        ControllerTarget::Run { current_a: 32 }
    );
}

#[test]
fn scenario_power_cut_during_commissioning() {
    let mut n = Nova::boot(claimed_fresh(), FakeController::idle_v9());
    n.advance(2_000);
    let now = n.now();
    n.m.stage_installer(now, 32_000, 1).unwrap();
    // The flash writer stores the user record, then power fails before the installer one.
    let Op::Write { key, bytes } = run(&mut n.m, now) else {
        panic!("user record first")
    };
    assert_eq!(key, RecordKey::User);
    n.flash.insert(1, bytes.to_vec());
    assert_eq!(n.m.done(now, key, OpResult::unlatched(true)), None);
    assert_eq!(run(&mut n.m, now).key(), RecordKey::Installer);
    let mut n = n.power_cut();
    assert!(!n.m.is_commissioned(), "fresh");
    assert!(n.closed(Gate::InstallerConfigInvalid));
    assert_eq!(n.m.pin_status(), PinStatus::Claimed);
    n.stage_installer(32_000);
    assert_eq!(
        n.stored(RecordKey::Installer),
        Some(&installer_bytes(32_000))
    );
    assert!(!n.closed(Gate::InstallerConfigInvalid));
}

#[test]
fn scenario_installer_lowers_the_maximum() {
    let mut n = Nova::boot(commissioned(32_000, 32_000), FakeController::charging_v9());
    n.advance(5_000);
    assert_eq!(n.h.ctl.capacity_a, 32);
    let from = n.h.sent.len();
    let t0 = n.now();
    n.stage_installer(16_000);
    let control = n.h.control_frames_from(from);
    assert_eq!(control.first().copied(), Some("SC 16 V"), "{control:?}");
    assert_eq!(n.h.ctl.capacity_a, 16);
    n.advance(30_000);
    assert_eq!(
        n.stored(RecordKey::User),
        Some(&user_bytes(false, 16_000, None))
    );
    assert!(n.user_writes(t0).iter().all(|w| w.at_ms >= t0 + 30_000));
}

#[test]
fn scenario_storage_failure_on_an_installer_increase() {
    let mut n = Nova::boot(commissioned(16_000, 16_000), FakeController::idle_v9());
    n.advance(1_000);
    n.failing.insert(RecordKey::Installer as u8);
    let ticket = n.stage_installer(32_000);
    assert_eq!(
        n.verdict(ticket),
        Some(Completion::InstallerRefused {
            ticket,
            max_ma: 32_000
        })
    );
    n.advance(5_000);
    assert_eq!(n.h.ch.config().installer_max_ma, 16_000);
    assert_eq!(
        n.stored(RecordKey::Installer),
        Some(&installer_bytes(16_000))
    );
    let tries = n.attempts.iter().filter(|a| a.key == RecordKey::Installer);
    assert_eq!(tries.count(), 1, "not retried");
    assert!(!n.m.warnings().installer_not_saved);
}

#[test]
fn scenario_storage_failure_on_an_installer_decrease() {
    let mut n = Nova::boot(commissioned(32_000, 32_000), FakeController::charging_v9());
    n.advance(5_000);
    n.failing.insert(RecordKey::Installer as u8);
    let t0 = n.now();
    n.stage_installer(16_000);
    assert_eq!(n.h.ch.config().installer_max_ma, 16_000, "applied at once");
    assert_eq!(n.h.ctl.capacity_a, 16);
    assert!(n.m.warnings().installer_not_saved);
    n.advance(5_000);
    let tries: Vec<_> = n
        .attempts
        .iter()
        .filter(|a| a.key == RecordKey::Installer)
        .collect();
    assert!(tries.len() >= 5, "{tries:?}");
    assert_eq!(tries[0].at_ms, t0);
    for pair in tries.windows(2) {
        assert!(pair[1].at_ms - pair[0].at_ms <= RETRY_MS);
        assert_eq!(pair[1].bytes, Some(installer_bytes(16_000)));
    }
    n.failing.clear();
    n.advance(1_000);
    assert_eq!(
        n.stored(RecordKey::Installer),
        Some(&installer_bytes(16_000))
    );
    assert!(!n.m.warnings().installer_not_saved);
    assert_eq!(n.h.ch.config().installer_max_ma, 16_000);
}

#[test]
fn scenario_retry_superseded_by_a_later_change() {
    let mut n = Nova::boot(commissioned(32_000, 32_000), FakeController::idle_v9());
    n.advance(1_000);
    n.failing.insert(RecordKey::Installer as u8);
    n.stage_installer(16_000);
    n.advance(2_500);
    n.failing.clear();
    n.stage_installer(20_000);
    n.advance(5_000);
    assert_eq!(
        n.stored(RecordKey::Installer),
        Some(&installer_bytes(20_000))
    );
    assert_eq!(n.h.ch.config().installer_max_ma, 20_000);
    assert!(!n.m.warnings().installer_not_saved);
    let last = n
        .attempts
        .iter()
        .rfind(|a| a.key == RecordKey::Installer)
        .unwrap();
    assert_eq!(last.bytes, Some(installer_bytes(20_000)));
}

/// `m1-api-v1` D3 case C: running 16000 unsaved, stored 32000; 24000 is an increase
/// against 16000, so a failed write refuses it and the 16000 retry goes on.
#[test]
fn failed_increase_during_an_unsaved_decrease_keeps_retrying_the_decrease() {
    let mut n = Nova::boot(commissioned(32_000, 32_000), FakeController::idle_v9());
    n.advance(1_000);
    n.failing.insert(RecordKey::Installer as u8);
    n.stage_installer(16_000);
    n.advance(1_500);
    let ticket = n.stage_installer(24_000);
    assert_eq!(
        n.verdict(ticket),
        Some(Completion::InstallerRefused {
            ticket,
            max_ma: 24_000
        })
    );
    assert_eq!(n.h.ch.config().installer_max_ma, 16_000);
    n.advance(1_500);
    n.failing.clear();
    n.advance(1_000);
    assert_eq!(
        n.stored(RecordKey::Installer),
        Some(&installer_bytes(16_000))
    );
    assert_eq!(n.h.ch.config().installer_max_ma, 16_000);
}

#[test]
fn system_settings_are_stored_before_they_apply() {
    let mut n = Nova::boot(commissioned(32_000, 32_000), FakeController::idle_v9());
    let new = validate_system(&SystemInput {
        nominal_voltage_mv: 240_000,
        hostname: "garage",
        wifi_ssid: "HomeNet",
        wifi_psk: "correct horse",
        sntp_server: "",
        extra_host_names: &[],
    })
    .unwrap();
    n.failing.insert(RecordKey::System as u8);
    n.m.stage_system(new.clone()).unwrap();
    n.flush();
    assert_eq!(
        n.completions.last().map(|c| c.1),
        Some(Completion::SystemRefused)
    );
    assert_eq!(n.m.system().hostname.as_str(), "nova-a1b2c3");
    assert_eq!(n.stored(RecordKey::System), None);
    n.failing.clear();
    n.m.stage_system(new).unwrap();
    n.flush();
    assert_eq!(n.m.system().hostname.as_str(), "garage");
    assert_eq!(
        n.stored(RecordKey::System),
        Some(&stored(
            3,
            &system_payload(240_000, "garage", "HomeNet", "correct horse", "")
        ))
    );
    // Applies at the next restart, not to the running charger.
    assert_eq!(n.h.ch.config().link.voltage_mv, 230_000);
    let n = n.power_cut();
    assert_eq!(n.h.ch.config().link.voltage_mv, 240_000);
}

#[test]
fn credentials_are_stored_before_the_unit_is_claimed() {
    let mut n = Nova::boot(Flash::new(), FakeController::idle_v9());
    let pin = Credentials {
        installer_pin: PinRecord {
            alg: 1,
            iterations: 10_000,
            salt: [0xA5; 16],
            hash: [0x5A; 32],
        },
        open_pages: Pages::DEFAULT,
    };
    n.failing.insert(RecordKey::Credentials as u8);
    n.m.stage_credentials(pin.clone()).unwrap();
    n.flush();
    assert_eq!(n.m.pin_status(), PinStatus::Unclaimed);
    n.failing.clear();
    n.m.stage_credentials(pin).unwrap();
    n.flush();
    assert_eq!(n.m.pin_status(), PinStatus::Claimed);
    assert_eq!(
        n.stored(RecordKey::Credentials),
        Some(&credentials_bytes(0xA5, 0x5A))
    );
}

/// m3-settings-by-subject D5: the choice of open pages is stored by the store of the PIN, and goes
/// with it at a factory reset.
#[test]
fn the_open_pages_live_and_die_with_the_password() {
    let mut n = Nova::boot(commissioned(32_000, 32_000), FakeController::idle_v9());
    let open_pages = Pages::SOLAR.with(Pages::FIRMWARE);
    let choice = Credentials {
        open_pages,
        ..pin(0xA5)
    };
    n.m.stage_credentials(choice).unwrap();
    n.flush();
    let stored = |n: &Nova| {
        let bytes = n.stored(RecordKey::Credentials)?;
        Some(config::decode_credentials(bytes).unwrap().open_pages)
    };
    assert_eq!(stored(&n), Some(open_pages));
    let mut n = n.power_cut();
    assert_eq!(stored(&n), Some(open_pages));
    let now = n.now();
    n.m.factory_reset(now);
    n.flush();
    assert_eq!(stored(&n), None);
    assert_eq!(n.power_cut().m.pin_status(), PinStatus::Unclaimed);
}

#[test]
fn scenario_page_of_a_newer_image() {
    let mut flash = commissioned(32_000, 32_000);
    let known = flash[&4].clone();
    // Solar, and the highest bit, which is no page here.
    flash.insert(4, with_entries(&known, &entry(1, &varint(0x8002))));
    let m = load(&flash);
    assert_eq!(m.pin_status(), PinStatus::Claimed);
    let credentials = m.credentials().expect("readable");
    assert_eq!(credentials.open_pages, Pages::SOLAR);
    let stored = config::decode_credentials(&known).unwrap().installer_pin;
    assert_eq!(credentials.installer_pin.hash, stored.hash);
    let without_choice = load(&commissioned(32_000, 32_000));
    assert_eq!(m.warnings(), without_choice.warnings());
}

// ---- 3.4 factory reset (design D8) ----

/// Start a reset and complete `steps_done` of its operations (the Off write, then erases).
fn reset_steps(mut n: Nova, steps_done: usize) -> Nova {
    let now = n.now();
    n.m.factory_reset(now);
    for _ in 0..steps_done {
        let op = run(&mut n.m, now);
        match &op {
            Op::Write { key, bytes } => n.flash.insert(*key as u8, bytes.to_vec()),
            Op::Erase { key } => n.flash.remove(&(*key as u8)),
        };
        n.m.done(now, op.key(), OpResult::unlatched(true));
    }
    n
}

#[test]
fn scenario_reset_interrupted_after_the_installer_record() {
    let n = Nova::boot(commissioned(32_000, 32_000), FakeController::idle_v9());
    // Off, then the meter and the installer erases (`RESET_ORDER`).
    let n = reset_steps(n, 3);
    assert_eq!(n.stored(RecordKey::Installer), None);
    assert!(stored_mode_off(n.stored(RecordKey::User).unwrap()));
    let mut n = n.power_cut();
    assert!(n.closed(Gate::InstallerConfigInvalid));
    assert_eq!(
        n.m.pin_status(),
        PinStatus::Claimed,
        "the PIN is still required"
    );
    let now = n.now();
    assert!(
        n.m.stage_installer(now, 32_000, 1).is_ok(),
        "commissioning again"
    );
}

#[test]
fn scenario_reset_completed() {
    let mut n = Nova::boot(commissioned(32_000, 32_000), FakeController::idle_v9());
    let mut sys = commissioned(32_000, 32_000);
    sys.insert(3, stored(3, &system_payload(230_000, "nova", "", "", "")));
    sys.insert(5, provisioning_bytes("k7Tq-93xZ_mA"));
    n.flash = sys;
    let now = n.now();
    n.m.factory_reset(now);
    n.flush();
    let erased: Vec<_> = n
        .attempts
        .iter()
        .map(|a| (a.key, a.bytes.is_none()))
        .collect();
    assert_eq!(
        erased,
        [
            (RecordKey::User, false),
            (RecordKey::Energy, true),
            (RecordKey::Installer, true),
            (RecordKey::User, true),
            (RecordKey::System, true),
            (RecordKey::Mqtt, true),
            (RecordKey::Vehicle, true),
            (RecordKey::Rfid, true),
            (RecordKey::InputToken, true),
            (RecordKey::Provisioning, true),
            (RecordKey::Credentials, true)
        ]
    );
    assert!(n.m.reset_complete());
    assert!(n.flash.is_empty(), "no record left, provisioning included");
    assert_eq!(n.m.ap_password_for_next_start().expose(), b"openevse");
    let mut n = n.power_cut();
    assert!(
        n.m.ap_password_default_in_force(),
        "the default is in force"
    );
    assert_eq!(n.m.pin_status(), PinStatus::Unclaimed);
    n.advance(5_000);
    assert!(n.closed(Gate::InstallerConfigInvalid));
    assert_eq!(n.h.ch.state(n.now()).requested, ControllerTarget::Pause);
}

/// Lost credentials, damaged or missing, with every other record there: at each step of the reset the
/// unit takes no first PIN as long as a record is left, and it starts in Off once Off is stored.
#[test]
fn reset_with_lost_credentials_opens_no_claim_before_its_end() {
    for damaged in [true, false] {
        for done in 0..=LOST_CREDENTIALS_RESET_ORDER.len() + 1 {
            let mut flash = commissioned(32_000, 32_000);
            for key in LOST_CREDENTIALS_RESET_ORDER {
                flash.entry(key as u8).or_insert_with(|| vec![0xFF; 8]);
            }
            flash.remove(&(RecordKey::Credentials as u8));
            if damaged {
                let bytes = corrupt(credentials_bytes(0xA5, 0x5A));
                flash.insert(RecordKey::Credentials as u8, bytes);
            }
            let mut n = Nova::boot(flash, connected());
            assert_eq!(n.m.pin_status(), PinStatus::RecoveryRequired);
            n.advance(1_000);
            let mut n = reset_steps(n, done).power_cut();
            let expected = if n.flash.is_empty() {
                PinStatus::Unclaimed
            } else {
                PinStatus::RecoveryRequired
            };
            assert_eq!(n.m.pin_status(), expected, "after {done} steps");
            n.advance(70_000);
            if done >= 1 {
                let requested = n.h.ch.state(n.now()).requested;
                assert_eq!(requested, ControllerTarget::Pause, "after {done} steps");
            }
        }
    }
}

/// After every step of a reset, a restart is never commissioned and unclaimed, and never
/// charges: Off while the installer record exists, gate closed after.
#[test]
fn reset_interrupted_after_any_step_is_safe() {
    for done in 0..=RESET_ORDER.len() {
        let mut n = Nova::boot(commissioned(32_000, 32_000), connected());
        n.advance(1_000);
        let mut n = reset_steps(n, done).power_cut();
        let commissioned_unclaimed =
            n.m.is_commissioned() && n.m.pin_status() == PinStatus::Unclaimed;
        assert!(!commissioned_unclaimed, "after {done} steps");
        n.advance(70_000);
        let st = n.h.ch.state(n.now());
        if done >= 1 {
            let stopped = st.settings.mode == Mode::Off || !st.closed.is_empty();
            assert!(stopped, "after {done} steps: {st:?}");
            assert_eq!(st.requested, ControllerTarget::Pause, "after {done} steps");
        }
    }
}

#[test]
fn scenario_reset_step_keeps_failing() {
    let mut n = Nova::boot(commissioned(32_000, 32_000), FakeController::idle_v9());
    n.failing.insert(RecordKey::User as u8);
    let now = n.now();
    n.m.factory_reset(now);
    assert!(n.m.is_resetting());
    n.advance(1_100);
    assert!(!n.m.warnings().reset_stalled, "one failure is not a stall");
    n.advance(2_000);
    assert!(n.m.warnings().reset_stalled);
    assert!(
        n.stored(RecordKey::Installer).is_some(),
        "the Off write is not skipped"
    );
    assert!(!n.m.reset_complete());
    assert!(n.m.stage_installer(n.now(), 16_000, 1) == Err(StageError::Resetting));
    n.failing.clear();
    n.failing.insert(RecordKey::System as u8);
    n.advance(5_000);
    assert!(
        n.stored(RecordKey::Credentials).is_some(),
        "credentials wait"
    );
    assert!(n.m.warnings().reset_stalled);
    n.failing.clear();
    n.advance(1_000);
    assert!(n.m.reset_complete());
    assert!(!n.m.warnings().reset_stalled);
    assert!(n.flash.is_empty());
}

/// Item 2: every staged job ends with a completion, also when a reset drops it. All the kinds that can
/// wait together: the MQTT and vehicle settings share one place.
#[test]
fn a_reset_refuses_every_queued_job() {
    for vehicle in [false, true] {
        let mut n = Nova::boot(commissioned(32_000, 32_000), FakeController::idle_v9());
        n.m.image_confirmed();
        let now = n.now();
        let ticket = n.m.stage_installer(now, 16_000, 1).unwrap();
        n.m.stage_system(validate_system(&system_input("")).unwrap())
            .unwrap();
        n.m.stage_credentials(pin(7)).unwrap();
        n.m.stage_provisioning(Secret::from_bytes(b"k7Tq-93xZ_mA").unwrap())
            .unwrap();
        let mqtt_refused = if vehicle {
            n.m.stage_vehicle(VehicleSettings::default()).unwrap();
            Completion::VehicleRefused
        } else {
            n.m.stage_mqtt_measurements(MqttMeasurements::default())
                .unwrap();
            Completion::MqttRefused
        };
        n.m.stage_rfid_flags(false, true).unwrap();
        n.m.stage_input_token(InputVerifier { digest: [7; 32] })
            .unwrap();
        let energy = n.m.stage_energy_reset().unwrap();
        n.m.factory_reset(now);
        n.flush();
        let mut refused: Vec<Completion> = (n.completions.iter().map(|c| c.1))
            .filter(|c| !matches!(c, Completion::Erased(_)))
            .collect();
        let expected = [
            Completion::InstallerRefused {
                ticket,
                max_ma: 16_000,
            },
            Completion::SystemRefused,
            Completion::CredentialsRefused,
            Completion::ProvisioningRefused,
            mqtt_refused,
            Completion::RfidRefused,
            Completion::InputTokenRefused,
            Completion::EnergyRefused { ticket: energy },
        ];
        for completion in expected {
            let at = refused.iter().position(|c| *c == completion);
            refused.remove(at.unwrap_or_else(|| panic!("no {completion:?}")));
        }
        assert_eq!(refused, [], "each once");
        assert_eq!(n.stored(RecordKey::Installer), None);
        assert!(n.m.reset_complete());
    }
}

/// A reset while a commissioning's user write is in flight: its ticket is refused once.
#[test]
fn a_reset_during_commissioning_refuses_it_once() {
    let mut n = Nova::boot(claimed_fresh(), FakeController::idle_v9());
    let now = n.now();
    let ticket = n.m.stage_installer(now, 32_000, 1).unwrap();
    let op = run(&mut n.m, now);
    assert_eq!(op.key(), RecordKey::User);
    n.m.factory_reset(now);
    assert_eq!(
        n.m.done(now, RecordKey::User, OpResult::unlatched(true)),
        None
    );
    n.flush();
    assert_eq!(
        n.verdict(ticket),
        Some(Completion::InstallerRefused {
            ticket,
            max_ma: 32_000
        })
    );
    assert!(n
        .attempts
        .iter()
        .all(|a| a.key != RecordKey::Installer || a.bytes.is_none()));
}

// ---- secrets ----

#[test]
fn manager_and_ops_never_format_a_secret() {
    const PSK: &str = "hunter2-hunter2";
    let mut m = load(&commissioned(32_000, 32_000));
    let sys = validate_system(&SystemInput {
        nominal_voltage_mv: 230_000,
        hostname: "nova",
        wifi_ssid: "x",
        wifi_psk: PSK,
        sntp_server: "",
        extra_host_names: &[],
    })
    .unwrap();
    m.stage_system(sys).unwrap();
    let queued = format!("{m:?}");
    let op = run(&mut m, 0);
    let outputs = [
        queued,
        format!("{m:?}"),
        format!("{op:?}"),
        format!("{op:#?}"),
    ];
    let psk_dec = format!("{:?}", PSK.as_bytes());
    for o in &outputs {
        assert!(!o.contains(PSK), "{o}");
        assert!(!o.contains(&psk_dec[1..psk_dec.len() - 1]), "{o}");
        assert!(!o.contains("165, 165") && !o.contains("90, 90"), "{o}");
    }
}

// ---- review fixes (2026-12-08): regression tests ----

/// S2: with the installer record unreadable, the charger clamps the user limit to 6000 mA;
/// that clamp must not overwrite the user's stored limit.
#[test]
fn scenario_stored_user_limit_kept_while_the_installer_record_is_unreadable() {
    let mut flash = commissioned(32_000, 16_000);
    flash.insert(2, corrupt(installer_bytes(32_000)));
    let mut n = Nova::boot(flash, FakeController::idle_v9());
    assert_eq!(n.settings().permanent_ma, 6_000, "clamped");
    n.advance(35_000);
    assert_eq!(
        n.stored(RecordKey::User),
        Some(&user_bytes(false, 16_000, None))
    );
    // A mode change is still stored, with the stored limits kept.
    n.command(Command::SetMode(Mode::Off));
    n.advance(1_000);
    assert_eq!(
        n.stored(RecordKey::User),
        Some(&user_bytes(true, 16_000, None))
    );
}

/// S3: a failure followed by a return to the stored value leaves no stale retry: the next
/// limit change waits the full 30000 ms.
#[test]
fn return_to_the_stored_value_clears_a_failed_write() {
    let mut n = Nova::boot(commissioned(32_000, 32_000), FakeController::idle_v9());
    n.advance(1_000);
    n.failing.insert(RecordKey::User as u8);
    n.command(Command::SetMode(Mode::Off));
    n.command(Command::SetMode(Mode::Normal));
    assert!(!n.m.warnings().settings_not_saved);
    n.failing.clear();
    n.advance(20_000);
    let t0 = n.now();
    n.command(Command::SetPermanentLimit { limit_ma: 12_000 });
    n.advance(29_000);
    assert!(n.user_writes(t0).is_empty(), "{:?}", n.user_writes(t0));
    n.advance(1_100);
    assert_eq!(
        n.stored(RecordKey::User),
        Some(&user_bytes(false, 12_000, None))
    );
}

#[test]
fn fresh_boot_writes_no_user_record() {
    let mut n = Nova::boot(Flash::new(), FakeController::idle_v9());
    n.advance(40_000);
    assert!(n.attempts.is_empty(), "{:?}", n.attempts);
    n.command(Command::SetMode(Mode::Off));
    n.advance(1_000);
    assert_eq!(
        n.stored(RecordKey::User),
        Some(&user_bytes(true, 6_000, None))
    );
}

/// S4: an unreadable installer record is replaced as a commissioning: user record first. The
/// shedding settings stay lost (m2-load-shedding D8).
#[test]
fn scenario_unreadable_installer_record_replaced() {
    let mut flash = commissioned(32_000, 16_000);
    flash.insert(2, corrupt(installer_bytes(32_000)));
    let mut n = Nova::boot(flash, connected());
    n.advance(1_000);
    n.m.image_confirmed();
    let from = n.attempts.len();
    n.stage_installer(20_000);
    let order: Vec<_> = n.attempts[from..]
        .iter()
        .map(|a| (a.key, a.bytes.clone()))
        .collect();
    assert_eq!(
        order,
        [
            (RecordKey::User, Some(user_bytes(false, 20_000, None))),
            (
                RecordKey::Installer,
                Some(installer_shedding_bytes(20_000, 1, &SheddingFields::LOST))
            )
        ]
    );
    assert!(!n.closed(Gate::InstallerConfigInvalid));
    assert_eq!(
        n.settings().permanent_ma,
        20_000,
        "running limit = the new maximum"
    );
}

#[test]
fn scenario_commissioning_needs_a_claimed_unit() {
    let mut n = Nova::boot(Flash::new(), FakeController::idle_v9());
    let now = n.now();
    assert_eq!(
        n.m.stage_installer(now, 32_000, 1),
        Err(StageError::NotClaimed)
    );
    n.advance(2_000);
    assert_eq!(n.stored(RecordKey::Installer), None);
}

/// Coordinator decision 2026-12-08: a reset first stores mode Off, so a power cut before
/// the installer erase restarts Off.
#[test]
fn reset_stores_off_before_the_erases() {
    let mut n = Nova::boot(commissioned(32_000, 32_000), FakeController::idle_v9());
    n.advance(1_000);
    let from = n.attempts.len();
    let now = n.now();
    n.m.factory_reset(now);
    n.flush();
    let keys: Vec<_> = n.attempts[from..]
        .iter()
        .map(|a| (a.key, a.bytes.as_ref().map(|b| stored_mode_off(b))))
        .collect();
    assert_eq!(
        keys,
        [
            (RecordKey::User, Some(true)),
            (RecordKey::Energy, None),
            (RecordKey::Installer, None),
            (RecordKey::User, None),
            (RecordKey::System, None),
            (RecordKey::Mqtt, None),
            (RecordKey::Vehicle, None),
            (RecordKey::Rfid, None),
            (RecordKey::InputToken, None),
            (RecordKey::Provisioning, None),
            (RecordKey::Credentials, None),
        ]
    );
}

fn system_input(sntp: &str) -> SystemInput<'_> {
    SystemInput {
        nominal_voltage_mv: 230_000,
        hostname: "garage",
        wifi_ssid: "",
        wifi_psk: "",
        sntp_server: sntp,
        extra_host_names: &[],
    }
}

fn pin(byte: u8) -> Credentials {
    Credentials {
        installer_pin: PinRecord {
            alg: 1,
            iterations: 10_000,
            salt: [byte; 16],
            hash: [byte; 32],
        },
        open_pages: Pages::DEFAULT,
    }
}

/// Item 1 repro: a decrease to 16000 fails, its retry is in flight, then a PUT of 10000 is
/// staged. The retry's completion carries no ticket, so it is never the PUT's verdict.
#[test]
fn a_retry_completion_is_never_a_later_request_verdict() {
    for retry_ok in [true, false] {
        let mut n = Nova::boot(commissioned(32_000, 32_000), FakeController::idle_v9());
        n.advance(1_000);
        n.failing.insert(RecordKey::Installer as u8);
        let first = n.stage_installer(16_000);
        assert_eq!(
            n.verdict(first),
            Some(Completion::InstallerUnsaved {
                ticket: Some(first),
                max_ma: 16_000,
                phases: 1,
            })
        );
        n.failing.clear();
        let now = n.now() + RETRY_MS;
        n.h.advance(RETRY_MS);
        let retry = run(&mut n.m, now);
        assert_eq!(retry.key(), RecordKey::Installer, "the retry is in flight");
        let later = n.m.stage_installer(now, 10_000, 1).unwrap();
        let c =
            n.m.done(now, RecordKey::Installer, OpResult::unlatched(retry_ok))
                .unwrap();
        let expected = if retry_ok {
            Completion::InstallerStored {
                ticket: None,
                max_ma: 16_000,
                phases: 1,
                commissioning: false,
            }
        } else {
            Completion::InstallerUnsaved {
                ticket: None,
                max_ma: 16_000,
                phases: 1,
            }
        };
        assert_eq!(c, expected);
        n.completions.push((now, c));
        assert_eq!(n.verdict(later), None, "not yet");
        n.flush();
        assert_eq!(
            n.verdict(later),
            Some(Completion::InstallerStored {
                ticket: Some(later),
                max_ma: 10_000,
                phases: 1,
                commissioning: false
            })
        );
        assert_eq!(
            n.stored(RecordKey::Installer),
            Some(&installer_bytes(10_000))
        );
        assert_eq!(n.h.ch.config().installer_max_ma, 10_000);
        assert!(!n.m.warnings().installer_not_saved);
    }
}

/// `m1-api-v1` D3 case A with the retry in flight when the later PUT is staged: 20000 ends
/// stored and running, whether the retry of 16000 succeeds or fails.
#[test]
fn case_a_with_the_retry_in_flight() {
    for retry_ok in [true, false] {
        let mut n = Nova::boot(commissioned(32_000, 32_000), FakeController::idle_v9());
        n.advance(1_000);
        n.failing.insert(RecordKey::Installer as u8);
        n.stage_installer(16_000);
        n.h.advance(RETRY_MS);
        let now = n.now();
        let retry = run(&mut n.m, now);
        let later = n.m.stage_installer(now, 20_000, 1).unwrap();
        if retry_ok {
            n.flash.insert(2, installer_bytes(16_000));
        }
        let c =
            n.m.done(now, retry.key(), OpResult::unlatched(retry_ok))
                .unwrap();
        n.completions.push((now, c));
        n.apply(c);
        n.failing.clear();
        n.flush();
        n.advance(3_000);
        assert_eq!(
            n.verdict(later),
            Some(Completion::InstallerStored {
                ticket: Some(later),
                max_ma: 20_000,
                phases: 1,
                commissioning: false
            })
        );
        assert_eq!(
            n.stored(RecordKey::Installer),
            Some(&installer_bytes(20_000))
        );
        assert_eq!(n.h.ch.config().installer_max_ma, 20_000);
        assert_eq!(n.m.accepted_installer_max_ma(), 20_000);
        assert!(!n.m.warnings().installer_not_saved);
    }
}

/// One staged job per record at a time; a first claim is never silently replaced.
#[test]
fn a_pending_job_refuses_another() {
    let mut n = Nova::boot(Flash::new(), FakeController::idle_v9());
    n.m.stage_credentials(pin(1)).unwrap();
    assert_eq!(n.m.stage_credentials(pin(2)), Err(StageError::Busy));
    n.flush();
    assert_eq!(
        n.stored(RecordKey::Credentials),
        Some(&credentials_bytes(1, 1))
    );
    let now = n.now();
    let t = n.m.stage_installer(now, 32_000, 1).unwrap();
    assert_eq!(n.m.stage_installer(now, 16_000, 1), Err(StageError::Busy));
    let _user_half = run(&mut n.m, now);
    assert_eq!(n.m.stage_installer(now, 16_000, 1), Err(StageError::Busy));
    n.m.done(now, RecordKey::User, OpResult::unlatched(true));
    n.flush();
    assert!(matches!(
        n.verdict(t),
        Some(Completion::InstallerStored { .. })
    ));
    let sys = validate_system(&system_input("")).unwrap();
    n.m.stage_system(sys.clone()).unwrap();
    assert_eq!(n.m.stage_system(sys), Err(StageError::Busy));
}

#[test]
fn scenario_reset_interrupted_after_mode_off_is_stored() {
    let mut n = Nova::boot(commissioned(32_000, 32_000), connected());
    n.advance(70_000);
    assert_eq!(
        n.h.ch.state(n.now()).requested,
        ControllerTarget::Run { current_a: 32 }
    );
    // The API applies Off, then starts the reset; power fails after its first step.
    n.h.command(Command::SetMode(Mode::Off)).unwrap();
    assert!(
        !stored_mode_off(n.stored(RecordKey::User).unwrap()),
        "not stored yet"
    );
    let mut n = reset_steps(n, 1).power_cut();
    assert!(n.m.is_commissioned());
    assert_eq!(n.m.pin_status(), PinStatus::Claimed);
    assert_eq!(n.settings().mode, Mode::Off);
    n.advance(70_000);
    assert_eq!(n.h.ch.state(n.now()).requested, ControllerTarget::Pause);
}

/// Second safety pass item 2: a change to Off never queues behind credentials, system or
/// installer-retry writes; it is the next operation once the one in flight completes.
#[test]
fn an_off_jumps_queued_credentials_system_and_installer_retry_writes() {
    let mut n = Nova::boot(commissioned(32_000, 32_000), FakeController::idle_v9());
    n.advance(1_000);
    n.failing.insert(RecordKey::Installer as u8);
    n.stage_installer(16_000);
    n.failing.clear();
    // A system write starts before the installer retry is due.
    let t0 = n.now();
    n.m.stage_system(validate_system(&system_input("")).unwrap())
        .unwrap();
    let in_flight = run(&mut n.m, t0);
    assert_eq!(in_flight.key(), RecordKey::System);
    // While it runs: the retry becomes due, a PIN change is staged, the user switches Off.
    let t1 = t0 + RETRY_MS;
    n.h.advance(RETRY_MS);
    n.m.stage_credentials(pin(9)).unwrap();
    n.h.command(Command::SetMode(Mode::Off)).unwrap();
    n.observe();
    n.m.done(t1, RecordKey::System, OpResult::unlatched(true));
    let Op::Write { key, bytes } = run(&mut n.m, t1) else {
        panic!("a write")
    };
    assert_eq!(key, RecordKey::User);
    assert!(stored_mode_off(&bytes));
}

/// Charge-control D7: a restored raising temporary limit is dropped at boot; the record without it is
/// stored 30000 ms later (a change of limits only).
#[test]
fn a_dropped_raising_limit_is_stored_without_it() {
    let raising = Some((32_000, BUILD_S, BUILD_S + 3_600));
    let mut flash = commissioned(32_000, 16_000);
    flash.insert(1, user_bytes(false, 16_000, raising));
    let mut n = Nova::boot(flash, FakeController::idle_v9());
    assert_eq!(n.settings().temporary, None);
    n.advance(29_900);
    assert_eq!(
        n.stored(RecordKey::User),
        Some(&user_bytes(false, 16_000, raising))
    );
    n.advance(200);
    assert_eq!(
        n.stored(RecordKey::User),
        Some(&user_bytes(false, 16_000, None))
    );
}

use evse_core::screen::DisplayText;
use evse_core::status_led::Settings as LedSettings;

const BUILD_S: u64 = 1_767_225_600;

// ---- 2.5 extra host names ----

fn flash_with_system(extra: &[&str]) -> Flash {
    let mut flash = commissioned(32_000, 32_000);
    flash.insert(
        RecordKey::System as u8,
        stored(
            3,
            &system_payload_with(
                240_000,
                "garage",
                "HomeNet",
                "correct horse",
                "time.example.org",
                extra,
            ),
        ),
    );
    flash
}

#[test]
fn scenario_stored_extra_host_name_outside_the_rule() {
    let mut n = Nova::boot(
        flash_with_system(&["nova.lan", "localhost"]),
        FakeController::idle_v9(),
    );
    let s = n.m.system();
    assert_eq!(s.nominal_voltage_mv, 240_000);
    assert_eq!(s.hostname.as_str(), "garage");
    assert_eq!(s.wifi_ssid.as_str(), "HomeNet");
    assert_eq!(s.wifi_psk.expose(), b"correct horse");
    assert_eq!(s.sntp_server.as_str(), "time.example.org");
    assert!(s.extra_host_names.is_empty());
    assert!(n.m.warnings().extra_host_names_dropped);
    assert!(!n.m.warnings().system_unreadable);
    // A write of the rest of the record keeps the warning, over a restart too.
    n.advance(1_000);
    let kept = n.m.system().clone();
    n.m.stage_system(kept).unwrap();
    n.flush();
    assert!(n.m.warnings().extra_host_names_dropped);
    let mut n = n.power_cut();
    assert!(n.m.warnings().extra_host_names_dropped);
    // A record that says the list was chosen ends it.
    let chosen = SystemConfig {
        extra_host_names_dropped: false,
        ..n.m.system().clone()
    };
    n.m.stage_system(chosen).unwrap();
    n.flush();
    assert!(!n.m.warnings().extra_host_names_dropped);
    assert!(!n.power_cut().m.warnings().extra_host_names_dropped);
}

#[test]
fn scenario_stored_system_record_that_does_not_decode() {
    let names = ["a.lan", "b.lan", "c.lan", "d.lan", "e.lan"];
    let n = Nova::boot(flash_with_system(&names), FakeController::idle_v9());
    let fail_safe = SystemConfig {
        voltage_lost: true,
        ..SystemConfig::fail_safe(DEVICE_ID)
    };
    assert_eq!(*n.m.system(), fail_safe);
    assert!(n.m.warnings().system_unreadable);
    assert!(!n.m.system().wake.wake_vehicle && !n.m.system().wake.short_charge);
    assert!(!n.m.warnings().extra_host_names_dropped);
}

#[test]
fn scenario_extra_host_names_accepted() {
    let list = [
        "nova.lan",
        "nova.fritz.box",
        "evse",
        "xn--borne-6ta.example.org",
    ];
    let mut n = Nova::boot(commissioned(32_000, 32_000), FakeController::idle_v9());
    let sys = validate_system(&SystemInput {
        extra_host_names: &list,
        ..system_input("")
    })
    .unwrap();
    n.m.stage_system(sys).unwrap();
    n.flush();
    // Stored, then restored unchanged by a manager booted from the flash map.
    let n = n.power_cut();
    let got: Vec<&str> =
        n.m.system()
            .extra_host_names
            .iter()
            .map(|s| s.as_str())
            .collect();
    assert_eq!(got, list);
    assert!(!n.m.warnings().extra_host_names_dropped);
}

#[test]
fn refused_extra_host_names_leave_the_stored_record_unchanged() {
    let five = ["a.lan", "b.lan", "c.lan", "d.lan", "e.lan"];
    let long = "a".repeat(65);
    let lists: [&[&str]; 5] = [
        &five,
        &["Nova.lan"],
        &["localhost6"],
        &["nova.lan."],
        &[&long],
    ];
    let n = Nova::boot(flash_with_system(&["nova.lan"]), FakeController::idle_v9());
    let before_flash = n.flash.clone();
    let before_sys = n.m.system().clone();
    for list in lists {
        let r = validate_system(&SystemInput {
            extra_host_names: list,
            ..system_input("")
        });
        assert_eq!(
            r.err().map(|e| e.field),
            Some("extra_host_names"),
            "{list:?}"
        );
    }
    assert_eq!(n.flash, before_flash);
    assert_eq!(*n.m.system(), before_sys);
    assert!(n.attempts.is_empty());
}

// ---- m4-status-led: the settings of the status LEDs ----

#[test]
fn scenario_led_settings_after_a_restart_and_a_power_cut() {
    let mut n = Nova::boot(flash_with_system(&["nova.lan"]), FakeController::idle_v9());
    let old = n.m.system().clone();
    let new = SystemConfig {
        led: LedSettings {
            brightness_pct: 20,
            ..old.led
        },
        ..old.clone()
    };
    // Cut before the write: the old one applies.
    n.m.stage_system(new.clone()).unwrap();
    assert_eq!(*n.m.system(), old, "in force once stored, not before");
    let mut n = n.power_cut();
    assert_eq!(*n.m.system(), old);
    // Written: in force at once, and after the restart, the rest of the record unchanged.
    n.m.stage_system(new.clone()).unwrap();
    n.flush();
    assert_eq!(*n.m.system(), new);
    assert_eq!(*n.power_cut().m.system(), new);
}

// ---- m4-controller-display: who writes the display ----

/// Spec `config` "Restart" and "Record unreadable".
#[test]
fn scenario_display_text_after_a_restart() {
    let mut n = Nova::boot(flash_with_system(&["nova.lan"]), FakeController::idle_v9());
    let new = SystemConfig {
        display_text: DisplayText::Fr,
        display_off_at_rest: false,
        ..n.m.system().clone()
    };
    n.m.stage_system(new.clone()).unwrap();
    assert_eq!(n.m.system().display_text, DisplayText::Controller);
    n.flush();
    assert_eq!(*n.m.system(), new);
    assert_eq!(*n.power_cut().m.system(), new);
    let fail_safe = SystemConfig::fail_safe([1, 2, 3]);
    assert_eq!(fail_safe.display_text, DisplayText::Controller);
    assert!(fail_safe.display_off_at_rest);
}

#[test]
fn scenario_wake_options_survive_a_restart_and_clear_on_factory_reset() {
    let mut n = Nova::boot(commissioned(32_000, 32_000), FakeController::idle_v9());
    let mut system = n.m.system().clone();
    system.wake.wake_vehicle = true;
    system.wake.short_charge = true;
    n.m.stage_system(system.clone()).unwrap();
    n.flush();
    let mut n = n.power_cut();
    assert_eq!(n.m.system(), &system);
    n.m.factory_reset(n.now());
    n.flush();
    let reset = n.power_cut().m.system().wake;
    assert!(!reset.wake_vehicle && !reset.short_charge);
}

// ---- firmware-integration 2.7: the restart wait of design D5 ----

#[test]
fn scenario_restart_right_after_mode_off() {
    let mut n = Nova::boot(commissioned(32_000, 32_000), FakeController::idle_v9());
    n.advance(20_000);
    assert!(!n.m.user_write_due(n.now()), "nothing changed yet");
    // The mode Off is observed but the flash writer has not run.
    n.h.command(Command::SetMode(Mode::Off)).unwrap();
    n.observe();
    assert!(
        n.m.user_write_due(n.now()),
        "an Off right after the command"
    );
    // Started: in flight until its completion.
    let Some(Step::Run(op)) = n.m.poll_write(n.now()) else {
        panic!("the Off write is due");
    };
    assert!(n.m.user_write_due(n.now()), "in flight");
    assert_eq!(
        n.m.done(n.now(), op.key(), OpResult::unlatched(true)),
        Some(Completion::UserStored)
    );
    assert!(
        !n.m.user_write_due(n.now()),
        "cleared once the write completes"
    );
}

#[test]
fn a_failing_off_write_stays_due_until_it_is_stored() {
    let mut n = Nova::boot(commissioned(32_000, 32_000), FakeController::idle_v9());
    n.advance(1_000);
    n.failing.insert(RecordKey::User as u8);
    n.command(Command::SetMode(Mode::Off));
    assert!(n.m.user_write_due(n.now()), "failed, waiting for its retry");
    n.failing.clear();
    n.advance(1_500);
    assert!(!n.m.user_write_due(n.now()));
}

#[test]
fn a_limit_only_change_in_its_window_is_not_due() {
    let mut n = Nova::boot(commissioned(32_000, 32_000), FakeController::idle_v9());
    n.advance(20_000);
    n.command(Command::SetPermanentLimit { limit_ma: 12_000 });
    n.advance(10_000);
    assert!(!n.m.user_write_due(n.now()), "inside the 30 s window");
    assert!(n.user_writes(20_000).is_empty(), "and nothing was written");
}

#[test]
fn a_pending_normal_inside_its_rate_limit_is_not_due() {
    let mut n = Nova::boot(commissioned(32_000, 32_000), FakeController::idle_v9());
    n.advance(1_000);
    // Off, Normal (stored: starts the 10 s period), Off (stored at once).
    n.command(Command::SetMode(Mode::Off));
    n.advance(100);
    n.command(Command::SetMode(Mode::Normal));
    n.advance(100);
    n.command(Command::SetMode(Mode::Off));
    assert!(stored_mode_off(n.stored(RecordKey::User).unwrap()));
    // Normal again, observed but not flushed: inside the period.
    let writes = n.attempts.len();
    n.h.command(Command::SetMode(Mode::Normal)).unwrap();
    n.observe();
    // The stored Off is the safe side of a restart; the Normal waits for its period.
    assert!(!n.m.user_write_due(n.now()));
    assert!(n.m.poll_write(n.now()).is_none(), "nothing is due to write");
    assert_eq!(n.attempts.len(), writes);
    // Past the period it is due, and stored once its write completes.
    n.h.advance(10_500);
    n.observe();
    assert!(n.m.user_write_due(n.now()));
    n.flush();
    assert!(!n.m.user_write_due(n.now()));
    assert!(!stored_mode_off(n.stored(RecordKey::User).unwrap()));
}

#[test]
fn a_factory_reset_user_record_is_due_until_stored() {
    let mut n = Nova::boot(commissioned(32_000, 32_000), FakeController::idle_v9());
    n.advance(1_000);
    n.m.factory_reset(n.now());
    assert!(
        n.m.user_write_due(n.now()),
        "the reset's Off is not stored yet"
    );
    n.flush();
    assert!(!n.m.user_write_due(n.now()));
}

// ---- m2-phases-energy-meter 2.2, 2.3: the phase count in the installer record (D9) ----

/// A commissioned, claimed unit with this phase count.
fn commissioned_phases(max_ma: u32, phases: u8) -> Flash {
    flash_of(&[
        (RecordKey::User, user_bytes(false, max_ma, None)),
        (RecordKey::Installer, installer_phases_bytes(max_ma, phases)),
        (RecordKey::Credentials, credentials_bytes(0xA5, 0x5A)),
    ])
}

/// A commissioned, claimed unit whose installer record does not decode.
fn installer_unreadable() -> Flash {
    let mut flash = commissioned(32_000, 32_000);
    flash.insert(RecordKey::Installer as u8, corrupt(installer_bytes(32_000)));
    flash
}

fn installer_tries(n: &Nova, from: usize) -> usize {
    n.attempts[from..]
        .iter()
        .filter(|a| a.key == RecordKey::Installer)
        .count()
}

/// Spec "Two phases", manager half: refused with field "phases" and the values 1 and 3,
/// nothing stored, nothing queued, nothing applied.
#[test]
fn scenario_two_phases() {
    let mut n = Nova::boot(commissioned_phases(32_000, 3), FakeController::idle_v9());
    n.m.image_confirmed();
    n.advance(1_000);
    let before = n.flash.clone();
    let from = n.attempts.len();
    let now = n.now();
    assert_eq!(
        n.m.stage_installer(now, 32_000, 2),
        Err(StageError::Invalid(config::FieldError {
            field: "phases",
            bounds: config::Bounds::OneOf(&[1, 3]),
        }))
    );
    assert!(!n.m.writes_wait_for_mark());
    n.advance(2_000);
    assert_eq!(n.flash, before, "the stored record is unchanged");
    assert_eq!(installer_tries(&n, from), 0);
    assert_eq!(n.m.installer_phases(), 3, "the stored phase count is kept");
    assert_eq!(n.h.ch.config().installer_phases, 3);
}

/// Spec "Commissioning stores the phase count": 32000 mA and 3 phases, before the image mark as
/// after it (evolve-nvs-config D4).
#[test]
fn scenario_commissioning_stores_the_phase_count() {
    for confirmed in [false, true] {
        commissioning_stores_the_phase_count(confirmed);
    }
}

fn commissioning_stores_the_phase_count(confirmed: bool) {
    let mut n = Nova::boot(claimed_fresh(), connected());
    n.advance(2_000);
    assert!(n.closed(Gate::InstallerConfigInvalid));
    if confirmed {
        n.m.image_confirmed();
    }
    let ticket = n.stage_installer_phases(32_000, 3);
    assert_eq!(
        n.verdict(ticket),
        Some(Completion::InstallerStored {
            ticket: Some(ticket),
            max_ma: 32_000,
            phases: 3,
            commissioning: true,
        })
    );
    assert_eq!(
        n.stored(RecordKey::Installer),
        Some(&installer_phases_bytes(32_000, 3))
    );
    assert!(!n.closed(Gate::InstallerConfigInvalid), "the gate opens");
    assert_eq!(n.h.ch.config().installer_max_ma, 32_000);
    assert_eq!(n.h.ch.config().installer_phases, 3);
    assert_eq!(n.m.installer_phases(), 3);
    assert!(!n.m.installer_phases_defaulted());
    // The next boot runs the stored phase count from the start.
    let n = n.power_cut();
    assert_eq!(n.h.ch.config().installer_max_ma, 32_000);
    assert_eq!(n.h.ch.config().installer_phases, 3);
    assert!(!n.m.installer_phases_defaulted());
}

/// Limits are stored and applied before the image mark as after it, three-phase included.
#[test]
fn scenario_three_phase_before_the_image_mark() {
    let mut n = Nova::boot(commissioned(32_000, 32_000), FakeController::idle_v9());
    n.advance(1_000);
    for (max_ma, phases) in [(16_000, 3), (24_000, 1), (24_000, 3)] {
        let ticket = n.stage_installer_phases(max_ma, phases);
        assert!(!n.m.writes_wait_for_mark());
        assert_eq!(
            n.verdict(ticket),
            Some(Completion::InstallerStored {
                ticket: Some(ticket),
                max_ma,
                phases,
                commissioning: false,
            })
        );
        assert_eq!(
            n.stored(RecordKey::Installer),
            Some(&installer_phases_bytes(max_ma, phases))
        );
        assert_eq!(n.h.ch.config().installer_max_ma, max_ma);
        assert_eq!(n.h.ch.config().installer_phases, phases);
    }
    assert!(!n.m.is_image_confirmed());
}

/// D9 provenance: `phases_defaulted` is true for an unreadable record only (the count is unknown);
/// an absent record (a fresh unit) has nothing to confirm.
#[test]
fn phases_defaulted_for_an_unreadable_record() {
    let cases = [
        (
            "single-phase",
            commissioned(32_000, 32_000),
            false,
            1,
            Some(1),
        ),
        (
            "three-phase",
            commissioned_phases(32_000, 3),
            false,
            3,
            Some(3),
        ),
        ("absent", claimed_fresh(), false, 1, None),
        ("unreadable", installer_unreadable(), true, 1, None),
    ];
    for (name, flash, defaulted, phases, chosen) in cases {
        let m = load(&flash);
        assert_eq!(m.chosen_phases(), chosen, "{name}");
        assert_eq!(m.installer_phases_defaulted(), defaulted, "{name}");
        assert_eq!(m.installer_phases(), phases, "{name}");
        assert_eq!(m.charger_config().installer_phases, phases, "{name}");
    }
}

/// D9: a phase count is persisted before it applies; an unsaved decrease applies the new
/// maximum with the stored phase count, and its retry stores that count.
#[test]
fn unsaved_decrease_keeps_the_stored_phase_count() {
    for (stored, requested) in [(3u8, 1u8), (1, 3)] {
        let mut n = Nova::boot(
            commissioned_phases(32_000, stored),
            FakeController::charging_v9(),
        );
        n.advance(5_000);
        n.failing.insert(RecordKey::Installer as u8);
        let ticket = n.stage_installer_phases(16_000, requested);
        assert_eq!(
            n.verdict(ticket),
            Some(Completion::InstallerUnsaved {
                ticket: Some(ticket),
                max_ma: 16_000,
                phases: stored,
            })
        );
        assert_eq!(n.h.ch.config().installer_max_ma, 16_000, "applied at once");
        assert_eq!(n.h.ch.config().installer_phases, stored);
        assert_eq!(n.m.installer_phases(), stored);
        n.failing.clear();
        n.advance(2_000);
        assert_eq!(
            n.stored(RecordKey::Installer),
            Some(&installer_phases_bytes(16_000, stored))
        );
        assert!(!n.m.warnings().installer_not_saved);
        assert_eq!(n.h.ch.config().installer_phases, stored);
    }
}
