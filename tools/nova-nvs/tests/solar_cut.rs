//! A power cut inside the flash calls of a solar store (change `m2-solar-divert`, task 2.4, design
//! S6): the record that `ConfigManager` writes, on the map of the firmware, cut all along. The
//! next boot finds the old installer record or the new one, never a mix nor a damaged one. L1.
use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};

use config::{ConfigManager, Op, RecordBytes, RecordKey, SolarUpdate, Step};
use evse_core::shedding;
use evse_core::solar::{Battery, Reference, Settings};
use nova_nvs::{build_image, load_records, SheddingSpec, Spec};
use nvs_map::{RamFlash, RecordMap};

const SIZE: u32 = 0x5000;

const NEW: SolarUpdate = SolarUpdate {
    settings: Settings {
        enabled: true,
        reference: Reference::SolarPower,
        accepted_w: 5_000,
        hold_s: 3_600,
        battery: Battery::CarFirst,
    },
    refresh_delay_s: 45,
};

fn block_on<F: Future>(f: F) -> F::Output {
    match pin!(f)
        .as_mut()
        .poll(&mut Context::from_waker(Waker::noop()))
    {
        Poll::Ready(v) => v,
        Poll::Pending => unreachable!("RamFlash never pends"),
    }
}

fn boot(image: &[u8]) -> ConfigManager {
    let records = load_records(image).expect("the image loads");
    let stored: Vec<(RecordKey, &[u8])> = records.iter().map(|(k, b)| (*k, b.as_slice())).collect();
    ConfigManager::load(&stored, [1, 2, 3])
}

/// Stores `bytes` on a copy of `image`, with a power cut after `cut` more bytes. Returns the flash
/// after it and the sectors erased.
fn store(image: &[u8], key: RecordKey, bytes: &[u8], cut: Option<usize>) -> (Vec<u8>, u32) {
    let mut map = RecordMap::new(RamFlash::new(image.to_vec()), 0..SIZE).expect("five sectors");
    block_on(map.load(|_, _| {})).expect("the image loads");
    let erases = map.flash().stats().erases;
    map.flash().cut_after = cut;
    let done = block_on(map.store(key, bytes)).is_ok();
    assert!(done || cut.is_some(), "an uncut store succeeds");
    let erased = map.flash().stats().erases - erases;
    (map.flash().bytes().to_vec(), erased)
}

/// What the manager writes for [`NEW`] on this unit.
fn solar_record(image: &[u8]) -> RecordBytes {
    let mut m = boot(image);
    m.image_confirmed();
    m.stage_solar(NEW).expect("staged");
    match m.poll_write(0) {
        Some(Step::Run(Op::Write {
            key: RecordKey::Installer,
            bytes,
        })) => bytes,
        other => panic!("one installer write expected, got {other:?}"),
    }
}

/// Cuts the solar store on `image` every `step` bytes until one is not cut any more. Returns how
/// many cuts gave the old and the new settings.
fn cut_everywhere(image: &[u8], step: usize) -> (u32, u32) {
    let bytes = solar_record(image);
    let old = boot(image);
    let new_shedding = shedding::Settings {
        refresh_delay_s: NEW.refresh_delay_s,
        ..old.shedding()
    };
    let (complete, _) = store(image, RecordKey::Installer, &bytes, None);
    let (mut olds, mut news) = (0, 0);
    for cut in (0..).step_by(step) {
        let (flash, _) = store(image, RecordKey::Installer, &bytes, Some(cut));
        let m = boot(&flash);
        assert!(!m.warnings().installer_unreadable, "cut after {cut} B");
        assert_eq!(m.accepted_installer_max_ma(), 32_000, "cut after {cut} B");
        assert_eq!(m.installer_phases(), 3, "cut after {cut} B");
        assert_eq!(m.boot_settings(), old.boot_settings(), "cut after {cut} B");
        let settings = (m.solar(), m.shedding());
        if settings == (NEW.settings, new_shedding) {
            news += 1;
        } else {
            assert_eq!(
                settings,
                (Settings::DEFAULT, old.shedding()),
                "after {cut} B"
            );
            assert_eq!(news, 0, "the old settings are back after {cut} B");
            olds += 1;
        }
        if flash == complete {
            return (olds, news);
        }
    }
    unreachable!("a store writes a bounded number of bytes")
}

fn unit() -> Vec<u8> {
    let spec = Spec {
        installer_max_ma: Some(32_000),
        installer_phases: Some(3),
        shedding: Some(SheddingSpec {
            power_limit_w: Some(9_000),
            ..SheddingSpec::default()
        }),
        user_limit_ma: Some(16_000),
        installer_pin: Some("123456".into()),
        pin_salt: Some([7; 16]),
        ..Spec::default()
    };
    build_image(&spec, SIZE).expect("a valid spec")
}

#[test]
fn a_cut_solar_store_gives_the_old_or_the_new_settings() {
    let (olds, news) = cut_everywhere(&unit(), 1);
    assert!(olds > 0 && news > 0, "{olds} old, {news} new");
}

/// The same when the store collects garbage first: a sector is erased and the live records move.
#[test]
fn a_cut_collecting_solar_store_gives_the_old_or_the_new_settings() {
    let mut image = unit();
    let bytes = solar_record(&image);
    let records = load_records(&image).expect("loads");
    let (_, user) = records
        .iter()
        .find(|(key, _)| *key == RecordKey::User)
        .expect("a user record");
    let mut stores = 0;
    while store(&image, RecordKey::Installer, &bytes, None).1 == 0 {
        image = store(&image, RecordKey::User, user, None).0;
        stores += 1;
        assert!(stores < 5_000, "no collecting store");
    }
    let (olds, news) = cut_everywhere(&image, 7);
    assert!(olds > 0 && news > 0, "{olds} old, {news} new");
}
