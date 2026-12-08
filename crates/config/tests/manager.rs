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
    validate_system, Completion, ConfigManager, Credentials, Op, PinRecord, PinStatus, RecordKey,
    RecordStatus, StageError, SystemInput, RETRY_MS,
};
use evse_core::charger::{ChargeStatus, Command, Mode, PauseCause, PausedBy, UserSettings};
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
        self.m.observe_settings(self.h.now, &s);
    }

    /// Run every operation due now: the firmware flash-writer loop.
    fn flush(&mut self) {
        self.observe();
        for _ in 0..100 {
            let now = self.h.now;
            let Some(op) = self.m.poll_write(now) else {
                return;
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
            if let Some(c) = self.m.done(now, key, ok) {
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
                commissioning,
                ..
            } => {
                self.h.set_installer_max(max_ma);
                if commissioning {
                    self.h
                        .command(Command::SetPermanentLimit { limit_ma: max_ma })
                        .expect("the new maximum is a valid limit");
                }
            }
            Completion::InstallerUnsaved { max_ma } => self.h.set_installer_max(max_ma),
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

    fn stage_installer(&mut self, max_ma: u32) {
        let now = self.h.now;
        self.m.stage_installer(now, max_ma).expect("valid maximum");
        self.flush();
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

/// Mode byte of an encoded v1 user record: right after key and version (varint 0 or 1).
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
    assert_eq!(n.m.warnings(), Default::default());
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
        n.m.status(RecordKey::User),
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
    assert_eq!(n.m.status(RecordKey::User), RecordStatus::Absent);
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
            by: PausedBy::Nova(PauseCause::Gate)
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

/// Manager half of spec "Record from a newer firmware".
#[test]
fn scenario_record_from_a_newer_firmware() {
    let mut flash = commissioned(32_000, 16_000);
    let mut p = varint(0);
    p.extend(varint(20_000));
    p.push(0);
    flash.insert(1, envelope(1, 2, &p));
    let mut n = Nova::boot(flash, FakeController::idle_v9());
    assert!(matches!(
        n.m.status(RecordKey::User),
        RecordStatus::Unreadable(config::DecodeError::NewerVersion(2))
    ));
    assert_eq!(n.settings().mode, Mode::Off);
    // Replaced by the next user settings write.
    n.advance(1_000);
    assert_eq!(
        n.stored(RecordKey::User),
        Some(&user_bytes(true, 6_000, None))
    );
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
        n.m.stage_installer(now, 100_000),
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
    m.observe_settings(0, &ch.state(0).settings);
    assert!(m.poll_write(29_999).is_none());
    let Some(Op::Write { key, bytes }) = m.poll_write(30_000) else {
        panic!("a write is due")
    };
    assert_eq!(key, RecordKey::User);
    assert_eq!(bytes.to_vec(), user_bytes(false, 20_000, None));
}

// ---- 3.3 installer, system, credentials (design D4, D6) ----

#[test]
fn scenario_commissioning_opens_the_gate() {
    let mut n = Nova::boot(Flash::new(), connected());
    n.advance(2_000);
    assert!(n.closed(Gate::InstallerConfigInvalid));
    let from = n.attempts.len();
    let t0 = n.now();
    n.stage_installer(32_000);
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
    assert!((t0 + 60_000..=t0 + 70_000).contains(&fe_at), "{fe_at}");
    assert_eq!(n.h.ctl.state, 0x02, "awake, vehicle connected");
    assert_eq!(
        n.h.ch.state(n.now()).requested,
        ControllerTarget::Run { current_a: 32 }
    );
}

#[test]
fn scenario_power_cut_during_commissioning() {
    let mut n = Nova::boot(Flash::new(), FakeController::idle_v9());
    n.advance(2_000);
    let now = n.now();
    n.m.stage_installer(now, 32_000).unwrap();
    // The flash writer stores the user record, then power fails before the installer one.
    let Some(Op::Write { key, bytes }) = n.m.poll_write(now) else {
        panic!("user record first")
    };
    assert_eq!(key, RecordKey::User);
    n.flash.insert(1, bytes.to_vec());
    assert_eq!(n.m.done(now, key, true), None);
    assert_eq!(
        n.m.poll_write(now).map(|op| op.key()),
        Some(RecordKey::Installer)
    );
    let mut n = n.power_cut();
    assert!(!n.m.is_commissioned(), "fresh");
    assert!(n.closed(Gate::InstallerConfigInvalid));
    assert_eq!(n.m.pin_status(), PinStatus::Unclaimed);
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
    n.stage_installer(32_000);
    assert_eq!(
        n.completions.last().map(|c| c.1),
        Some(Completion::InstallerRefused { max_ma: 32_000 })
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
    n.stage_installer(24_000);
    assert_eq!(
        n.completions.last().map(|c| c.1),
        Some(Completion::InstallerRefused { max_ma: 24_000 })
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
        Some(&envelope(
            3,
            1,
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

// ---- 3.4 factory reset (design D8) ----

fn reset_erasing(mut n: Nova, erases_done: usize) -> Nova {
    let now = n.now();
    n.m.factory_reset(now);
    for _ in 0..erases_done {
        let Some(Op::Erase { key }) = n.m.poll_write(now) else {
            panic!("an erase is due")
        };
        n.flash.remove(&(key as u8));
        n.m.done(now, key, true);
    }
    n
}

#[test]
fn scenario_reset_interrupted_after_the_installer_record() {
    let n = Nova::boot(commissioned(32_000, 32_000), FakeController::idle_v9());
    let n = reset_erasing(n, 1);
    assert_eq!(n.stored(RecordKey::Installer), None);
    let mut n = n.power_cut();
    assert!(n.closed(Gate::InstallerConfigInvalid));
    assert_eq!(
        n.m.pin_status(),
        PinStatus::Claimed,
        "the PIN is still required"
    );
    let now = n.now();
    assert!(
        n.m.stage_installer(now, 32_000).is_ok(),
        "commissioning again"
    );
}

#[test]
fn scenario_reset_completed() {
    let mut n = Nova::boot(commissioned(32_000, 32_000), FakeController::idle_v9());
    let mut sys = commissioned(32_000, 32_000);
    sys.insert(
        3,
        envelope(3, 1, &system_payload(230_000, "nova", "", "", "")),
    );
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
            (RecordKey::Installer, true),
            (RecordKey::User, true),
            (RecordKey::System, true),
            (RecordKey::Credentials, true)
        ]
    );
    assert!(n.m.reset_complete());
    assert!(n.flash.is_empty());
    let mut n = n.power_cut();
    assert_eq!(n.m.pin_status(), PinStatus::Unclaimed);
    n.advance(5_000);
    assert!(n.closed(Gate::InstallerConfigInvalid));
    assert_eq!(n.h.ch.state(n.now()).requested, ControllerTarget::Pause);
}

#[test]
fn reset_interrupted_after_any_erase_is_never_commissioned_and_unclaimed() {
    for done in 0..=4 {
        let n = Nova::boot(commissioned(32_000, 32_000), FakeController::idle_v9());
        let n = reset_erasing(n, done).power_cut();
        let commissioned_unclaimed =
            n.m.is_commissioned() && n.m.pin_status() == PinStatus::Unclaimed;
        assert!(!commissioned_unclaimed, "after {done} erases");
    }
}

#[test]
fn a_failed_erase_is_retried_and_never_skipped() {
    let mut n = Nova::boot(commissioned(32_000, 32_000), FakeController::idle_v9());
    n.failing.insert(RecordKey::User as u8);
    let now = n.now();
    n.m.factory_reset(now);
    n.advance(3_000);
    assert!(
        n.stored(RecordKey::Credentials).is_some(),
        "credentials wait"
    );
    assert!(!n.m.reset_complete());
    assert!(n.m.stage_installer(n.now(), 16_000) == Err(StageError::Resetting));
    n.failing.clear();
    n.advance(1_000);
    assert!(n.m.reset_complete());
    assert!(n.flash.is_empty());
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
    })
    .unwrap();
    m.stage_system(sys).unwrap();
    let queued = format!("{m:?}");
    let op = m.poll_write(0).expect("system write");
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
