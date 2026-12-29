//! Ends a transfer that a reset of the host cut (change `m4-reader-bus-guard`), before the first
//! START of the new run.
//!
//! The I2C interface of the PN532 takes a START or a STOP in the middle of a byte for a bus error
//! and holds SCL low until its own firmware clears it (PN532/C1 data sheet §8.3.2: status 00h, bit
//! SI). Seen on a test charger: SCL low until the power was cut. So the byte under way is clocked to
//! its end first, with SDA released:
//! - a reader that sends finds no acknowledge after it, and stops sending;
//! - a reader that receives acknowledges it, and a STOP is allowed right after that bit.

/// The two lines, open drain, both released at first.
pub trait BusLines {
    /// `false` pulls the line low, `true` releases it.
    fn set_scl(&mut self, released: bool);
    fn set_sda(&mut self, released: bool);
    fn scl_is_high(&mut self) -> bool;
    fn sda_is_high(&mut self) -> bool;
    /// Half a period of the clock.
    fn half_period(&mut self);
}

/// Something holds SCL low: no transfer is possible.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClockHeld;

/// Longest wait for SCL to rise, in half periods: the reader may stretch the clock between bytes.
const STRETCH: u32 = 1000;
/// Bits of a byte.
const BYTE: u32 = 8;
/// The longest case: the rest of an address, a byte of the reply, then nine released bits.
const MAX_CLOCKS: u32 = 4 * (BYTE + 1);

/// Clocks the byte under way to its end, then sends a STOP. Harmless on an idle bus.
pub fn end_transfer(lines: &mut impl BusLines) -> Result<(), ClockHeld> {
    release_clock(lines)?;
    // Bits in a row where nothing pulled SDA low.
    let mut released = 0;
    for _ in 0..MAX_CLOCKS {
        lines.set_scl(false);
        lines.half_period();
        release_clock(lines)?;
        lines.half_period();
        if lines.sda_is_high() {
            released += 1;
            // A whole byte and its acknowledge bit: no one sends nor acknowledges.
            if released > BYTE {
                break;
            }
        } else if released == BYTE {
            // Low after a whole byte of ones: the acknowledge of a reader that receives. One that
            // sends would have found no acknowledge within these bits, and stopped.
            break;
        } else {
            released = 0;
        }
    }
    lines.set_scl(false);
    lines.half_period();
    lines.set_sda(false);
    lines.half_period();
    release_clock(lines)?;
    lines.half_period();
    lines.set_sda(true);
    lines.half_period();
    Ok(())
}

fn release_clock(lines: &mut impl BusLines) -> Result<(), ClockHeld> {
    lines.set_scl(true);
    for _ in 0..STRETCH {
        if lines.scl_is_high() {
            return Ok(());
        }
        lines.half_period();
    }
    Err(ClockHeld)
}
