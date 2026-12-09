//! Installer PIN verifier timing (m1-api-v1 task 4.2, design D11). Feature `pin-bench` only;
//! off by default, so the normal image is unchanged.
//!
//! Runs `api::pin::PinVerifier` (PBKDF2-HMAC-SHA256) before Wi-Fi and the services start, so
//! nothing else competes for the core. The clock is the esp-hal system timer (`Instant`); the
//! CPU cycle counter is not used because inline asm is unstable on Xtensa in the pinned
//! toolchain. Under esp-emu the timer is not guaranteed to track real hardware time (the
//! emulator is not cycle-accurate). One line per measurement, prefixed `PINBENCH`.
//!
//! Method: for each run, build a verifier for a stored record of `iterations` iterations, then
//! call `step(n)` once and time only that call. Each case runs `REPEATS` times after one warm-up.

use api::pin::{PIN_ALG_PBKDF2_SHA256, PinVerifier};
use config::PinRecord;
use esp_hal::time::Instant;
use log::info;

const PIN: &[u8] = b"482916";
const REPEATS: u32 = 3;

fn record(iterations: u32) -> PinRecord {
    // The hash is a dummy: the verdict is irrelevant, only the work done is measured.
    PinRecord {
        alg: PIN_ALG_PBKDF2_SHA256,
        iterations,
        salt: [0x5a; 16],
        hash: [0; 32],
    }
}

/// Times one `step(chunk)` on a fresh verifier of `iterations` iterations; returns
/// (microseconds on the system timer, finished).
fn run(iterations: u32, chunk: u32) -> (u64, bool) {
    let rec = record(iterations);
    let mut v = PinVerifier::new(&rec, PIN);
    let t0 = Instant::now();
    // black_box keeps the verdict (which depends on the derived hash) alive, so the compiler
    // cannot drop the work.
    let verdict = core::hint::black_box(v.step(chunk));
    let t1 = Instant::now();
    let done = verdict.is_some();
    ((t1 - t0).as_micros(), done)
}

fn report(label: &str, iterations: u32, chunk: u32) {
    for rep in 0..=REPEATS {
        let (us, done) = run(iterations, chunk);
        // Rep 0 warms the caches (flash-mapped code on first touch): logged, but tagged.
        let tag = if rep == 0 { "warmup" } else { "run" };
        info!(
            "PINBENCH {label} {tag} iterations={iterations} step={chunk} done={done} \
             timer_us={us}"
        );
    }
}

/// Runs the whole bench and logs the results. Blocking by design: it is a measurement.
pub fn run_all() {
    info!(
        "PINBENCH start chip={} step_iterations={}",
        if cfg!(feature = "esp32s3") {
            "esp32s3"
        } else {
            "esp32"
        },
        api::pin::STEP_ITERATIONS,
    );
    report("full10000", 10_000, 10_000);
    report("step1000", 10_000, api::pin::STEP_ITERATIONS);
    report("full1000", 1_000, 1_000);
    info!("PINBENCH done");
}
