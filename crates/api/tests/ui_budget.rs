//! The embedded UI's size gate on the host (`m1-web-ui` design D13, task 3.4): all of
//! `firmware/esp32/ui/*` together, gzipped by the firmware build's own compressor, fits in
//! 110,592 B. The compressor, its options and the sum are `firmware/esp32/ui_pack.rs`, the one
//! source file that `build.rs` includes too, so this gate and the firmware build cannot disagree.

include!("../../../firmware/esp32/ui_pack.rs");

fn ui_sizes(root: &std::path::Path) -> Vec<(String, usize)> {
    let mut files = Vec::new();
    collect_files(root, &mut files).expect("read the UI directory");
    files.sort();
    files
        .iter()
        .map(|file| {
            let raw = std::fs::read(file).expect("read a UI file");
            let name = file
                .strip_prefix(root)
                .expect("under the root")
                .to_string_lossy()
                .into_owned();
            (name, gzip(&raw).expect("gzip").len())
        })
        .collect()
}

fn report(base: Option<usize>, current: usize) -> String {
    let comparison = match base {
        Some(bytes) => format!(
            "Base {bytes} B · Change {:+} B",
            current as i64 - bytes as i64
        ),
        None => "Base unavailable · No comparison".to_owned(),
    };
    let remaining = UI_BUDGET_BYTES as i64 - current as i64;
    format!(
        "### Embedded UI (gzip)\n\n{comparison} · Current {current} B · Remaining {remaining} B\n"
    )
}

#[test]
fn scenario_pr_with_a_baseline() {
    assert!(report(Some(90), 100).contains("Change +10 B"));
    assert!(report(Some(100), 90).contains("Change -10 B"));
    assert!(report(Some(100), UI_BUDGET_BYTES + 1).contains("Remaining -1 B"));
}

#[test]
fn scenario_no_baseline() {
    assert!(report(None, 100).contains("Base unavailable"));
}

#[test]
fn scenario_ui_over_the_size_budget() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../firmware/esp32/ui");
    let sizes = ui_sizes(&root);
    assert!(
        sizes.iter().any(|(name, _)| name == "index.html"),
        "the shell is part of the UI"
    );
    // Emit the measurement before enforcing the ceiling so even a failed PR has a delta.
    if let Some(output) = std::env::var_os("NOVA_UI_REPORT") {
        let base = std::env::var_os("NOVA_UI_BASE_DIR")
            .map(std::path::PathBuf::from)
            .filter(|root| root.is_dir())
            .map(|root| ui_sizes(&root).iter().map(|(_, size)| size).sum());
        let current = sizes.iter().map(|(_, size)| size).sum();
        std::fs::write(output, report(base, current)).expect("write UI size report");
    }
    match check_budget(&sizes) {
        Ok(total) => println!("embedded UI: {total} B of {UI_BUDGET_BYTES} B"),
        Err(refusal) => panic!("{refusal}"),
    }
}

/// A deterministic stream that does not compress (xorshift64*), `n` bytes.
fn incompressible(n: usize, seed: u64) -> Vec<u8> {
    let mut x = seed;
    (0..n)
        .map(|_| {
            x ^= x >> 12;
            x ^= x << 25;
            x ^= x >> 27;
            (x.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 56) as u8
        })
        .collect()
}

#[test]
fn scenario_oversized_ui() {
    // 120 KB that does not compress: past the budget by about 12 KB, refused with the numbers.
    let dummy = gzip(&incompressible(120 * 1024, 0x9E37_79B9_7F4A_7C15)).expect("gzip");
    assert!(dummy.len() > UI_BUDGET_BYTES);
    let sizes = vec![
        ("index.html".to_string(), 365),
        ("dummy.bin".to_string(), dummy.len()),
    ];
    let refusal = check_budget(&sizes).expect_err("over the budget");
    assert!(refusal.contains("over the budget of 110592 B"), "{refusal}");
    assert!(
        refusal.contains("dummy.bin"),
        "the refusal names the file: {refusal}"
    );
}

#[test]
fn the_budget_is_inclusive_and_sums_every_asset() {
    let at = vec![
        ("a".to_string(), UI_BUDGET_BYTES - 10),
        ("b".to_string(), 10),
    ];
    assert_eq!(check_budget(&at), Ok(UI_BUDGET_BYTES));
    let over = vec![
        ("a".to_string(), UI_BUDGET_BYTES - 10),
        ("b".to_string(), 11),
    ];
    assert!(check_budget(&over).is_err());
}

#[test]
fn the_gzip_is_deterministic_and_round_trips() {
    let raw = incompressible(4096, 7);
    assert_eq!(gzip(&raw).unwrap(), gzip(&raw).unwrap());
    // A gzip member: the magic, deflate, no flags, a zero mtime.
    let packed = gzip(&raw).unwrap();
    assert_eq!(&packed[..4], &[0x1f, 0x8b, 8, 0]);
    assert_eq!(&packed[4..8], &[0, 0, 0, 0]);
}
