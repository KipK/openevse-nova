//! L1 round trip of task 2.5: what the tool writes, read back through the map and
//! `ConfigManager::load`, exactly as the firmware boot does.
use config::{classify_nvs, ConfigManager, NvsContent, PinStatus, RecordKey, NVS_SECTOR_SIZE};
use evse_core::charger::Mode;
use nova_nvs::{build_image, cli, inspect_image, load_records, Spec, SystemSpec};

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

/// `--phases` (m2-phases-energy-meter D9, task 2.8): a v2 installer record with that phase
/// count; without it a v1 record, single-phase and defaulted, as on a unit from before it.
#[test]
fn phases_option_writes_an_installer_v2_record() {
    for (phases, defaulted, expect) in [(None, true, 1), (Some(1), false, 1), (Some(3), false, 3)] {
        let spec = Spec {
            installer_max_ma: Some(32_000),
            installer_phases: phases,
            ..Spec::default()
        };
        let m = manager(&build_image(&spec, SIZE).unwrap());
        assert_eq!(m.accepted_installer_max_ma(), 32_000, "{phases:?}");
        assert_eq!(m.installer_phases(), expect, "{phases:?}");
        assert_eq!(m.installer_phases_defaulted(), defaulted, "{phases:?}");
        assert_eq!(m.charger_config().installer_phases, expect, "{phases:?}");
    }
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
