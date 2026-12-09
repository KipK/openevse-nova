//! Build script: linker setup (from the esp-generate template), the image-kind guard (design D13)
//! and the version stamps (task 1.5).
//!
//! The guard is default-deny: `NOVA_IMAGE` is set only by `build.sh` (`release`, `test` or `emu`).
//! 1. any `emu-*` feature fails unless `NOVA_IMAGE=emu` (so also `NOVA_IMAGE=test` with `emu-*`);
//! 2. a release-profile build with `test-hooks` fails unless `NOVA_IMAGE` is `test` or `emu`;
//! 3. `NOVA_IMAGE=release` fails with any hook or emulator feature, in any profile;
//! 4. the emulator image is the classic ESP32 only; exactly one chip feature is active.

use std::process::Command;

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
    export_version();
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
    release_profile: bool,
    test_hooks: bool,
    emu_features: &[&str],
    chips: &[&str],
) -> Result<(), String> {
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
    if test_hooks && image == Some("release") {
        return Err("test-hooks in a NOVA_IMAGE=release build".into());
    }
    if test_hooks && release_profile && !matches!(image, Some("test" | "emu")) {
        return Err(format!(
            "test-hooks in a release-profile build needs NOVA_IMAGE=test or emu (got {image:?})"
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
    image_kind_verdict(
        image.as_deref(),
        std::env::var("PROFILE").is_ok_and(|p| p == "release"),
        feature("test-hooks"),
        &emu,
        &chips,
    )
}

/// `NOVA_VERSION=<crate version>+<git describe>` and `BUILD_UNIX_S`. Both are a function of the
/// commit (and, for the version, of whether the tree is dirty), never of the wall clock: two
/// builds of one clean commit embed identical values.
fn export_version() {
    let git = |args: &[&str]| -> Option<String> {
        let out = Command::new("git").args(args).output().ok()?;
        out.status
            .success()
            .then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
            .filter(|s| !s.is_empty())
    };
    let describe = git(&["describe", "--always", "--dirty", "--abbrev=7"])
        .unwrap_or_else(|| "nogit".to_owned());
    println!(
        "cargo:rustc-env=NOVA_VERSION={}+{}",
        std::env::var("CARGO_PKG_VERSION").unwrap_or_default(),
        describe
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
    // New commits move `logs/HEAD` (also in a worktree, where `.git` is a file).
    for name in ["HEAD", "logs/HEAD"] {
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
