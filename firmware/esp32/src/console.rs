//! Emulator console (`emu-console-uart0`, esp-emu only, never flashed on hardware; design D13).
//!
//! esp-emu 1.5.0 never completes the async UART0 TX of the classic ESP32, so the `emu` image writes
//! its log through the ROM's blocking `uart_tx_one_char` (the same function esp-println uses).
//! Every `$` becomes `~` on the way out: the firmware logs raw RAPI frames, and a line starting with
//! `$` must never parse as a RAPI command if the console ever reaches a controller line.
//! esp-println is `no-op` on esp32 (see `Cargo.toml`), so this writer is the only console output
//! of an emu image, panic text included (there is none).

/// ROM `uart_tx_one_char` of the classic ESP32 (esp-println `src/lib.rs`, `UART_TX_ONE_CHAR`).
const ROM_UART_TX_ONE_CHAR: usize = 0x4000_9200;

/// The byte that reaches the wire: `$` is replaced, everything else passes.
pub const fn sanitize(byte: u8) -> u8 {
    if byte == b'$' { b'~' } else { byte }
}

/// Write `bytes` to UART0 through the ROM, blocking, with `$` replaced.
pub fn write_emu(bytes: &[u8]) {
    // SAFETY: the address is the documented ROM entry of the classic ESP32, a C function taking
    // one byte; this code is built only for the esp32 chip (`emu-console-uart0` is esp32 only).
    let tx: unsafe extern "C" fn(u8) -> i32 = unsafe { core::mem::transmute(ROM_UART_TX_ONE_CHAR) };
    // One lock per record: both cores log, and without it their bytes would interleave on the wire.
    // Emulator image only, so holding interrupts off for a record is harmless here.
    critical_section::with(|_| {
        for &byte in bytes {
            unsafe { tx(sanitize(byte)) };
        }
    });
}
