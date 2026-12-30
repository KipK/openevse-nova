//! L1 round trip of task 2.5: what the tool writes, read back through the map and
//! `ConfigManager::load`, exactly as the firmware boot does.
use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};

use config::{classify_nvs, ConfigManager, NvsContent, PinStatus, RecordKey, NVS_SECTOR_SIZE};
use evse_core::charger::Mode;
use evse_core::shedding::{Fallback, Settings};
use nova_nvs::{
    build_image, cli, inspect_image, load_records, Spec, SystemSpec, RFID_FIXTURE_BADGES,
};
use nvs_map::{RamFlash, RecordMap};

/// The `nvs` partition of `partitions/min_spiffs.csv`.
const SIZE: u32 = 0x5000;

fn manager(image: &[u8]) -> ConfigManager {
    let records = load_records(image).expect("the image loads");
    let stored: Vec<(RecordKey, &[u8])> = records.iter().map(|(k, b)| (*k, b.as_slice())).collect();
    ConfigManager::load(&stored, [1, 2, 3])
}

fn sectors(image: &[u8]) -> Vec<&[u8]> {
    image.chunks(NVS_SECTOR_SIZE).collect()
}

fn run(args: &[&str], stdin: &str) -> Result<String, String> {
    let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
    cli::run(&args, &mut stdin.as_bytes())
}

fn temp(name: &str) -> String {
    let dir = std::env::temp_dir().join(format!("nova-nvs-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir.join(name).to_str().unwrap().to_string()
}

#[test]
fn scenario_bench_image_boots_commissioned_off_and_claimed() {
    let spec = Spec {
        installer_max_ma: Some(16_000),
        installer_phases: Some(1),
        user_off: true,
        installer_pin: Some("123456".into()),
        pin_salt: Some([7; 16]),
        ..Spec::default()
    };
    let image = build_image(&spec, SIZE).unwrap();
    let m = manager(&image);
    assert!(m.is_commissioned());
    assert_eq!(m.accepted_installer_max_ma(), 16_000);
    assert_eq!(m.boot_settings().mode, Mode::Off);
    assert_eq!(m.pin_status(), PinStatus::Claimed);
    assert!(!m.warnings().user_settings_lost);
}

#[test]
fn scenario_image_is_a_nova_map_never_upstream() {
    let image = build_image(&Spec::default(), SIZE).unwrap();
    // Nothing stored: still an erased partition (the firmware boots it as fresh).
    assert_eq!(classify_nvs(sectors(&image)), NvsContent::Blank);
    let spec = Spec {
        installer_max_ma: Some(16_000),
        installer_phases: Some(1),
        ..Spec::default()
    };
    let image = build_image(&spec, SIZE).unwrap();
    assert_eq!(image.len(), SIZE as usize);
    assert_eq!(classify_nvs(sectors(&image)), NvsContent::Other);
}

#[test]
fn scenario_l2_fixture_carries_esp_emu_credentials() {
    let out = temp("l2.bin");
    run(
        &[
            "provision",
            "--out",
            &out,
            "--size",
            "0x5000",
            "--fixture",
            "l2",
        ],
        "",
    )
    .unwrap();
    let m = manager(&std::fs::read(&out).unwrap());
    assert_eq!(m.system().wifi_ssid.as_str(), "myssid");
    assert_eq!(m.system().wifi_psk.expose(), b"mypassword");
    assert_eq!(m.pin_status(), PinStatus::Unclaimed);
    assert!(!m.is_commissioned());
}

#[test]
fn scenario_sntp_server_is_stored_as_given_and_may_be_empty() {
    for (given, stored) in [
        (&["--sntp-server", "10.0.2.1"][..], "10.0.2.1"),
        (&["--sntp-server", ""][..], ""),
        (&[][..], "pool.ntp.org"),
    ] {
        let out = temp("sntp.bin");
        let mut args = vec![
            "provision",
            "--out",
            &out,
            "--size",
            "0x5000",
            "--fixture",
            "l2",
        ];
        args.extend_from_slice(given);
        run(&args, "").unwrap();
        let m = manager(&std::fs::read(&out).unwrap());
        assert_eq!(m.system().sntp_server.as_str(), stored);
    }
    let out = temp("sntp-bad.bin");
    let args = [
        "provision",
        "--out",
        &out,
        "--size",
        "0x5000",
        "--fixture",
        "l2",
        "--sntp-server",
        "bad name",
    ];
    assert!(
        run(&args, "").is_err(),
        "an invalid server is refused by config's validator"
    );
}

#[test]
fn scenario_ap_password_from_stdin_is_applied_and_never_printed() {
    let out = temp("ap.bin");
    let psk = "correct-horse-ap";
    let text = run(
        &[
            "provision",
            "--out",
            &out,
            "--size",
            "0x5000",
            "--secrets",
            "-",
        ],
        &format!("ap_psk={psk}\n"),
    )
    .unwrap();
    assert!(!text.contains(psk));
    let m = manager(&std::fs::read(&out).unwrap());
    assert_eq!(m.ap_password_for_next_start().expose(), psk.as_bytes());
    assert!(!m.ap_password_default_in_force());
}

#[test]
fn scenario_without_ap_password_the_default_applies() {
    let image = build_image(&Spec::default(), SIZE).unwrap();
    assert!(manager(&image).ap_password_default_in_force());
}

#[test]
fn scenario_invalid_ap_password_is_refused_without_echo() {
    for bad in ["short", &"x".repeat(64), "tab\tbad-pass"] {
        let out = temp("bad.bin");
        let err = run(
            &[
                "provision",
                "--out",
                &out,
                "--size",
                "0x5000",
                "--secrets",
                "-",
            ],
            &format!("ap_psk={bad}\n"),
        )
        .unwrap_err();
        assert!(err.contains("ap_psk"), "{err}");
        assert!(!err.contains(bad), "the error quotes the secret");
    }
}

#[test]
fn scenario_secrets_are_refused_on_the_command_line() {
    for flag in ["--ap-psk", "--wifi-psk", "--installer-pin"] {
        let err = run(
            &[
                "provision",
                "--out",
                "x",
                "--size",
                "0x5000",
                flag,
                "secretvalue",
            ],
            "",
        )
        .unwrap_err();
        assert!(err.contains("unknown argument"), "{err}");
    }
}

#[test]
fn scenario_size_comes_from_the_partition_table() {
    let csv = temp("table.csv");
    let table = std::fs::read_to_string("../../partitions/min_spiffs.csv").unwrap();
    std::fs::write(&csv, table).unwrap();
    let out = temp("t.bin");
    let text = run(
        &[
            "provision",
            "--out",
            &out,
            "--partition-table",
            &csv,
            "--fixture",
            "l2",
        ],
        "",
    )
    .unwrap();
    assert_eq!(std::fs::read(&out).unwrap().len(), 0x5000);
    assert!(
        text.contains("write-bin") && text.contains("0x9000"),
        "{text}"
    );
}

#[test]
fn scenario_inspect_lists_records_without_values() {
    let spec = Spec {
        system: Some(SystemSpec::new("myssid", "mypassword")),
        installer_max_ma: Some(16_000),
        installer_phases: Some(1),
        ap_psk: Some("ap-password-1".into()),
        ..Spec::default()
    };
    let lines = inspect_image(&build_image(&spec, SIZE).unwrap())
        .unwrap()
        .join("\n");
    assert!(lines.contains("System: ok") && lines.contains("Provisioning: ok"));
    assert!(!lines.contains("mypassword") && !lines.contains("ap-password-1"));
}

#[test]
fn scenario_bad_sizes_and_values_are_refused() {
    assert!(build_image(&Spec::default(), 0x2000).is_err());
    assert!(build_image(&Spec::default(), 0x5001).is_err());
    let spec = Spec {
        installer_max_ma: Some(1),
        installer_phases: Some(1),
        ..Spec::default()
    };
    assert!(build_image(&spec, SIZE).is_err());
}

#[test]
fn inspect_compares_the_ap_password_without_printing_it() {
    let path = temp("check.bin");
    let psk = "test-ap-psk-1";
    let spec = Spec {
        ap_psk: Some(psk.into()),
        ..Spec::default()
    };
    std::fs::write(&path, build_image(&spec, SIZE).unwrap()).unwrap();
    let check = |stdin: &str| run(&["inspect", &path, "--secrets", "-"], stdin);
    let same = check(&format!("ap_psk={psk}\n")).unwrap();
    assert!(
        same.contains("ap_psk: matches") && !same.contains(psk),
        "{same}"
    );
    let other = check("ap_psk=other-test-psk\n").unwrap();
    assert!(other.contains("ap_psk: differs"), "{other}");
    assert!(check("wifi_psk=mypassword\n").is_err());
    let blank = temp("blank.bin");
    std::fs::write(&blank, build_image(&Spec::default(), SIZE).unwrap()).unwrap();
    let absent = run(
        &["inspect", &blank, "--secrets", "-"],
        "ap_psk=test-ap-psk-1\n",
    )
    .unwrap();
    assert!(absent.contains("ap_psk: absent"), "{absent}");
}

/// `--phases` (m2-phases-energy-meter D9, task 2.8): an installer record holds the phase count, so
/// `--installer-max-ma` without it is an error (evolve-nvs-config 4.2).
#[test]
fn an_installer_record_needs_the_phase_count() {
    let spec = |phases| Spec {
        installer_max_ma: Some(32_000),
        installer_phases: phases,
        ..Spec::default()
    };
    for phases in [1, 3] {
        let m = manager(&build_image(&spec(Some(phases)), SIZE).unwrap());
        assert_eq!(m.accepted_installer_max_ma(), 32_000, "{phases}");
        assert_eq!(m.installer_phases(), phases);
        assert!(!m.installer_phases_defaulted(), "{phases}");
        assert_eq!(m.charger_config().installer_phases, phases);
    }
    let err = build_image(&spec(None), SIZE).expect_err("refused");
    assert!(err.contains("--phases"), "{err}");
    let out = temp("phases.bin");
    let size = format!("{SIZE}");
    let args = |phases: &'static str| {
        [
            "provision",
            "--out",
            &out,
            "--size",
            &size,
            "--installer-max-ma",
            "32000",
            "--phases",
            phases,
        ]
        .map(String::from)
    };
    run(&args("3").each_ref().map(String::as_str), "").expect("three-phase");
    let m = manager(&std::fs::read(&out).unwrap());
    assert_eq!(m.installer_phases(), 3);
    assert!(run(&args("2").each_ref().map(String::as_str), "").is_err());
    let no_installer = Spec {
        installer_phases: Some(3),
        ..Spec::default()
    };
    assert!(build_image(&no_installer, SIZE).is_err());
}

/// m2-load-shedding task 2.5: the `--shedding-*` flags write settings in the installer record, which
/// a boot reads back; `inspect` names its format.
#[test]
fn shedding_options_are_read_back() {
    let out = temp("shedding.bin");
    let provision = |extra: &[&str]| {
        let mut args = vec!["provision", "--out", &out, "--size", "0x5000"];
        args.extend_from_slice(extra);
        run(&args, "")?;
        let image = std::fs::read(&out).unwrap();
        Ok::<_, String>((manager(&image), inspect_image(&image).unwrap().join("\n")))
    };
    let limits = ["--installer-max-ma", "32000", "--phases", "3"];
    let with = |extra: &[&'static str]| [&limits[..], extra].concat();

    let (m, lines) = provision(&with(&[
        "--shedding-power-limit-w",
        "9000",
        "--shedding-current-limit-ma",
        "25000",
        "--shedding-refresh-delay-s",
        "20",
        "--shedding-fallback",
        "min",
        "--shedding-rise-filter-s",
        "0",
    ]))
    .expect("valid");
    let set = Settings {
        enabled: true,
        power_limit_w: 9_000,
        current_limit_ma: 25_000,
        refresh_delay_s: 20,
        fallback: Fallback::Min,
        rise_filter_s: 0,
    };
    assert_eq!(m.shedding(), set);
    assert_eq!(m.accepted_installer_max_ma(), 32_000);
    assert_eq!(m.installer_phases(), 3);
    assert!(!m.installer_phases_defaulted());
    assert!(lines.contains("Installer: ok, 0x80"), "{lines}");

    // One option is enough; the others keep their defaults.
    let (m, _) = provision(&with(&["--shedding-power-limit-w", "9000"])).expect("valid");
    let defaults = Settings {
        enabled: true,
        power_limit_w: 9_000,
        ..Settings::DISABLED
    };
    assert_eq!(m.shedding(), defaults);
    for none_set in [&with(&["--shedding-disabled"])[..], &limits] {
        let (m, _) = provision(none_set).expect("valid");
        assert_eq!(m.shedding(), Settings::DISABLED);
    }

    for (args, names) in [
        (with(&["--shedding-rise-filter-s", "10"]), "power_limit_w"),
        (
            with(&[
                "--shedding-power-limit-w",
                "9000",
                "--shedding-refresh-delay-s",
                "2",
            ]),
            "refresh_delay_s",
        ),
        (
            vec!["--installer-max-ma", "32000", "--shedding-disabled"],
            "--phases",
        ),
        (vec!["--shedding-disabled"], "--installer-max-ma"),
    ] {
        let err = provision(&args).expect_err("refused");
        assert!(err.contains(names), "{err}");
    }
}

/// m2-solar-divert task 2.5: the `--solar` flags write settings in the installer record and
/// `--user-solar` a user record in mode Solar, which a boot reads back; `inspect` shows both.
#[test]
fn solar_options_and_mode_solar_are_read_back() {
    use evse_core::solar::{self, Battery, Reference};
    let out = temp("solar.bin");
    let provision = |extra: &[&str]| {
        let mut args = vec!["provision", "--out", &out, "--size", "0x5000"];
        args.extend_from_slice(extra);
        run(&args, "")?;
        let image = std::fs::read(&out).unwrap();
        Ok::<_, String>((manager(&image), run(&["inspect", &out], "").unwrap()))
    };
    let limits = ["--installer-max-ma", "32000", "--phases", "3"];
    let with = |extra: &[&'static str]| [&limits[..], extra].concat();

    let (m, lines) = provision(&with(&[
        "--solar-reference",
        "solar_power",
        "--solar-accepted-grid-power-w",
        "400",
        "--solar-hold-s",
        "600",
        "--solar-battery",
        "car_first",
        "--shedding-power-limit-w",
        "9000",
        "--shedding-refresh-delay-s",
        "45",
        "--user-solar",
    ]))
    .expect("valid");
    let set = solar::Settings {
        enabled: true,
        reference: Reference::SolarPower,
        accepted_w: 400,
        hold_s: 600,
        battery: Battery::CarFirst,
    };
    assert_eq!(m.solar(), set);
    assert_eq!(m.shedding().power_limit_w, 9_000);
    assert_eq!(m.shedding().refresh_delay_s, 45);
    assert_eq!(m.installer_phases(), 3);
    assert_eq!(m.boot_settings().mode, Mode::Solar);
    assert_eq!(m.boot_settings().permanent_ma, 32_000);
    assert!(!m.warnings().user_settings_lost && !m.warnings().installer_unreadable);
    let line = |key: &str| {
        let mut found = lines.lines().filter(|l| l.starts_with(key));
        found.next().expect("one line per record").to_string()
    };
    assert_eq!(
        line("Installer"),
        "Installer: ok, 0x80 (24 B), solar on: reference solar_power, accepted 400 W, hold 600 s, \
         battery car_first"
    );
    let user = line("User");
    assert!(
        user.starts_with("User: ok, 0x80") && user.ends_with(", mode solar"),
        "{user}"
    );

    // The option alone, without shedding.
    let (m, lines) = provision(&with(&["--solar"])).expect("valid");
    let on = solar::Settings {
        enabled: true,
        ..solar::Settings::DEFAULT
    };
    assert_eq!((m.solar(), m.shedding()), (on, Settings::DISABLED));
    assert!(lines.contains("solar on: reference grid"), "{lines}");
    // Off with another setting kept, then everything at its default.
    let (m, lines) = provision(&with(&["--solar-disabled", "--solar-hold-s", "0"])).expect("valid");
    assert!(!m.solar().enabled && m.solar().hold_s == 0);
    assert!(lines.contains("solar off: reference grid"), "{lines}");
    let (m, lines) = provision(&with(&["--solar-disabled"])).expect("valid");
    assert_eq!(m.solar(), solar::Settings::DEFAULT);
    assert!(!lines.contains("solar"), "{lines}");
    // Mode Solar with the option off can be built: the L2 image of that state.
    let (m, _) = provision(&with(&["--user-solar"])).expect("valid");
    assert_eq!(m.boot_settings().mode, Mode::Solar);
    assert!(!m.solar().enabled);

    for (args, names) in [
        (with(&["--solar-hold-s", "4000"]), "hold_s"),
        (
            with(&["--solar-accepted-grid-power-w", "6000"]),
            "accepted_grid_power_w",
        ),
        (with(&["--solar-reference", "sun"]), "reference"),
        (with(&["--solar-battery", "last"]), "battery"),
        (with(&["--user-off", "--user-solar"]), "--user-solar"),
        (vec!["--installer-max-ma", "32000", "--solar"], "--phases"),
        (vec!["--solar"], "--installer-max-ma"),
    ] {
        let err = provision(&args).expect_err("refused");
        assert!(err.contains(names), "{err}");
    }
}

// ---- m2-mqtt-client task 2.6 ----

const MQTT_ARGS: [&str; 18] = [
    "--mqtt-host",
    "192.168.1.10",
    "--mqtt-user",
    "nova",
    "--mqtt-client-id",
    "nova-bench",
    "--mqtt-base-topic",
    "nova/bench",
    "--mqtt-grid-power-topic",
    "linky/power",
    "--mqtt-grid-current-l1-topic",
    "linky/i1",
    "--mqtt-grid-current-l2-topic",
    "linky/i2",
    "--mqtt-grid-current-l3-topic",
    "linky/i3",
    "--mqtt-grid-voltage-topic",
    "linky/u",
];

fn provision_mqtt(extra: &[&str], stdin: &str) -> Result<(String, String), String> {
    // One file per call: the tests run in parallel and would read each other's image.
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let out = temp(&format!("mqtt-{n}.bin"));
    let mut args = vec!["provision", "--out", &out, "--size", "0x5000"];
    args.extend_from_slice(extra);
    let text = run(&args, stdin)?;
    Ok((text, out))
}

#[test]
fn scenario_mqtt_record_from_flags_and_a_password_on_stdin() {
    let password = "broker-pass-9";
    let mut args = MQTT_ARGS.to_vec();
    args.extend([
        "--mqtt-topic",
        "grid_power_limit=linky/limit",
        "--mqtt-topic",
        "battery_power=home/battery",
        "--mqtt-topic",
        "solar_power=home/solar",
        "--mqtt-port",
        "8883",
        "--mqtt-protocol",
        "3.1.1",
        "--secrets",
        "-",
    ]);
    let (text, out) = provision_mqtt(&args, &format!("mqtt_password={password}\n")).unwrap();
    assert!(!text.contains(password));
    let m = manager(&std::fs::read(&out).unwrap());
    let mqtt = m.mqtt();
    assert!(mqtt.enabled);
    assert_eq!(mqtt.host.as_str(), "192.168.1.10");
    assert_eq!(mqtt.port, 8883);
    assert_eq!(mqtt.protocol.as_str(), "3.1.1");
    assert_eq!(
        (mqtt.client_id.as_str(), mqtt.user.as_str()),
        ("nova-bench", "nova")
    );
    assert_eq!(mqtt.base_topic.as_str(), "nova/bench");
    assert_eq!(mqtt.password.expose(), password.as_bytes());
    let topics: Vec<&str> = mqtt.topics().iter().map(|(_, t)| *t).collect();
    assert_eq!(
        topics,
        [
            "linky/power",
            "linky/i1",
            "linky/i2",
            "linky/i3",
            "linky/u",
            "linky/limit",
            "home/battery",
            "home/solar"
        ]
    );
    assert!(!m.warnings().mqtt_config_unreadable);
}

#[test]
fn scenario_mqtt_use_retained_flag_is_read_back() {
    let (_, out) = provision_mqtt(&MQTT_ARGS, "").unwrap();
    assert!(
        !manager(&std::fs::read(&out).unwrap())
            .mqtt()
            .measurements
            .use_retained
    );
    let mut args = MQTT_ARGS.to_vec();
    args.push("--mqtt-use-retained");
    let (_, out) = provision_mqtt(&args, "").unwrap();
    let m = manager(&std::fs::read(&out).unwrap());
    assert!(m.mqtt().measurements.use_retained);
    assert!(m.mqtt().enabled && !m.warnings().mqtt_config_unreadable);
    // The flag alone, without a host, is refused like the other MQTT options.
    let err = provision_mqtt(&["--mqtt-use-retained"], "").unwrap_err();
    assert!(err.contains("--mqtt-host"), "{err}");
}

#[test]
fn mqtt_option_flags_are_read_back() {
    let options = |args: &[&str]| {
        let (_, out) = provision_mqtt(args, "").unwrap();
        let m = manager(&std::fs::read(&out).unwrap());
        (m.mqtt().home_assistant, m.mqtt().accept_commands)
    };
    assert_eq!(options(&MQTT_ARGS), (false, false));
    for (flag, expected) in [
        ("--mqtt-home-assistant", (true, false)),
        ("--mqtt-accept-commands", (false, true)),
    ] {
        let mut args = MQTT_ARGS.to_vec();
        args.push(flag);
        assert_eq!(options(&args), expected, "{flag}");
        // The flag alone, without a host, is refused like the other MQTT options.
        let err = provision_mqtt(&[flag], "").unwrap_err();
        assert!(err.contains("--mqtt-host"), "{err}");
    }
}

#[test]
fn scenario_mqtt_password_is_refused_from_a_file_and_the_command_line() {
    let file = temp("mqtt-secrets.txt");
    std::fs::write(&file, "mqtt_password=from-a-file\n").unwrap();
    let mut args = MQTT_ARGS.to_vec();
    args.extend(["--secrets", &file]);
    let err = provision_mqtt(&args, "").unwrap_err();
    assert!(
        err.contains("stdin only") && !err.contains("from-a-file"),
        "{err}"
    );
    let mut args = MQTT_ARGS.to_vec();
    args.extend(["--mqtt-password", "on-the-command-line"]);
    let err = provision_mqtt(&args, "").unwrap_err();
    assert!(err.contains("unknown argument"), "{err}");
}

#[test]
fn scenario_mqtt_refusals_name_the_field_never_the_password() {
    let pw = "stdin-only-pw-1";
    let no_user = [
        "--mqtt-host",
        "broker",
        "--mqtt-client-id",
        "c",
        "--mqtt-base-topic",
        "nova/x",
        "--secrets",
        "-",
    ];
    let err = provision_mqtt(&no_user, &format!("mqtt_password={pw}\n")).unwrap_err();
    assert!(err.contains("password") && !err.contains(pw), "{err}");
    let err = provision_mqtt(
        &["--mqtt-host", "broker", "--mqtt-base-topic", "nova/x"],
        "",
    )
    .unwrap_err();
    assert!(err.contains("--mqtt-client-id"), "{err}");
    let err = provision_mqtt(&["--mqtt-user", "nova"], "").unwrap_err();
    assert!(err.contains("--mqtt-host"), "{err}");
    let mut args = MQTT_ARGS.to_vec();
    args.extend(["--mqtt-topic", "grid_powr_limit=a/b"]);
    let err = provision_mqtt(&args, "").unwrap_err();
    assert!(
        err.contains("grid_power_limit|battery_power|solar_power=<topic>"),
        "{err}"
    );
    let long = "t".repeat(53);
    let mut args = MQTT_ARGS.to_vec();
    args.extend(["--mqtt-grid-voltage-topic", &long]);
    let err = provision_mqtt(&args, "").unwrap_err();
    assert!(err.contains("grid_voltage_topic"), "{err}");
}

#[test]
fn scenario_inspect_reports_whether_the_mqtt_record_decodes_never_a_value() {
    let pw = "inspect-secret-pw";
    let mut args = MQTT_ARGS.to_vec();
    args.extend(["--secrets", "-"]);
    let (_, out) = provision_mqtt(&args, &format!("mqtt_password={pw}\n")).unwrap();
    let image = std::fs::read(&out).unwrap();
    let lines = inspect_image(&image).unwrap().join("\n");
    assert!(lines.contains("Mqtt: ok, 0x80"), "{lines}");
    assert!(!lines.contains(pw) && !lines.contains("192.168") && !lines.contains("linky"));
    // A damaged record reads as unreadable, still without a value.
    let mut damaged = image.clone();
    let at = damaged
        .windows(12)
        .position(|w| w == b"192.168.1.10")
        .expect("the record is stored in plain postcard");
    damaged[at] ^= 1;
    let lines = inspect_image(&damaged).unwrap().join("\n");
    assert!(lines.contains("Mqtt: unreadable"), "{lines}");
}

/// `inspect` on the default image with this record.
fn inspect_with(key: RecordKey, record: &[u8]) -> Vec<String> {
    let mut flash = RamFlash::new(build_image(&Spec::default(), SIZE).unwrap());
    {
        let mut map = RecordMap::new(&mut flash, 0..SIZE).unwrap();
        map.keep_every_kind();
        let mut store = pin!(map.store(key, record));
        let stored = store.as_mut().poll(&mut Context::from_waker(Waker::noop()));
        assert!(matches!(stored, Poll::Ready(Ok(()))));
    }
    inspect_image(flash.bytes()).unwrap()
}

/// m4-rfid 2.4: `inspect` says that the badge record decodes, no number, name nor option.
#[test]
fn inspect_shows_no_badge_number_nor_name() {
    let golden = include_bytes!("../../../crates/config/tests/golden/rfid_80.bin");
    let lines = inspect_with(RecordKey::Rfid, golden);
    assert!(
        lines.contains(&"Rfid: ok, 0x80 (520 B)".to_string()),
        "{lines:?}"
    );
}

/// m3-http-inputs 1.2: `inspect` says that the input token record decodes, not its verifier, and the
/// version of a record with HTTP inputs.
#[test]
fn inspect_shows_no_verifier() {
    let golden = include_bytes!("../../../crates/config/tests/golden/input_token_80.bin");
    let lines = inspect_with(RecordKey::InputToken, golden);
    assert!(
        lines.contains(&"InputToken: ok, 0x80 (38 B)".to_string()),
        "{lines:?}"
    );
    let golden = include_bytes!("../../../crates/config/tests/golden/vehicle_81.bin");
    let lines = inspect_with(RecordKey::Vehicle, golden);
    let vehicle = |l: &String| l.starts_with("Vehicle: ok, 0x81 (44 B)");
    assert!(lines.iter().any(vehicle), "{lines:?}");
}

/// m4-rfid 3.2: `--rfid` writes the access record with the two test badges, which a boot reads
/// back; neither the output nor `inspect` shows a number or a name.
#[test]
fn rfid_fixtures_are_read_back_and_show_no_badge() {
    for (value, required, remote_start) in [
        ("free", false, false),
        ("required", true, false),
        ("remote", true, true),
    ] {
        let out = temp(&format!("rfid-{value}.bin"));
        let printed = run(
            &[
                "provision",
                "--out",
                &out,
                "--size",
                "0x5000",
                "--rfid",
                value,
            ],
            "",
        )
        .unwrap();
        let image = std::fs::read(&out).unwrap();
        let manager = manager(&image);
        let rfid = manager.rfid();
        assert_eq!(
            (rfid.required(), rfid.remote_start()),
            (required, remote_start)
        );
        for (name, number) in RFID_FIXTURE_BADGES {
            assert!(rfid.slot_of(number).is_some(), "{name}");
        }
        let lines = inspect_image(&image).unwrap().join("\n");
        for text in [&printed, &lines] {
            for hidden in ["Test A", "Test B", "04a1b2c3", "5a6b7c8d", "04, a1"] {
                assert!(
                    !text.to_lowercase().contains(&hidden.to_lowercase()),
                    "{text}"
                );
            }
        }
    }
    let out = temp("rfid-bad.bin");
    assert!(run(
        &[
            "provision",
            "--out",
            &out,
            "--size",
            "0x5000",
            "--rfid",
            "on"
        ],
        ""
    )
    .is_err());
}

/// m3-vehicle-data 2.4: the `--vehicle-*` flags write the vehicle record, which a boot reads back;
/// `inspect` names the topics that are set and prints none.
#[test]
fn vehicle_options_are_read_back_and_no_topic_is_printed() {
    let out = temp("vehicle.bin");
    let provision = |extra: &[&str]| {
        let mut args = vec!["provision", "--out", &out, "--size", "0x5000"];
        args.extend_from_slice(extra);
        run(&args, "")?;
        let image = std::fs::read(&out).unwrap();
        let lines = run(&["inspect", &out], "").unwrap();
        Ok::<_, String>((manager(&image), lines))
    };
    let (m, lines) = provision(&[
        "--vehicle-soc-topic",
        "garage/car/battery",
        "--vehicle-range-topic",
        "garage/car/distance",
        "--vehicle-range-unit",
        "mi",
        "--vehicle-charge-limit-topic",
        "garage/car/stop",
    ])
    .expect("valid");
    let topics = m.vehicle().topics().map(|(_, topic)| topic.to_string());
    assert_eq!(
        topics,
        [
            "garage/car/battery",
            "garage/car/distance",
            "",
            "garage/car/stop"
        ]
    );
    assert_eq!(m.vehicle().range_unit.as_str(), "mi");
    assert!(
        lines.contains(", range in mi, set: soc_topic range_topic charge_limit_topic"),
        "{lines}"
    );
    assert!(lines.contains("Vehicle: ok, 0x80"), "{lines}");
    assert!(!lines.contains("garage"), "{lines}");

    let long = "t".repeat(53);
    for refused in [
        &["--vehicle-soc-topic", "a/#"][..],
        &["--vehicle-soc-topic", &long],
        &["--vehicle-soc-topic", "a/b", "--vehicle-range-topic", "a/b"],
        &["--vehicle-range-unit", "miles"],
    ] {
        let err = provision(refused).expect_err("refused");
        assert!(err.starts_with("vehicle: "), "{err}");
    }
}

/// m2-session-limits 2.4: the `--session-limit-*` flags write a session limit in the user record,
/// which a boot reads back and `inspect` shows.
#[test]
fn session_limit_options_are_read_back() {
    use evse_core::charger::{LimitValue, SessionLimit};
    let out = temp("limit.bin");
    let provision = |extra: &[&str]| {
        let mut args = vec!["provision", "--out", &out, "--size", "0x5000"];
        args.extend_from_slice(&["--installer-max-ma", "32000", "--phases", "1"]);
        args.extend_from_slice(extra);
        run(&args, "")?;
        let image = std::fs::read(&out).unwrap();
        let lines = run(&["inspect", &out], "").unwrap();
        let user = lines.lines().find(|l| l.starts_with("User"));
        Ok::<_, String>((manager(&image), user.map(String::from)))
    };

    let (m, line) = provision(&["--session-limit-wh", "10000"]).expect("valid");
    let limit = SessionLimit {
        value: LimitValue::EnergyWh(10_000),
        from: 0,
        reached: false,
    };
    assert_eq!(m.boot_session_limit(), Some(limit));
    assert_eq!(m.boot_settings().permanent_ma, 32_000);
    assert!(!m.warnings().user_settings_lost);
    assert_eq!(
        line.as_deref(),
        Some("User: ok, 0x80 (22 B), session limit 10000 Wh from 0")
    );

    let reached = [
        "--session-limit-s",
        "7200",
        "--session-limit-from",
        "60",
        "--session-limit-reached",
        "--user-solar",
    ];
    let (m, line) = provision(&reached).expect("valid");
    let limit = SessionLimit {
        value: LimitValue::DurationS(7_200),
        from: 60,
        reached: true,
    };
    assert_eq!(m.boot_session_limit(), Some(limit));
    assert_eq!(
        line.as_deref(),
        Some("User: ok, 0x80 (22 B), mode solar, session limit 7200 s from 60, reached")
    );

    // Of the car, in the entry of the record.
    for (flag, n, from, value, shown) in [
        (
            "--session-limit-soc-pct",
            "80",
            "0",
            LimitValue::SocPct(80),
            "25 B), session limit 80 % from 0",
        ),
        (
            "--session-limit-range-km",
            "312",
            "1",
            LimitValue::RangeKm(312),
            "26 B), session limit 312 km from 1",
        ),
        (
            "--session-limit-range-mi",
            "90",
            "1",
            LimitValue::RangeMi(90),
            "25 B), session limit 90 mi from 1",
        ),
    ] {
        let (m, line) = provision(&[flag, n, "--session-limit-from", from]).expect("valid");
        let limit = SessionLimit {
            value,
            from: from.parse().unwrap(),
            reached: false,
        };
        assert_eq!(m.boot_session_limit(), Some(limit), "{flag}");
        assert_eq!(line, Some(format!("User: ok, 0x80 ({shown}")));
    }

    let (m, line) = provision(&["--user-limit-ma", "16000"]).expect("valid");
    assert_eq!(m.boot_session_limit(), None);
    assert_eq!(line.as_deref(), Some("User: ok, 0x80 (16 B)"));

    for refused in [
        &["--session-limit-s", "299"][..],
        &["--session-limit-wh", "200001"],
        &["--session-limit-s", "300", "--session-limit-wh", "1000"],
        &[
            "--session-limit-soc-pct",
            "80",
            "--session-limit-wh",
            "1000",
        ],
        &["--session-limit-soc-pct", "101"],
        &["--session-limit-range-km", "9"],
        &["--session-limit-from", "1"],
        &["--session-limit-reached"],
    ] {
        assert!(provision(refused).is_err(), "{refused:?}");
    }
}

/// m2-schedule-boost 2.4: the `--schedule-*` flags write a schedule in the user record, which a boot
/// reads back and `inspect` shows.
#[test]
fn schedule_options_are_read_back() {
    use evse_core::charger::Mode;
    use evse_core::schedule::{Change, Schedule, Slot, Slots, Summer, Zone, ZoneName};
    let out = temp("schedule.bin");
    let provision = |extra: &[&str]| {
        let mut args = vec!["provision", "--out", &out, "--size", "0x5000"];
        args.extend_from_slice(&["--installer-max-ma", "32000", "--phases", "1"]);
        args.extend_from_slice(extra);
        run(&args, "")?;
        let image = std::fs::read(&out).unwrap();
        let lines = run(&["inspect", &out], "").unwrap();
        let user = lines.lines().find(|l| l.starts_with("User"));
        Ok::<_, String>((manager(&image), user.map(String::from)))
    };
    const PARIS: &str = "Europe/Paris,60,120,3,5,7,120,10,5,7,180";
    let change = |month, minute| Change {
        month,
        week: 5,
        weekday: 7,
        minute,
    };
    let paris = Zone {
        name: ZoneName::new("Europe/Paris").unwrap(),
        offset_min: 60,
        summer: Some(Summer {
            offset_min: 120,
            start: change(3, 120),
            end: change(10, 180),
        }),
    };
    let slot = |days, start_minute, end_minute| Slot {
        days,
        start_minute,
        end_minute,
    };

    let (m, line) = provision(&[
        "--user-scheduled",
        "--schedule-slot",
        "127,1320,360",
        "--schedule-slot",
        "96,720,840",
        "--schedule-zone",
        PARIS,
        "--schedule-goal-wh",
        "15000",
        "--schedule-sun-outside",
        "--session-limit-wh",
        "10000",
    ])
    .expect("valid");
    let expected = Schedule {
        enabled: true,
        slots: Slots::new(&[slot(127, 1_320, 360), slot(96, 720, 840)]).unwrap(),
        sun_outside: true,
        goal_wh: Some(15_000),
        random_start_min: 0,
        zone: Some(paris),
    };
    assert_eq!(m.schedule(), &expected);
    assert_eq!(m.boot_settings().mode, Mode::Scheduled);
    assert!(m.boot_session_limit().is_some());
    let line = line.expect("a user record");
    assert!(line.starts_with("User: ok, 0x80"), "{line}");
    assert!(
        line.ends_with(
            ", mode scheduled, session limit 10000 Wh from 0, schedule on: slots 127,1320,360 \
             96,720,840, goal 15000 Wh, sun outside, zone Europe/Paris"
        ),
        "{line}"
    );

    // A fixed offset west of UTC, and a schedule that is off.
    let (m, line) =
        provision(&["--schedule-disabled", "--schedule-zone", "UTC-3,-180"]).expect("valid");
    assert_eq!(m.boot_settings().mode, Mode::Normal);
    assert_eq!(m.schedule().zone.map(|z| z.offset_min), Some(-180));
    let line = line.expect("a user record");
    assert!(
        line.ends_with(", schedule off: slots, zone UTC-3"),
        "{line}"
    );

    for refused in [
        &["--user-scheduled"][..],
        &["--user-scheduled", "--schedule-disabled"],
        &["--user-scheduled", "--user-off"],
        &["--schedule-slot", "127,1320,360"],
        &["--schedule-zone", PARIS],
        &["--schedule-slot", "0,1320,360", "--schedule-zone", PARIS],
        &["--schedule-slot", "256,1320,360", "--schedule-zone", PARIS],
        &["--schedule-slot", "127,1320", "--schedule-zone", PARIS],
        &[
            "--schedule-disabled",
            "--schedule-zone",
            "Europe/Paris,60,120",
        ],
        &["--schedule-disabled", "--schedule-goal-wh", "999"],
    ] {
        assert!(provision(refused).is_err(), "{refused:?}");
    }
}

/// m3-settings-by-subject D5, for the L2 images: the chosen pages are in the credentials record,
/// and `inspect` says which.
#[test]
fn open_pages_are_read_back() {
    let out = temp("open-pages.bin");
    let provision = |pages: &[&str], secrets: &str| {
        let base = [
            "provision",
            "--out",
            &out,
            "--size",
            "0x5000",
            "--secrets",
            "-",
        ];
        run(&[&base[..], pages].concat(), secrets)?;
        let image = std::fs::read(&out).expect("written");
        let open = manager(&image)
            .credentials()
            .map(|c| c.open_pages.names().collect::<Vec<_>>().join(","));
        Ok::<_, String>((open.expect("claimed"), run(&["inspect", &out], "")?))
    };
    let pin = "installer_pin=123456\n";
    let every = "schedule,solar,shedding,vehicle,network,mqtt,measurements,energy,firmware";
    for pages in ["solar,firmware", every, ""] {
        let (open, inspected) = provision(&["--open-pages", pages], pin).expect("valid");
        assert_eq!(open, pages);
        assert!(inspected.contains("Credentials: ok, 0x80"), "{inspected}");
        let said = format!(", open pages: {pages}\n");
        assert!(inspected.contains(&said), "{inspected}");
    }
    let (open, inspected) = provision(&[], pin).expect("valid");
    assert_eq!(open, "schedule", "never chosen");
    assert!(!inspected.contains("open pages"), "{inspected}");
    for (pages, secrets) in [("access", pin), ("solar,", pin), ("solar", "")] {
        assert!(
            provision(&["--open-pages", pages], secrets).is_err(),
            "{pages}"
        );
    }
}
