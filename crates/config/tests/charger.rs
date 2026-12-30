//! Scenarios that need a `Charger`: the clock feeds `set_wall_clock`, and restored
//! settings are clamped by the charger.
mod common;

use common::{installer_bytes, user_bytes};
use config::clock::{ClockStatus, ReplyOutcome, SntpClient, REQUEST_LEN};
use config::{ConfigManager, Op, RecordKey, RecordStatus, Step};
use evse_core::charger::{
    Charger, ChargerConfig, Command, EventKind, Mode, Rejected, UserSettings, Warning,
};

const BUILD: u64 = 1_767_225_600;
const NONCE: [u8; 8] = [9, 8, 7, 6, 5, 4, 3, 2];

fn normal(ma: u32) -> UserSettings {
    UserSettings {
        mode: Mode::Normal,
        permanent_ma: ma,
        temporary: None,
    }
}

fn reply(unix_s: u64) -> [u8; REQUEST_LEN] {
    let mut r = [0u8; REQUEST_LEN];
    r[0] = (4 << 3) | 4;
    r[1] = 2;
    r[24..32].copy_from_slice(&NONCE);
    r[40..44].copy_from_slice(&((unix_s + 2_208_988_800) as u32).to_be_bytes());
    r
}

fn client() -> SntpClient {
    let mut c = SntpClient::new(BUILD);
    c.set_server_configured(0, true);
    c.network_up(0);
    c
}

fn sync(c: &mut SntpClient, ch: &mut Charger, now_ms: u64, unix_s: u64) -> ReplyOutcome {
    c.start_query(now_ms, NONCE).expect("a query is due");
    let out = c.on_reply(now_ms, &reply(unix_s));
    if let ReplyOutcome::Accepted { unix_s, .. } = out {
        ch.set_wall_clock(now_ms, unix_s);
    }
    out
}

/// Through the manager: the record stays readable, the charger clamps it with a warning,
/// and the clamped value is what gets stored next (spec "Installer maximum applies in
/// place and bounds user limits").
#[test]
fn scenario_stored_limit_above_the_installer_maximum() {
    let user = user_bytes(false, 40_000, None);
    let installer = installer_bytes(32_000);
    let flash = [
        (RecordKey::User, user.as_slice()),
        (RecordKey::Installer, installer.as_slice()),
    ];
    let mut m = ConfigManager::load(&flash, [0; 3]);
    assert_eq!(m.boot_status(RecordKey::User), RecordStatus::Loaded);
    assert_eq!(m.boot_settings().permanent_ma, 40_000);
    let mut ch = Charger::new(m.charger_config(), m.boot_settings());
    ch.handle_tick(0);
    assert_eq!(ch.settings().permanent_ma, 32_000);
    assert_eq!(ch.state(0).user_limit_ma, 32_000);
    let mut clamped = false;
    while let Some(e) = ch.poll_event() {
        clamped |= e.kind == EventKind::Warning(Warning::SettingsClamped);
    }
    assert!(clamped, "the clamp raises a warning");
    m.observe_user(0, &ch.state(0).settings, None, false);
    let Some(Step::Run(Op::Write { bytes, .. })) = m.poll_write(30_000) else {
        panic!("the clamped limit is stored")
    };
    assert_eq!(bytes.to_vec(), user_bytes(false, 32_000, None));
}

#[test]
fn scenario_temporary_limit_before_the_first_sync() {
    let mut ch = Charger::new(ChargerConfig::new(32_000), normal(16_000));
    let c = client();
    assert_eq!(c.status(0), ClockStatus::Unset);
    let r = ch.command(
        0,
        Command::SetTemporaryLimit {
            limit_ma: 8_000,
            duration_s: 600,
        },
    );
    assert_eq!(r, Err(Rejected::ClockNotSet));
}

#[test]
fn scenario_first_valid_reply_sets_the_charger_clock() {
    let mut ch = Charger::new(ChargerConfig::new(32_000), normal(16_000));
    let mut c = client();
    let cmd = Command::SetTemporaryLimit {
        limit_ma: 8_000,
        duration_s: 600,
    };
    assert_eq!(ch.command(0, cmd), Err(Rejected::ClockNotSet));
    assert!(matches!(
        sync(&mut c, &mut ch, 100, BUILD + 10),
        ReplyOutcome::Accepted { .. }
    ));
    assert_eq!(c.status(100), ClockStatus::Synced { last_sync_age_s: 0 });
    assert!(ch.command(200, cmd).is_ok());
    assert_eq!(ch.settings().temporary.map(|t| t.limit_ma), Some(8_000));
}

#[test]
fn scenario_clock_steps_forward_during_a_temporary_limit() {
    let mut ch = Charger::new(ChargerConfig::new(32_000), normal(16_000));
    let mut c = client();
    sync(&mut c, &mut ch, 0, BUILD);
    // 3600 s limit set at t = 0; 1800 s later the clock is stepped 1800 s forward.
    ch.command(
        0,
        Command::SetTemporaryLimit {
            limit_ma: 8_000,
            duration_s: 3_600,
        },
    )
    .unwrap();
    let t1 = 1_800_000;
    c.network_down();
    c.network_up(t1); // a network flap triggers an immediate query
    let out = sync(&mut c, &mut ch, t1, BUILD + 1_800 + 1_800);
    assert!(matches!(
        out,
        ReplyOutcome::Accepted {
            jump_s: Some(1_800),
            ..
        }
    ));
    assert!(c.jump_warning());
    // The limit keeps its monotonic end (t = 3600 s), neither shortened nor extended.
    assert_eq!(ch.state(t1 + 1_799_000).user_limit_ma, 8_000);
    assert_eq!(ch.state(3_600_001).user_limit_ma, 16_000);
}
