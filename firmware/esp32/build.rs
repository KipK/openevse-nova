//! Build script: linker setup (from the esp-generate template), the image-kind guard (design D13)
//! and the version stamps (task 1.5).
//!
//! The guard is default-deny: `NOVA_IMAGE` is set only by `build.sh` (`release`, `test` or `emu`).
//! 1. any `emu-*` feature fails unless `NOVA_IMAGE=emu` (so also `NOVA_IMAGE=test` with `emu-*`);
//! 2. `test-hooks` fails unless `NOVA_IMAGE` is `test` or `emu`, in EVERY profile (a dev build is
//!    flashable too: `cargo run` uses the runner in `.cargo/config.toml`), so `NOVA_IMAGE=release`
//!    with hooks fails as well;
//! 3. the emulator image is the classic ESP32 only; exactly one chip feature is active;
//! 4. a `--cfg feature="..."` in the rustflags would switch a feature on behind Cargo's back,
//!    past every check above: it fails.
//! 5. `fail-boot` (a deliberate panic, `m1-ota` task 3.0) and `NOVA_VERSION_SUFFIX` (a second
//!    version for the OTA probe) need `NOVA_IMAGE=test`: not release, not emu.

use std::process::Command;

/// The UI's compressor and size budget, shared with the host test that gates CI (design D13).
mod ui_pack {
    include!("ui_pack.rs");
}

/// The revision in the version, shared with the host test that gates CI (`m2-online-help` D4).
mod revision {
    include!("revision.rs");
}

/// 2026-01-01T00:00:00Z: a build time below this means "no clock", never a real date.
const BUILD_UNIX_S_FLOOR: u64 = 1_767_225_600;

fn main() {
    linker_be_nice();
    check_xtensa_linker_available();
    // make sure linkall.x is the last linker script (otherwise might cause problems with flip-link)
    println!("cargo:rustc-link-arg=-Tlinkall.x");
    if let Err(message) = check_image_kind() {
        panic!(
            "\n\nimage kind guard: {message}\n\nUse firmware/esp32/build.sh <release|test|emu> <esp32|esp32s3>.\n"
        );
    }
    select_led_driver();
    select_rfid_driver();
    select_button_driver();
    export_version();
    if let Err(message) = generate_assets() {
        panic!("\n\nembedded UI assets: {message}\n");
    }
}

/// Task 5.9 (design D12): gzip every file under `ui/` into `$OUT_DIR` and write the table
/// `src/assets.rs` includes. Deterministic: sorted paths, a gzip header with no mtime or file
/// name, and an ETag that is a hash of the served bytes, so one source tree gives one image.
fn generate_assets() -> Result<(), String> {
    use std::fmt::Write as _;

    let root = std::path::Path::new("ui");
    println!("cargo:rerun-if-changed=ui");
    let mut files = Vec::new();
    ui_pack::collect_files(root, &mut files).map_err(|e| format!("reading ui/: {e}"))?;
    files.sort();
    if !files.contains(&root.join("index.html")) {
        return Err("ui/index.html is missing (the shell the `/` route serves)".into());
    }

    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").map_err(|e| e.to_string())?);
    let mut table = String::from("&[\n");
    let mut sizes = Vec::new();
    for (n, file) in files.iter().enumerate() {
        println!("cargo:rerun-if-changed={}", file.display());
        let raw = std::fs::read(file).map_err(|e| format!("{}: {e}", file.display()))?;
        let gzip = ui_pack::gzip(&raw).map_err(|e| format!("{}: {e}", file.display()))?;
        let rel = file.strip_prefix(root).map_err(|e| e.to_string())?;
        let rel = rel
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join("/");
        sizes.push((rel.clone(), gzip.len()));
        let gz_path = out.join(format!("asset{n}.gz"));
        std::fs::write(&gz_path, &gzip).map_err(|e| e.to_string())?;
        let content_type = content_type_of(&rel)
            .ok_or_else(|| format!("ui/{rel}: no content type known for this extension"))?;
        // FNV-1a 64 of the served bytes: a cache validator, not a security property.
        let hash = gzip.iter().fold(0xcbf2_9ce4_8422_2325_u64, |h, &b| {
            (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
        });
        writeln!(
            table,
            "    api::ui::Asset {{ path: {:?}, content_type: {:?}, gzip: include_bytes!({:?}), etag: \"\\\"{hash:016x}\\\"\" }},",
            format!("/{rel}"),
            content_type,
            gz_path.to_string_lossy(),
        )
        .map_err(|e| e.to_string())?;
    }
    table.push_str("]\n");
    // The budget (design D13): the build fails above it, and says how far and where.
    let total = ui_pack::check_budget(&sizes)?;
    println!(
        "cargo:warning=embedded UI: {total} B gzipped in {} files (budget {} B)",
        sizes.len(),
        ui_pack::UI_BUDGET_BYTES
    );
    std::fs::write(out.join("ui_assets.rs"), table).map_err(|e| e.to_string())
}

fn content_type_of(path: &str) -> Option<&'static str> {
    let ext = path.rsplit_once('.')?.1;
    Some(match ext {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" | "webmanifest" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "ico" => "image/x-icon",
        "txt" => "text/plain; charset=utf-8",
        "woff2" => "font/woff2",
        _ => return None,
    })
}

/// `cfg(led_driver)`: the image owns GPIO17 and the RMT for the status LEDs (`m4-status-led` D8),
/// which only the hardware release image does. Every `esp32s3` and `emu` image has RAPI on GPIO17
/// (`src/board.rs`), and a test image never drives the LEDs.
fn select_led_driver() {
    println!("cargo:rustc-check-cfg=cfg(led_driver)");
    if feature("esp32") && !feature("test-hooks") && !feature("emu-console-uart0") {
        println!("cargo:rustc-cfg=led_driver");
    }
}

/// `cfg(rfid_driver)`: the image owns I2C0, GPIO21 and GPIO22 for the badge reader (`m4-rfid` D7):
/// every classic ESP32 image for hardware, the bench test image included. The other images have no
/// GPIO22 (`esp32s3`) or only run in the emulator, and their test builds a simulated reader.
fn select_rfid_driver() {
    println!("cargo:rustc-check-cfg=cfg(rfid_driver)");
    if feature("esp32") && !feature("emu-console-uart0") {
        println!("cargo:rustc-cfg=rfid_driver");
    }
}

/// `cfg(button_driver)`: the image reads the board's button on GPIO0 (`m4-physical-recovery` D1),
/// by the rule of [`select_rfid_driver`]. The other test images take a simulated level.
fn select_button_driver() {
    println!("cargo:rustc-check-cfg=cfg(button_driver)");
    if feature("esp32") && !feature("emu-console-uart0") {
        println!("cargo:rustc-cfg=button_driver");
    }
}

fn feature(name: &str) -> bool {
    std::env::var_os(format!(
        "CARGO_FEATURE_{}",
        name.to_ascii_uppercase().replace('-', "_")
    ))
    .is_some()
}

/// Pure decision, so the rules read in one place: `Err` carries the reason.
fn image_kind_verdict(
    image: Option<&str>,
    test_hooks: bool,
    emu_features: &[&str],
    chips: &[&str],
    rustflags: &str,
    fail_boot: bool,
    version_suffix: Option<&str>,
) -> Result<(), String> {
    if rustflags.contains(r#"feature=""#) {
        return Err(format!(
            "a `feature=\"...\"` cfg in the rustflags ({rustflags:?}) bypasses the feature checks"
        ));
    }
    match image {
        None | Some("release" | "test" | "emu") => {}
        Some(other) => return Err(format!("NOVA_IMAGE={other:?} is not release, test or emu")),
    }
    if chips.len() != 1 {
        return Err(format!(
            "exactly one of the features esp32 / esp32s3 must be active, got {chips:?} \
             (use --no-default-features for esp32s3)"
        ));
    }
    if !emu_features.is_empty() {
        if image != Some("emu") {
            return Err(format!(
                "emulator-only features {emu_features:?} need NOVA_IMAGE=emu (image kind {image:?}); \
                 a test image is flashed on bench hardware and must never carry them"
            ));
        }
        if chips != ["esp32"] {
            return Err("the emulator image is the classic ESP32 only".into());
        }
    }
    if fail_boot && image != Some("test") {
        return Err(format!(
            "fail-boot (a deliberate panic) needs NOVA_IMAGE=test (got {image:?})"
        ));
    }
    if version_suffix.is_some() && image != Some("test") {
        return Err(format!(
            "NOVA_VERSION_SUFFIX needs NOVA_IMAGE=test (got {image:?})"
        ));
    }
    if test_hooks && !matches!(image, Some("test" | "emu")) {
        return Err(format!(
            "test-hooks need NOVA_IMAGE=test or emu in every profile (got {image:?})"
        ));
    }
    Ok(())
}

fn check_image_kind() -> Result<(), String> {
    println!("cargo:rerun-if-env-changed=NOVA_IMAGE");
    let image = std::env::var("NOVA_IMAGE").ok();
    let emu: Vec<&str> = ["emu-poll-rx", "emu-console-uart0"]
        .into_iter()
        .filter(|f| feature(f))
        .collect();
    let chips: Vec<&str> = ["esp32", "esp32s3"]
        .into_iter()
        .filter(|f| feature(f))
        .collect();
    // Cargo passes the effective rustflags (RUSTFLAGS and config files) to build scripts.
    println!("cargo:rerun-if-env-changed=CARGO_ENCODED_RUSTFLAGS");
    let rustflags = std::env::var("CARGO_ENCODED_RUSTFLAGS").unwrap_or_default();
    println!("cargo:rerun-if-env-changed=NOVA_VERSION_SUFFIX");
    let suffix = std::env::var("NOVA_VERSION_SUFFIX")
        .ok()
        .filter(|s| !s.is_empty());
    image_kind_verdict(
        image.as_deref(),
        feature("test-hooks"),
        &emu,
        &chips,
        &rustflags,
        feature("fail-boot"),
        suffix.as_deref(),
    )?;
    if let Some(suffix) = &suffix {
        // The app descriptor's version field is 32 bytes and `/api/v1/info` splits on '+'.
        let ok = suffix.len() <= 8
            && suffix
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-');
        if !ok {
            return Err(format!(
                "NOVA_VERSION_SUFFIX {suffix:?}: at most 8 characters of [A-Za-z0-9.-]"
            ));
        }
    }
    println!("cargo:rerun-if-env-changed=NOVA_FAIL_BOOT_S");
    println!("cargo:rerun-if-env-changed=NOVA_FAIL_BOOT_EARLY");
    if feature("fail-boot") {
        let seconds = std::env::var("NOVA_FAIL_BOOT_S").unwrap_or_else(|_| "10".to_owned());
        match fail_boot_ms(&seconds) {
            Some(ms) => println!("cargo:rustc-env=NOVA_FAIL_BOOT_MS={ms}"),
            None => {
                return Err(format!(
                    "NOVA_FAIL_BOOT_S={seconds:?} is not 0.001..=3600 seconds (at most 3 decimals)"
                ));
            }
        }
        let early = std::env::var("NOVA_FAIL_BOOT_EARLY").is_ok_and(|v| v == "1");
        println!("cargo:rustc-env=NOVA_FAIL_BOOT_EARLY={}", u8::from(early));
    }
    Ok(())
}

/// `NOVA_FAIL_BOOT_S` as milliseconds: whole seconds or a decimal with at most 3 digits, 1 ms to 3600 s.
fn fail_boot_ms(seconds: &str) -> Option<u32> {
    let (whole, frac) = seconds.split_once('.').unwrap_or((seconds, ""));
    let digits = |t: &str| t.bytes().all(|b| b.is_ascii_digit());
    if whole.is_empty() || !digits(whole) || !digits(frac) || frac.len() > 3 {
        return None;
    }
    let ms = whole
        .parse::<u32>()
        .ok()?
        .checked_mul(1000)?
        .checked_add(format!("{frac:0<3}").parse::<u32>().ok()?)?;
    (1..=3_600_000).contains(&ms).then_some(ms)
}

/// `NOVA_VERSION=<crate version>+<revision>` and `BUILD_UNIX_S`. Both are a function of the
/// commit (and, for the version, of its version tag and of whether the tree is dirty), never of the
/// wall clock: two builds of one clean commit with the same tags embed identical values.
fn export_version() {
    let git = |args: &[&str]| -> Option<String> {
        let out = Command::new("git").args(args).output().ok()?;
        out.status
            .success()
            .then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
            .filter(|s| !s.is_empty())
    };
    let describe = revision::revision(git).unwrap_or_else(|| "nogit".to_owned());
    // Test images only (check_image_kind): a build-time suffix, so two test images of one commit
    // differ in their app descriptor version (the OTA probe, `m1-ota` task 3.0).
    let suffix = match std::env::var("NOVA_VERSION_SUFFIX") {
        Ok(s) if !s.is_empty() => format!(".{s}"),
        _ => String::new(),
    };
    println!(
        "cargo:rustc-env=NOVA_VERSION={}+{}{}",
        std::env::var("CARGO_PKG_VERSION").unwrap_or_default(),
        describe,
        suffix
    );

    println!("cargo:rerun-if-env-changed=SOURCE_DATE_EPOCH");
    let wanted =
        match std::env::var("SOURCE_DATE_EPOCH") {
            Ok(v) => Some(v.trim().parse::<u64>().unwrap_or_else(|_| {
                panic!("SOURCE_DATE_EPOCH={v:?} is not a unix time in seconds")
            })),
            Err(_) => git(&["log", "-1", "--format=%ct"]).and_then(|s| s.parse().ok()),
        };
    let build_unix_s = wanted.unwrap_or(0).max(BUILD_UNIX_S_FLOOR);
    println!("cargo:rustc-env=BUILD_UNIX_S={build_unix_s}");

    println!("cargo:rerun-if-changed=src");
    // Set by `build.sh`: the tree can turn dirty outside `src`, which would leave a stale clean version.
    println!("cargo:rerun-if-env-changed=NOVA_TREE_STATE");
    // New commits move `logs/HEAD`; a tag moves neither it nor `HEAD`, only `refs/tags` (or
    // `packed-refs`). All are asked to git: in a worktree `.git` is a file.
    for name in ["HEAD", "logs/HEAD", "refs/tags", "packed-refs"] {
        if let Some(path) = git(&["rev-parse", "--git-path", name])
            && std::path::Path::new(&path).exists()
        {
            println!("cargo:rerun-if-changed={path}");
        }
    }
}

#[cfg(unix)]
fn check_xtensa_linker_available() {
    println!("cargo:rerun-if-env-changed=PATH");

    let target = std::env::var("TARGET").unwrap_or_default();
    println!(
        "cargo:rerun-if-env-changed={}",
        cargo_linker_env_var(&target)
    );

    let linker = xtensa_linker(&target);

    let error = match std::process::Command::new(&linker)
        .arg("--version")
        .output()
    {
        Ok(_) => return,
        Err(error) => error,
    };

    let export_file = std::env::var("HOME")
        .map(|home| format!("{home}/export-esp.sh"))
        .unwrap_or_else(|_| "$HOME/export-esp.sh".to_string());

    panic!(
        "Xtensa linker `{linker}` was not found in PATH or could not be executed: {error}.\n\n\
         Xtensa targets on Unix require espup's environment export file to be sourced before building.\n\
         Try: `source {export_file}`\n\n\
         If the export file does not exist, run `espup install` first.\n\
         For more details, see:\n\
         https://github.com/esp-rs/espup?tab=readme-ov-file#environment-variables-setup"
    );
}

#[cfg(not(unix))]
fn check_xtensa_linker_available() {}

#[cfg(unix)]
fn xtensa_linker(target: &str) -> String {
    if let Some(linker) = cargo_configured_linker(target) {
        return linker;
    }

    target
        .strip_prefix("xtensa-")
        .and_then(|target| target.strip_suffix("-none-elf"))
        .map(|chip| format!("xtensa-{chip}-elf-gcc"))
        .unwrap_or_else(|| "xtensa-esp32-elf-gcc".to_string())
}

#[cfg(unix)]
fn cargo_configured_linker(target: &str) -> Option<String> {
    std::env::var(cargo_linker_env_var(target)).ok()
}

#[cfg(unix)]
fn cargo_linker_env_var(target: &str) -> String {
    let target = target.replace('-', "_").to_ascii_uppercase();
    format!("CARGO_TARGET_{target}_LINKER")
}

fn linker_be_nice() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() > 1 {
        let kind = &args[1];
        let what = &args[2];

        match kind.as_str() {
            "undefined-symbol" => match what.as_str() {
                what if what.starts_with("_defmt_") => {
                    eprintln!();
                    eprintln!(
                        "💡 `defmt` not found - make sure `defmt.x` is added as a linker script and you have included `use defmt_rtt as _;`"
                    );
                    eprintln!();
                }
                "_stack_start" => {
                    eprintln!();
                    eprintln!("💡 Is the linker script `linkall.x` missing?");
                    eprintln!();
                }
                what if what.starts_with("esp_rtos_") => {
                    eprintln!();
                    eprintln!(
                        "💡 `esp-radio` has no scheduler enabled. Make sure you have initialized `esp-rtos` or provided an external scheduler."
                    );
                    eprintln!();
                }
                "embedded_test_linker_file_not_added_to_rustflags" => {
                    eprintln!();
                    eprintln!(
                        "💡 `embedded-test` not found - make sure `embedded-test.x` is added as a linker script for tests"
                    );
                    eprintln!();
                }
                "free"
                | "malloc"
                | "calloc"
                | "get_free_internal_heap_size"
                | "malloc_internal"
                | "realloc_internal"
                | "calloc_internal"
                | "free_internal" => {
                    eprintln!();
                    eprintln!(
                        "💡 Did you forget the `esp-alloc` dependency or didn't enable the `compat` feature on it?"
                    );
                    eprintln!();
                }
                _ => (),
            },
            // we don't have anything helpful for "missing-lib" yet
            _ => {
                std::process::exit(1);
            }
        }

        std::process::exit(0);
    }

    println!(
        "cargo:rustc-link-arg=-Wl,--error-handling-script={}",
        std::env::current_exe().unwrap().display()
    );
}
