//! `m1-web-ui` task 2.7: the installer resource revisions (A10, D17), L1. The observer is fed the
//! digests of the documents the way the firmware's `state_context()` and the two GET handlers
//! feed it: from the manager and the applier, after each step.
use api::installer::LimitsView;
use api::revision::{limits_digest, system_digest, RevisionObserver};
use proptest::prelude::*;

use crate::installer::Rig;
use crate::installer_system::{
    put_display_text, put_led, put_part, put_system, put_wake, rig as system_rig, HOST_NAMES,
    VOLTAGE,
};

fn feed_limits(rig: &Rig, observer: &mut RevisionObserver) -> (LimitsView, u32) {
    let view = rig.applier.view(&rig.config);
    (view, observer.observe(limits_digest(&view)))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2000))]

    /// F-I11: the revision moves exactly when two successive observations differ, by one each
    /// time, from 0 at boot, whatever the sequence (an A, B, A excursion included).
    #[test]
    fn scenario_revision_follows_every_change(digests in proptest::collection::vec(0u64..4, 0..64)) {
        let mut observer = RevisionObserver::new();
        let mut expected = 0u32;
        let mut previous: Option<u64> = None;
        for d in digests {
            if previous.is_some_and(|p| p != d) {
                expected += 1;
            }
            previous = Some(d);
            prop_assert_eq!(observer.observe(d), expected);
            prop_assert_eq!(observer.revision(), expected);
        }
    }
}

#[test]
fn an_excursion_a_b_a_read_by_a_get_raises_the_counter_twice() {
    let mut observer = RevisionObserver::new();
    assert_eq!(observer.observe(1), 0, "the first observation only records");
    assert_eq!(observer.observe(1), 0);
    // B is seen only by a GET handler, then A is back for the next state.
    assert_eq!(observer.observe(2), 1);
    assert_eq!(observer.observe(1), 2);
}

#[test]
fn scenario_limits_stored_by_another_client() {
    let mut rig = Rig::new(Some(32_000), None);
    let mut observer = RevisionObserver::new();
    let (before, rev) = feed_limits(&rig, &mut observer);
    assert_eq!(rev, 0);

    // Another client stores a lower maximum. Each step a later `state_context` sees (staged,
    // stored, applied) that changes the document raises the counter by exactly one.
    let ticket = rig
        .put_limits(r#"{"max_current_ma":16000,"phases":1}"#)
        .expect("staged");
    let mut seen = (before, rev);
    step(&rig, &mut observer, &mut seen);
    rig.flash_all(true);
    step(&rig, &mut observer, &mut seen);
    rig.apply_all();
    step(&rig, &mut observer, &mut seen);
    assert!(rig.poll(ticket).is_some());
    step(&rig, &mut observer, &mut seen);
    assert!(seen.1 >= 1, "the store was seen at least once");
    // Reading again changes nothing.
    let settled = seen.1;
    step(&rig, &mut observer, &mut seen);
    assert_eq!(seen.1, settled);
    assert_eq!(seen.0.max_current_ma, Some(16_000));
}

/// Feeds the observer and checks it moved once if and only if the document did.
fn step(rig: &Rig, observer: &mut RevisionObserver, seen: &mut (LimitsView, u32)) {
    let (view, rev) = feed_limits(rig, observer);
    assert_eq!(
        rev,
        seen.1 + u32::from(view != seen.0),
        "{:?} -> {view:?}",
        seen.0
    );
    *seen = (view, rev);
}

#[test]
fn a_refused_limits_put_raises_nothing() {
    let mut rig = Rig::new(Some(32_000), None);
    let mut observer = RevisionObserver::new();
    feed_limits(&rig, &mut observer);
    // Out of range: refused with 422 before anything is staged.
    assert!(rig
        .put_limits(r#"{"max_current_ma":1000,"phases":1}"#)
        .is_err());
    let (_, rev) = feed_limits(&rig, &mut observer);
    assert_eq!(rev, 0);
}

#[test]
fn scenario_system_stored_by_another_client() {
    let mut rig = system_rig();
    let mut observer = RevisionObserver::new();
    assert_eq!(observer.observe(system_digest(rig.config.system())), 0);
    let body = r#"{"hostname":"nova-attic","sntp_server":"pool.ntp.org"}"#;
    let ex = put_system(&mut rig, body, true, &mut Vec::new());
    assert_eq!(ex.status, 200);
    assert_eq!(observer.observe(system_digest(rig.config.system())), 1);
    // The same PUT again changes nothing: the document is the same.
    put_system(&mut rig, body, true, &mut Vec::new());
    assert_eq!(observer.observe(system_digest(rig.config.system())), 1);
    // A refused PUT (an unknown field) changes nothing either.
    let bad = r#"{"hostname":"nova-garage"}"#;
    assert_eq!(put_system(&mut rig, bad, true, &mut Vec::new()).status, 400);
    assert_eq!(observer.observe(system_digest(rig.config.system())), 1);
}

/// m3-settings-by-subject D9: `system_rev` counts the two other parts of the record too.
#[test]
fn a_voltage_and_the_extra_host_names_move_the_system_revision() {
    let mut rig = system_rig();
    let mut observer = RevisionObserver::new();
    observer.observe(system_digest(rig.config.system()));
    for (route, body, revision) in [
        (VOLTAGE, r#"{"nominal_voltage_mv":240000}"#, 1),
        (VOLTAGE, r#"{"nominal_voltage_mv":240000}"#, 1),
        (HOST_NAMES, r#"{"extra_host_names":["a.lan"]}"#, 2),
        (HOST_NAMES, r#"{"extra_host_names":[]}"#, 3),
    ] {
        let ex = put_part(&mut rig, route, body, true, &mut Vec::new());
        assert_eq!(ex.status, 200, "{body}");
        let digest = system_digest(rig.config.system());
        assert_eq!(observer.observe(digest), revision, "{body}");
    }
}

/// Spec "LED settings stored by another client" (`m4-status-led`): each of the three values moves
/// `system_rev`.
#[test]
fn scenario_led_settings_stored_by_another_client() {
    let mut rig = system_rig();
    let mut observer = RevisionObserver::new();
    observer.observe(system_digest(rig.config.system()));
    for (body, revision) in [
        ((40, 5, 60), 0),
        ((20, 5, 60), 1),
        ((20, 0, 60), 2),
        ((20, 0, 120), 3),
        ((20, 0, 120), 3),
    ] {
        let (b, r, d) = body;
        let body =
            format!(r#"{{"brightness_pct":{b},"rest_brightness_pct":{r},"rest_delay_s":{d}}}"#);
        assert_eq!(put_led(&mut rig, &body, true).status, 200, "{body}");
        let digest = system_digest(rig.config.system());
        assert_eq!(observer.observe(digest), revision, "{body}");
    }
}

/// Spec "Display text stored by another client" (`m4-controller-display`).
#[test]
fn scenario_display_text_stored_by_another_client() {
    let mut rig = system_rig();
    let mut observer = RevisionObserver::new();
    observer.observe(system_digest(rig.config.system()));
    for (text, off_at_rest, revision) in [
        ("controller", true, 0),
        ("en", true, 1),
        ("fr", true, 2),
        ("fr", true, 2),
        ("fr", false, 3),
    ] {
        let body = format!(r#"{{"display_text":"{text}","off_at_rest":{off_at_rest}}}"#);
        assert_eq!(put_display_text(&mut rig, &body, true).status, 200);
        let digest = system_digest(rig.config.system());
        assert_eq!(observer.observe(digest), revision, "{body}");
    }
}

#[test]
fn each_wake_option_moves_the_system_revision() {
    let mut rig = system_rig();
    let mut observer = RevisionObserver::new();
    observer.observe(system_digest(rig.config.system()));
    for (wake, short, manual, revision) in [
        (true, false, false, 1),
        (true, true, false, 2),
        (true, true, false, 2),
        (false, true, false, 3),
        (false, true, true, 4),
    ] {
        let body =
            format!(r#"{{"wake_vehicle":{wake},"short_charge":{short},"manual_start":{manual}}}"#);
        assert_eq!(put_wake(&mut rig, &body, true).status, 200);
        assert_eq!(
            observer.observe(system_digest(rig.config.system())),
            revision
        );
    }
}

#[test]
fn the_digests_tell_every_field_apart() {
    let rig = system_rig();
    let base = rig.config.system().clone();
    let d0 = system_digest(&base);
    let mut variants = Vec::new();
    let mut v = base.clone();
    v.nominal_voltage_mv += 1;
    variants.push(v);
    let mut v = base.clone();
    v.hostname.clear();
    let _ = v.hostname.push_str("nova-other");
    variants.push(v);
    let mut v = base.clone();
    v.wifi_ssid.clear();
    variants.push(v);
    let mut v = base.clone();
    v.sntp_server.clear();
    variants.push(v);
    let mut v = base.clone();
    v.extra_host_names.clear();
    variants.push(v);
    let mut v = base.clone();
    v.display_off_at_rest = false;
    variants.push(v);
    for v in variants {
        assert_ne!(system_digest(&v), d0);
    }
    let a = LimitsView {
        max_current_ma: Some(1),
        phases: 1,
        phases_defaulted: false,
        saved: true,
        apply_pending: false,
    };
    for b in [
        LimitsView {
            max_current_ma: Some(2),
            ..a
        },
        LimitsView {
            max_current_ma: None,
            ..a
        },
        LimitsView { phases: 3, ..a },
        LimitsView { saved: false, ..a },
        LimitsView {
            apply_pending: true,
            ..a
        },
    ] {
        assert_ne!(limits_digest(&a), limits_digest(&b));
    }
    // A record that became unreadable, against one that is absent.
    let absent = LimitsView {
        max_current_ma: None,
        ..a
    };
    let unreadable = LimitsView {
        phases_defaulted: true,
        ..absent
    };
    assert_ne!(limits_digest(&absent), limits_digest(&unreadable));
}

#[test]
fn the_solar_digest_tells_every_field_apart() {
    use api::revision::solar_digest;
    use evse_core::solar::{Battery, Reference, Settings};

    let base = Settings::DEFAULT;
    let d0 = solar_digest(&base, 90);
    assert_ne!(solar_digest(&base, 91), d0);
    let changes: [fn(&mut Settings); 6] = [
        |s| s.enabled = true,
        |s| s.reference = Reference::SolarPower,
        |s| s.accepted_w = 1,
        |s| s.hold_s += 1,
        |s| s.battery = Battery::BatteryFirst,
        |s| s.battery = Battery::CarFirst,
    ];
    let mut digests = vec![d0];
    for change in changes {
        let mut one = base;
        change(&mut one);
        digests.push(solar_digest(&one, 90));
    }
    digests.sort_unstable();
    digests.dedup();
    assert_eq!(digests.len(), 7);
}
