//! Spec `config` "Restarts never raise settings", scenario "Random power cuts" (task 5.1).
//!
//! Random commands, installer changes, clock samples, credentials, factory resets, write
//! failures and power cuts at any write or erase. A cut drops every pending write; the
//! operation in flight completes, is dropped, or is torn (a violation of the backend
//! contract, which the CRC must turn into "unreadable"). After each cut a new manager and
//! `Charger` boot from the flash, and the result is checked against an oracle that parses
//! the flash with its own v1 decoder (`common` CRC, own varints, own D3 ranges and D4
//! table), never with the crate's.
mod common;

use std::collections::{BTreeMap, BTreeSet};

use common::crc32;
use config::{Completion, ConfigManager, Credentials, Op, PinRecord, PinStatus, RecordKey};
use evse_core::charger::{Charger, Command, Mode, TemporarySetting, UserSettings};
use evse_core::constraints::Gate;
use proptest::prelude::*;

const BUILD_S: u64 = 1_767_225_600;

type Flash = BTreeMap<u8, Vec<u8>>;

#[derive(Clone, Copy, Debug)]
enum InFlight {
    Completes,
    Dropped,
    Torn,
}

#[derive(Clone, Debug)]
enum Action {
    Mode(bool),
    Permanent(u32),
    Temporary(u32, u32),
    ClearTemporary,
    Installer(u32),
    Clock(u64),
    Pin,
    FactoryReset,
    Fail(u8),
    Advance(u64),
    PowerCut(InFlight),
}

fn action() -> impl Strategy<Value = Action> {
    prop_oneof![
        3 => any::<bool>().prop_map(Action::Mode),
        3 => (6_000u32..=40_000).prop_map(Action::Permanent),
        2 => (6_000u32..=40_000, 30u32..=4_000).prop_map(|(l, d)| Action::Temporary(l, d)),
        1 => Just(Action::ClearTemporary),
        3 => prop_oneof![0u32..=90_000, 6_000u32..=40_000].prop_map(Action::Installer),
        1 => (0u64..=100_000).prop_map(|s| Action::Clock(BUILD_S + s)),
        1 => Just(Action::Pin),
        1 => Just(Action::FactoryReset),
        2 => (0u8..32).prop_map(Action::Fail),
        5 => (0u64..=35_000).prop_map(Action::Advance),
        3 => prop_oneof![
            Just(InFlight::Completes),
            Just(InFlight::Dropped),
            Just(InFlight::Torn)
        ]
        .prop_map(Action::PowerCut),
    ]
}

// ---- independent oracle ----

#[derive(Clone, Copy, Debug, PartialEq)]
enum Parsed<T> {
    Absent,
    Unreadable,
    Valid(T),
}

fn take_varint(b: &mut &[u8]) -> Option<u64> {
    let mut v: u64 = 0;
    for shift in (0..64).step_by(7) {
        let (&byte, rest) = b.split_first()?;
        *b = rest;
        v |= u64::from(byte & 0x7f).checked_shl(shift)?;
        if byte & 0x80 == 0 {
            return Some(v);
        }
    }
    None
}

/// Payload of a v1 envelope under `key`, if the CRC, key and version hold.
fn payload(key: u8, bytes: &[u8]) -> Option<&[u8]> {
    if bytes.len() < 6 {
        return None;
    }
    let (body, crc) = bytes.split_at(bytes.len() - 4);
    let crc_ok = crc32(body).to_le_bytes() == crc;
    (crc_ok && body[0] == key && body[1] == 1).then(|| &body[2..])
}

fn limit_ok(ma: u64) -> bool {
    (6_000..=80_000).contains(&ma)
}

fn parse_installer(flash: &Flash) -> Parsed<u32> {
    let Some(bytes) = flash.get(&2) else {
        return Parsed::Absent;
    };
    let mut p = match payload(2, bytes) {
        Some(p) => p,
        None => return Parsed::Unreadable,
    };
    match take_varint(&mut p) {
        Some(ma) if p.is_empty() && limit_ok(ma) => Parsed::Valid(ma as u32),
        _ => Parsed::Unreadable,
    }
}

fn parse_user(flash: &Flash) -> Parsed<UserSettings> {
    let Some(bytes) = flash.get(&1) else {
        return Parsed::Absent;
    };
    let parsed = (|| {
        let mut p = payload(1, bytes)?;
        let mode = match take_varint(&mut p)? {
            0 => Mode::Normal,
            1 => Mode::Off,
            _ => return None,
        };
        let permanent = take_varint(&mut p).filter(|ma| limit_ok(*ma))?;
        let (&tag, rest) = p.split_first()?;
        p = rest;
        let temporary = match tag {
            0 => None,
            1 => {
                let limit = take_varint(&mut p).filter(|ma| limit_ok(*ma))?;
                let set_at = take_varint(&mut p).filter(|s| *s >= BUILD_S)?;
                let until = take_varint(&mut p)?;
                let d = until.checked_sub(set_at)?;
                if !(60..=86_400).contains(&d) {
                    return None;
                }
                Some(TemporarySetting {
                    limit_ma: limit as u32,
                    set_at_unix_s: set_at,
                    until_unix_s: until,
                })
            }
            _ => return None,
        };
        p.is_empty().then_some(UserSettings {
            mode,
            permanent_ma: permanent as u32,
            temporary,
        })
    })();
    parsed.map_or(Parsed::Unreadable, Parsed::Valid)
}

fn parse_credentials(flash: &Flash) -> Parsed<()> {
    let Some(bytes) = flash.get(&4) else {
        return Parsed::Absent;
    };
    let ok = payload(4, bytes).is_some_and(|p| {
        let Some((&alg, mut rest)) = p.split_first() else {
            return false;
        };
        let it = take_varint(&mut rest);
        alg == 1 && it.is_some_and(|i| (1_000..=1_000_000).contains(&i)) && rest.len() == 48
    });
    if ok {
        Parsed::Valid(())
    } else {
        Parsed::Unreadable
    }
}

fn clamp(ma: u32, max_ma: u32) -> u32 {
    ma.clamp(6_000, max_ma.max(6_000))
}

/// What a boot from `flash` must give (design D4, then the charger clamp).
fn check_boot(flash: &Flash, m: &ConfigManager, ch: &Charger, now: u64) {
    let installer = parse_installer(flash);
    let user = parse_user(flash);
    let max_ma = match installer {
        Parsed::Valid(ma) => ma,
        _ => 0,
    };
    let mut expect = match (user, installer) {
        (Parsed::Valid(u), _) => u,
        (Parsed::Absent, Parsed::Absent) => UserSettings {
            mode: Mode::Normal,
            permanent_ma: 6_000,
            temporary: None,
        },
        _ => UserSettings {
            mode: Mode::Off,
            permanent_ma: 6_000,
            temporary: None,
        },
    };
    expect.permanent_ma = clamp(expect.permanent_ma, max_ma);
    if let Some(t) = expect.temporary.as_mut() {
        t.limit_ma = clamp(t.limit_ma, max_ma);
    }
    let st = ch.state(now);
    assert_eq!(st.settings, expect, "flash {flash:?}");
    assert_eq!(ch.config().installer_max_ma, max_ma);
    if st.settings.mode == Mode::Normal {
        let fresh = user == Parsed::Absent && installer == Parsed::Absent;
        assert!(
            matches!(user, Parsed::Valid(_)) || fresh,
            "Normal from {user:?}"
        );
    }
    assert!(st.user_limit_ma <= max_ma.max(6_000));
    assert!(st.permitted_ma <= max_ma.max(6_000));
    if max_ma == 0 {
        assert!(st.closed.contains(Gate::InstallerConfigInvalid));
    }
    let present = installer != Parsed::Absent;
    let pin = match (parse_credentials(flash), present) {
        (Parsed::Valid(()), _) => PinStatus::Claimed,
        (Parsed::Absent, false) => PinStatus::Unclaimed,
        _ => PinStatus::RecoveryRequired,
    };
    assert_eq!(m.pin_status(), pin);
    assert_eq!(m.is_commissioned(), present);
    assert!(
        !(present && pin == PinStatus::Unclaimed),
        "commissioned and unclaimed"
    );
}

// ---- system under test ----

struct Sim {
    flash: Flash,
    m: ConfigManager,
    ch: Charger,
    now: u64,
    failing: BTreeSet<u8>,
}

fn boot(flash: Flash, now: u64) -> Sim {
    let keys: Vec<(RecordKey, &[u8])> = flash
        .iter()
        .filter_map(|(k, b)| Some((RecordKey::from_u8(*k)?, b.as_slice())))
        .collect();
    let m = ConfigManager::load(&keys, [0; 3]);
    let mut ch = Charger::new(m.charger_config(), m.boot_settings());
    ch.handle_tick(now);
    check_boot(&flash, &m, &ch, now);
    Sim {
        flash,
        m,
        ch,
        now,
        failing: BTreeSet::new(),
    }
}

impl Sim {
    fn write(&mut self, op: &Op, torn: bool) {
        match op {
            Op::Write { key, bytes } => {
                let mut b = bytes.to_vec();
                if torn {
                    b.truncate(b.len() / 2 + 1);
                }
                self.flash.insert(*key as u8, b);
            }
            Op::Erase { key } => {
                self.flash.remove(&(*key as u8));
            }
        }
    }

    fn apply(&mut self, c: Completion) {
        match c {
            Completion::InstallerStored {
                max_ma,
                commissioning,
                ..
            } => {
                self.ch.set_installer_max(self.now, max_ma);
                if commissioning {
                    let cmd = Command::SetPermanentLimit { limit_ma: max_ma };
                    assert!(self.ch.command(self.now, cmd).is_ok());
                }
            }
            Completion::InstallerUnsaved { max_ma } => self.ch.set_installer_max(self.now, max_ma),
            _ => {}
        }
    }

    fn observe(&mut self) {
        let s = self.ch.state(self.now).settings;
        self.m.observe_settings(self.now, &s);
    }

    /// The flash writer; returns true when a factory reset completed (Nova restarts).
    fn flush(&mut self) -> bool {
        self.observe();
        while let Some(op) = self.m.poll_write(self.now) {
            let ok = !self.failing.contains(&(op.key() as u8));
            if ok {
                self.write(&op, false);
            }
            if let Some(c) = self.m.done(self.now, op.key(), ok) {
                self.apply(c);
            }
            self.observe();
        }
        self.m.reset_complete()
    }

    fn advance(&mut self, ms: u64) -> bool {
        let end = self.now + ms;
        while self.now < end {
            self.now = (self.now + 500).min(end);
            self.ch.handle_tick(self.now);
            if self.flush() {
                return true;
            }
        }
        false
    }

    fn power_cut(mut self, in_flight: InFlight) -> Sim {
        self.observe();
        if let Some(op) = self.m.poll_write(self.now) {
            match in_flight {
                InFlight::Completes => self.write(&op, false),
                InFlight::Dropped => {}
                InFlight::Torn => self.write(&op, true),
            }
        }
        boot(self.flash, self.now)
    }

    fn command(&mut self, cmd: Command) {
        let _ = self.ch.command(self.now, cmd);
    }
}

fn pin() -> Credentials {
    Credentials {
        installer_pin: PinRecord {
            alg: 1,
            iterations: 10_000,
            salt: [3; 16],
            hash: [4; 32],
        },
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(5_000))]

    #[test]
    fn scenario_random_power_cuts(
        start in prop_oneof![Just(false), Just(true)],
        actions in prop::collection::vec(action(), 1..40),
    ) {
        let mut flash = Flash::new();
        if start {
            flash.insert(1, common::user_bytes(false, 16_000, None));
            flash.insert(2, common::installer_bytes(32_000));
            flash.insert(4, common::credentials_bytes(1, 2));
        }
        let mut sim = boot(flash, 0);
        for a in actions {
            let restart = match a {
                Action::Mode(off) => {
                    sim.command(Command::SetMode(if off { Mode::Off } else { Mode::Normal }));
                    sim.flush()
                }
                Action::Permanent(ma) => {
                    sim.command(Command::SetPermanentLimit { limit_ma: ma });
                    sim.flush()
                }
                Action::Temporary(ma, d) => {
                    sim.command(Command::SetTemporaryLimit { limit_ma: ma, duration_s: d });
                    sim.flush()
                }
                Action::ClearTemporary => {
                    sim.command(Command::ClearTemporaryLimit);
                    sim.flush()
                }
                Action::Installer(ma) => {
                    let _ = sim.m.stage_installer(sim.now, ma);
                    sim.flush()
                }
                Action::Clock(unix_s) => {
                    sim.ch.set_wall_clock(sim.now, unix_s);
                    sim.flush()
                }
                Action::Pin => {
                    let _ = sim.m.stage_credentials(pin());
                    sim.flush()
                }
                Action::FactoryReset => {
                    sim.m.factory_reset(sim.now);
                    sim.flush()
                }
                Action::Fail(mask) => {
                    sim.failing = (1u8..=4).filter(|k| mask & (1 << k) != 0).collect();
                    sim.flush()
                }
                Action::Advance(ms) => sim.advance(ms),
                Action::PowerCut(in_flight) => {
                    sim = sim.power_cut(in_flight);
                    false
                }
            };
            if restart {
                // Factory reset done: the firmware restarts.
                let now = sim.now;
                sim = boot(sim.flash, now);
            }
        }
        // A final cut checks the state the sequence left.
        let _ = sim.power_cut(InFlight::Dropped);
    }
}
