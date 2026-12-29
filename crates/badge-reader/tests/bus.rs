//! Spec `rfid-access`, "A transfer cut by a reset is ended first": the bus against a reader modelled
//! bit by bit, whose interface holds SCL low for ever after a START or a STOP in the middle of a byte
//! (PN532/C1 data sheet §8.3.2).

use badge_reader::{end_transfer, BusLines, ClockHeld, ADDRESS};

const READ: u8 = ADDRESS << 1 | 1;
const WRITE: u8 = ADDRESS << 1;

/// What the reader is doing, with the bits of the byte already clocked (8: the acknowledge is next).
#[derive(Clone, Copy, Debug, PartialEq)]
enum Phase {
    Idle,
    Address(u8, u32),
    Sends(u8, u32),
    Receives(u32),
    Blocked,
}

struct Bus {
    phase: Phase,
    /// The lines as the host sets them (`true`: released), and SDA as the reader does.
    host_scl: bool,
    host_sda: bool,
    reader_sda: bool,
    /// Half periods for which the reader still stretches the clock.
    stretch: u32,
}

impl Bus {
    /// The host has just released both lines.
    fn cut(phase: Phase) -> Self {
        let mut bus = Bus {
            phase,
            host_scl: true,
            host_sda: true,
            reader_sda: true,
            stretch: 0,
        };
        bus.reader_sda = bus.output();
        bus
    }

    fn output(&self) -> bool {
        match self.phase {
            Phase::Address(byte, 8) => byte != READ && byte != WRITE,
            Phase::Sends(byte, bits @ 0..=7) => byte >> (7 - bits) & 1 == 1,
            Phase::Receives(8) => false,
            _ => true,
        }
    }

    fn sda(&self) -> bool {
        self.host_sda && self.reader_sda
    }

    fn clock_rises(&mut self) {
        let sda = self.sda();
        self.phase = match self.phase {
            Phase::Address(byte, 8) => match byte {
                READ => Phase::Sends(0, 0),
                WRITE => Phase::Receives(0),
                _ => Phase::Idle,
            },
            Phase::Address(byte, bits) => Phase::Address(byte << 1 | u8::from(sda), bits + 1),
            Phase::Sends(_, 8) if sda => Phase::Idle,
            Phase::Sends(byte, 8) => Phase::Sends(byte, 0),
            Phase::Sends(byte, bits) => Phase::Sends(byte, bits + 1),
            Phase::Receives(8) => Phase::Receives(0),
            Phase::Receives(bits) => Phase::Receives(bits + 1),
            other => other,
        };
    }

    /// SDA moved while SCL is high: a START or a STOP, allowed only as the first bit of a byte.
    fn condition(&mut self, start: bool) {
        self.phase = match self.phase {
            Phase::Idle | Phase::Receives(1) if start => Phase::Address(0, 0),
            Phase::Idle | Phase::Receives(1) => Phase::Idle,
            _ => Phase::Blocked,
        };
    }

    /// A START and the address of a write; whether the reader acknowledged it.
    fn start_write(&mut self) -> bool {
        self.set_sda(false);
        for bit in (0..8).rev() {
            self.set_scl(false);
            self.set_sda(WRITE >> bit & 1 == 1);
            self.set_scl(true);
        }
        self.set_scl(false);
        self.set_sda(true);
        self.set_scl(true);
        self.phase == Phase::Receives(0)
    }
}

impl BusLines for Bus {
    fn set_scl(&mut self, released: bool) {
        let rises = released && !self.host_scl;
        let falls = !released && self.host_scl;
        self.host_scl = released;
        if rises {
            self.clock_rises();
        }
        if falls {
            self.reader_sda = self.output();
        }
    }

    fn set_sda(&mut self, released: bool) {
        let before = self.sda();
        self.host_sda = released;
        if self.host_scl && self.sda() != before {
            self.condition(before);
        }
    }

    fn scl_is_high(&mut self) -> bool {
        self.host_scl && self.phase != Phase::Blocked && self.stretch == 0
    }

    fn sda_is_high(&mut self) -> bool {
        self.sda()
    }

    fn half_period(&mut self) {
        self.stretch = self.stretch.saturating_sub(1);
    }
}

/// Every place a reset can cut a transfer at.
fn cuts() -> impl Iterator<Item = Phase> {
    let bytes = || 0..=u8::MAX;
    let sends = bytes().flat_map(|byte| (0..=8).map(move |bits| Phase::Sends(byte, bits)));
    let address = bytes()
        .flat_map(|byte| (0..=8).map(move |bits| (byte, bits)))
        .filter(|(byte, bits)| u32::from(*byte) < 1 << bits)
        .map(|(byte, bits)| Phase::Address(byte, bits));
    (0..=8)
        .map(Phase::Receives)
        .chain(sends)
        .chain(address)
        .chain([Phase::Idle])
}

#[test]
fn a_cut_transfer_ends_and_the_next_one_is_acknowledged() {
    for cut in cuts() {
        let mut bus = Bus::cut(cut);
        assert_eq!(end_transfer(&mut bus), Ok(()), "{cut:?}");
        assert_eq!(bus.phase, Phase::Idle, "{cut:?}");
        assert!(bus.start_write(), "{cut:?}");
    }
}

/// Why `end_transfer` exists: without it the START of the new run blocks the reader.
#[test]
fn a_start_in_the_middle_of_a_byte_blocks_the_reader() {
    let mut bus = Bus::cut(Phase::Sends(0xFF, 3));
    assert!(!bus.start_write());
    assert_eq!(bus.phase, Phase::Blocked);
}

#[test]
fn a_reader_that_stretches_the_clock_is_waited_for() {
    let mut bus = Bus::cut(Phase::Sends(0x5A, 4));
    bus.stretch = 500;
    assert_eq!(end_transfer(&mut bus), Ok(()));
    assert_eq!(bus.phase, Phase::Idle);
}

#[test]
fn a_clock_held_low_is_reported() {
    let mut bus = Bus::cut(Phase::Blocked);
    assert_eq!(end_transfer(&mut bus), Err(ClockHeld));
}
