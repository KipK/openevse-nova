//! The driver against a fake PN532 behind a fake I2C bus (spec `rfid-access`, "Reader failure
//! prevents new starts only" and "A held badge counts once").

use std::cell::RefCell;
use std::future::Future;
use std::pin::pin;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

use badge_reader::{
    BadgeNumber, BadgeReader, FrameError, Pn532, Pn532Error, PresentationFilter, ADDRESS,
    READY_CHECKS, READY_INTERVAL_MS, WRITE_TRIES,
};
use embedded_hal_async::delay::DelayNs;
use embedded_hal_async::i2c::{Error, ErrorKind, ErrorType, I2c, NoAcknowledgeSource, Operation};
use proptest::prelude::*;

const UID4: [u8; 4] = [0x11, 0x22, 0x33, 0x44];
const UID7: [u8; 7] = [0x04, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77];
const UID10: [u8; 10] = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10];
const ACK: [u8; 6] = [0, 0, 0xFF, 0, 0xFF, 0];

fn frame(body: &[u8]) -> Vec<u8> {
    let len = body.len() as u8;
    let dcs = body.iter().fold(0u8, |s, b| s.wrapping_add(*b));
    let mut out = vec![0, 0, 0xFF, len, len.wrapping_neg()];
    out.extend(body);
    out.extend([dcs.wrapping_neg(), 0]);
    out
}

fn reply(code: u8, data: &[u8]) -> Vec<u8> {
    let mut body = vec![0xD5, code + 1];
    body.extend(data);
    frame(&body)
}

/// Data of an InListPassiveTarget reply with one card.
fn card(uid: &[u8], ats: &[u8]) -> Vec<u8> {
    let mut data = vec![1, 1, 0x00, 0x04, 0x08, uid.len() as u8];
    data.extend(uid);
    data.extend(ats);
    data
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum BusError {
    Nack,
    Timeout,
}

impl Error for BusError {
    fn kind(&self) -> ErrorKind {
        match self {
            BusError::Nack => ErrorKind::NoAcknowledge(NoAcknowledgeSource::Address),
            BusError::Timeout => ErrorKind::Other,
        }
    }
}

#[derive(Default)]
struct Chip {
    powered_off: bool,
    /// Bounded search, as configured by the host. The default of the chip is endless.
    bounded: bool,
    /// Data of the search reply.
    target: Vec<u8>,
    ic: u8,
    /// Replaces the frame of the reply to this command code.
    raw_reply: Option<(u8, Vec<u8>)>,
    raw_ack: Option<Vec<u8>>,
    /// Looks at the status byte that find the reader busy, per frame.
    busy: u32,
    refuses_while_busy: bool,
    /// Transfer number, counted from 0, that fails with a timeout.
    fail_at: Option<usize>,
    /// Writes of each command that are refused before one is taken, and those refused so far.
    refused_writes: u32,
    refused: u32,
    pending: Vec<Vec<u8>>,
    busy_left: u32,
    commands: Vec<u8>,
    transfers: usize,
    bytes: usize,
    waited_ms: u64,
}

impl Chip {
    fn command(&mut self, bytes: &[u8]) {
        let len = usize::from(bytes[3]);
        assert_eq!(bytes[..3], [0, 0, 0xFF]);
        assert_eq!(bytes, frame(&bytes[5..5 + len]));
        assert_eq!(bytes[5], 0xD4);
        let code = bytes[6];
        let params = &bytes[7..5 + len];
        self.commands.push(code);
        let data = match code {
            0x02 => Some(vec![self.ic, 1, 6, 7]),
            0x14 => {
                assert_eq!(params, [0x01]);
                Some(vec![])
            }
            0x32 => {
                if params[0] == 0x05 {
                    assert_ne!(params[3], 0xFF);
                    self.bounded = true;
                } else {
                    assert_eq!(params, [0x01, 0x00]);
                }
                Some(vec![])
            }
            0x4A => {
                assert_eq!(params, [0x01, 0x00]);
                self.bounded.then(|| self.target.clone())
            }
            _ => panic!("unexpected command {code:#04x}"),
        };
        let answer = match (&self.raw_reply, data) {
            (Some((c, raw)), _) if *c == code => Some(raw.clone()),
            (_, data) => data.map(|d| reply(code, &d)),
        };
        // A new command aborts the previous one.
        self.pending = vec![self.raw_ack.clone().unwrap_or(ACK.to_vec())];
        self.pending.extend(answer);
        self.busy_left = self.busy;
    }

    fn read(&mut self, out: &mut [u8]) -> Result<(), BusError> {
        out.fill(0);
        if self.busy_left > 0 || self.pending.is_empty() {
            self.busy_left = self.busy_left.saturating_sub(1);
            return if self.refuses_while_busy {
                Err(BusError::Nack)
            } else {
                Ok(())
            };
        }
        out[0] = 1;
        if out.len() > 1 {
            let frame = self.pending.remove(0);
            let n = frame.len().min(out.len() - 1);
            out[1..=n].copy_from_slice(&frame[..n]);
            self.busy_left = self.busy;
        }
        Ok(())
    }
}

#[derive(Clone)]
struct Fake(Rc<RefCell<Chip>>);

impl ErrorType for Fake {
    type Error = BusError;
}

impl I2c for Fake {
    async fn transaction(
        &mut self,
        address: u8,
        operations: &mut [Operation<'_>],
    ) -> Result<(), BusError> {
        assert_eq!(address, ADDRESS);
        let mut chip = self.0.borrow_mut();
        let number = chip.transfers;
        chip.transfers += 1;
        if chip.fail_at == Some(number) {
            return Err(BusError::Timeout);
        }
        if chip.powered_off {
            return Err(BusError::Nack);
        }
        let [operation] = operations else {
            panic!("one operation per transaction")
        };
        match operation {
            Operation::Write(_) if chip.refused < chip.refused_writes => {
                chip.refused += 1;
                Err(BusError::Nack)
            }
            Operation::Write(bytes) => {
                chip.refused = 0;
                chip.bytes += bytes.len();
                chip.command(bytes);
                Ok(())
            }
            Operation::Read(out) => {
                chip.bytes += out.len();
                chip.read(out)
            }
        }
    }
}

impl DelayNs for Fake {
    async fn delay_ns(&mut self, ns: u32) {
        self.0.borrow_mut().waited_ms += u64::from(ns) / 1_000_000;
    }
}

/// The fakes never wait.
fn run<F: Future>(future: F) -> F::Output {
    match pin!(future).poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(output) => output,
        Poll::Pending => panic!("a fake waited"),
    }
}

fn reader(target: Vec<u8>) -> (Fake, Pn532<Fake, Fake>) {
    let fake = Fake(Rc::new(RefCell::new(Chip {
        target,
        ic: 0x32,
        ..Chip::default()
    })));
    let driver = Pn532::new(fake.clone(), fake.clone());
    (fake, driver)
}

type Polled = Result<Option<BadgeNumber>, Pn532Error<BusError>>;

fn poll(driver: &mut Pn532<Fake, Fake>) -> Polled {
    run(driver.poll())
}

fn number(uid: &[u8]) -> Option<BadgeNumber> {
    BadgeNumber::new(uid)
}

#[test]
fn reads_numbers_of_4_7_and_10_bytes_and_an_empty_field() {
    for uid in [&UID4[..], &UID7, &UID10] {
        let (_, mut driver) = reader(card(uid, &[]));
        assert_eq!(poll(&mut driver), Ok(number(uid)));
        assert_eq!(poll(&mut driver), Ok(number(uid)));
    }
    let (_, mut driver) = reader(vec![0]);
    assert_eq!(poll(&mut driver), Ok(None));
}

#[test]
fn a_card_with_an_ats_is_read() {
    let ats = [0x06, 0x75, 0x77, 0x81, 0x02, 0x80];
    let (_, mut driver) = reader(card(&UID7, &ats));
    assert_eq!(poll(&mut driver), Ok(number(&UID7)));
    // The longest ATS with historical bytes, after the longest number.
    let mut ats = [0; 20];
    ats[0] = 20;
    let (_, mut driver) = reader(card(&UID10, &ats));
    assert_eq!(poll(&mut driver), Ok(number(&UID10)));
}

#[test]
fn sets_up_once_and_switches_the_field_off_after_each_search() {
    let (fake, mut driver) = reader(card(&UID4, &[]));
    poll(&mut driver).unwrap();
    assert_eq!(fake.0.borrow().commands, [0x02, 0x14, 0x32, 0x4A, 0x32]);
    let (transfers, bytes) = {
        let mut chip = fake.0.borrow_mut();
        chip.commands.clear();
        (
            std::mem::take(&mut chip.transfers),
            std::mem::take(&mut chip.bytes),
        )
    };
    assert_eq!((transfers, bytes), (25, 203));
    poll(&mut driver).unwrap();
    let chip = fake.0.borrow();
    assert_eq!(chip.commands, [0x4A, 0x32]);
    assert_eq!((chip.transfers, chip.bytes), (10, 113));
}

#[test]
fn a_badge_number_shows_no_digit() {
    let shown = format!("{:?}", number(&UID7));
    assert_eq!(shown, "Some(BadgeNumber(..))");
    for len in [0, 3, 5, 8, 11] {
        assert_eq!(BadgeNumber::new(&[0; 11][..len]), None);
    }
}

#[test]
fn every_flipped_byte_of_the_reply_is_refused_or_reads_the_same_number() {
    let good = reply(0x4A, &card(&UID7, &[]));
    for at in 0..good.len() {
        for mask in (0..8).map(|bit| 1u8 << bit).chain([0xFF]) {
            let mut bad = good.clone();
            bad[at] ^= mask;
            let (fake, mut driver) = reader(vec![]);
            fake.0.borrow_mut().raw_reply = Some((0x4A, bad));
            if let Ok(badge) = poll(&mut driver) {
                assert_eq!(badge, number(&UID7), "byte {at} mask {mask:#04x}");
            }
        }
    }
}

#[test]
fn wrong_checksums_short_and_overlong_replies_are_errors() {
    let good = reply(0x4A, &card(&UID4, &[]));
    let flipped = |at: usize| {
        let mut bad = good.clone();
        bad[at] ^= 1;
        bad
    };
    let mut overlong = vec![0, 0, 0xFF, 0x80, 0x80];
    overlong.resize(140, 0);
    for (raw, error) in [
        (flipped(4), FrameError::Length),
        (flipped(good.len() - 2), FrameError::Checksum),
        (good[..good.len() - 4].to_vec(), FrameError::Checksum),
        (good[..4].to_vec(), FrameError::Length),
        (overlong, FrameError::Length),
        (vec![], FrameError::Start),
        (frame(&[0x7F]), FrameError::Refused),
        (reply(0x02, &[0]), FrameError::Unexpected),
    ] {
        let (fake, mut driver) = reader(vec![]);
        fake.0.borrow_mut().raw_reply = Some((0x4A, raw));
        assert_eq!(poll(&mut driver), Err(Pn532Error::Frame(error)));
    }
}

#[test]
fn a_reply_that_does_not_fit_its_command_is_an_error() {
    let lying = |len: u8| {
        let mut data = card(&UID4, &[]);
        data[5] = len;
        data
    };
    for data in [
        vec![],
        vec![0, 0],
        vec![2],
        vec![1, 1, 0, 4],
        lying(5),
        lying(7),
        lying(10),
        lying(0xFF),
        card(&UID7, &[0x09, 0x75]),
        // A 7-byte number announced as 4: what is left is no ATS.
        {
            let mut data = card(&UID7, &[]);
            data[5] = 4;
            data
        },
    ] {
        let (_, mut driver) = reader(data.clone());
        assert_eq!(poll(&mut driver), Err(Pn532Error::Reply), "{}", data.len());
    }
}

#[test]
fn a_missing_ack_and_another_chip_are_errors() {
    let (fake, mut driver) = reader(vec![0]);
    fake.0.borrow_mut().raw_ack = Some(vec![0, 0, 0xFF, 0xFF, 0, 0]);
    assert_eq!(poll(&mut driver), Err(Pn532Error::Ack));
    let (fake, mut driver) = reader(vec![0]);
    fake.0.borrow_mut().ic = 0x33;
    assert_eq!(poll(&mut driver), Err(Pn532Error::WrongChip));
    assert_eq!(fake.0.borrow().commands, [0x02]);
}

#[test]
fn no_reader_at_all_fails_the_poll_after_a_bounded_number_of_writes() {
    let (fake, mut driver) = reader(vec![0]);
    fake.0.borrow_mut().powered_off = true;
    assert_eq!(poll(&mut driver), Err(Pn532Error::Bus(BusError::Nack)));
    let chip = fake.0.borrow();
    assert_eq!(chip.transfers, WRITE_TRIES as usize);
    assert_eq!(
        chip.waited_ms,
        u64::from((WRITE_TRIES - 1) * READY_INTERVAL_MS)
    );
}

#[test]
fn a_write_refused_right_after_an_exchange_is_tried_again() {
    for refused in [1, WRITE_TRIES - 1] {
        let (fake, mut driver) = reader(card(&UID4, &[]));
        fake.0.borrow_mut().refused_writes = refused;
        assert_eq!(poll(&mut driver), Ok(number(&UID4)));
        assert_eq!(fake.0.borrow().commands, [0x02, 0x14, 0x32, 0x4A, 0x32]);
    }
    let (fake, mut driver) = reader(card(&UID4, &[]));
    fake.0.borrow_mut().refused_writes = WRITE_TRIES;
    assert_eq!(poll(&mut driver), Err(Pn532Error::Bus(BusError::Nack)));
    assert!(fake.0.borrow().commands.is_empty());
}

#[test]
fn every_failed_transfer_ends_the_poll_and_the_next_one_sets_up_again() {
    // Up to the switching off of the field, the last five transfers.
    for at in 0..20 {
        let (fake, mut driver) = reader(card(&UID4, &[]));
        fake.0.borrow_mut().fail_at = Some(at);
        assert_eq!(poll(&mut driver), Err(Pn532Error::Bus(BusError::Timeout)));
        assert_eq!(fake.0.borrow().transfers, at + 1);
        fake.0.borrow_mut().commands.clear();
        assert_eq!(poll(&mut driver), Ok(number(&UID4)));
        assert_eq!(fake.0.borrow().commands, [0x02, 0x14, 0x32, 0x4A, 0x32]);
    }
}

/// A badge that was read is a presentation, maybe a stop: not lost with the field off command.
#[test]
fn a_badge_read_is_given_when_the_field_stays_on() {
    for at in 20..25 {
        let (fake, mut driver) = reader(card(&UID4, &[]));
        fake.0.borrow_mut().fail_at = Some(at);
        assert_eq!(poll(&mut driver), Ok(number(&UID4)), "transfer {at}");
        fake.0.borrow_mut().commands.clear();
        assert_eq!(poll(&mut driver), Ok(number(&UID4)));
        assert_eq!(fake.0.borrow().commands, [0x02, 0x14, 0x32, 0x4A, 0x32]);
        // With an empty field there is nothing to keep.
        let (fake, mut driver) = reader(vec![0]);
        fake.0.borrow_mut().fail_at = Some(at);
        assert_eq!(poll(&mut driver), Err(Pn532Error::Bus(BusError::Timeout)));
    }
}

#[test]
fn only_a_failed_transfer_is_a_bus_error() {
    let is_bus = <Pn532<Fake, Fake> as BadgeReader>::is_bus_error;
    assert!(is_bus(&Pn532Error::Bus(BusError::Nack)));
    for error in [
        Pn532Error::NotReady,
        Pn532Error::Ack,
        Pn532Error::Frame(FrameError::Checksum),
        Pn532Error::WrongChip,
        Pn532Error::Reply,
    ] {
        assert!(!is_bus(&error), "{error:?}");
    }
}

#[test]
fn a_busy_reader_is_waited_for() {
    for refuses in [false, true] {
        let (fake, mut driver) = reader(card(&UID4, &[]));
        {
            let mut chip = fake.0.borrow_mut();
            chip.busy = READY_CHECKS - 1;
            chip.refuses_while_busy = refuses;
        }
        assert_eq!(poll(&mut driver), Ok(number(&UID4)));
    }
}

#[test]
fn a_reader_never_ready_ends_the_poll() {
    for refuses in [false, true] {
        let (fake, mut driver) = reader(vec![0]);
        {
            let mut chip = fake.0.borrow_mut();
            chip.busy = u32::MAX;
            chip.refuses_while_busy = refuses;
        }
        assert_eq!(poll(&mut driver), Err(Pn532Error::NotReady));
        let chip = fake.0.borrow();
        assert_eq!(chip.transfers, 1 + READY_CHECKS as usize);
        assert_eq!(chip.waited_ms, u64::from(READY_CHECKS * READY_INTERVAL_MS));
    }
}

#[test]
fn a_reader_that_lost_power_is_set_up_again() {
    let (fake, mut driver) = reader(card(&UID4, &[]));
    assert_eq!(poll(&mut driver), Ok(number(&UID4)));
    fake.0.borrow_mut().powered_off = true;
    assert!(poll(&mut driver).is_err());
    assert!(poll(&mut driver).is_err());
    {
        let mut chip = fake.0.borrow_mut();
        chip.powered_off = false;
        chip.bounded = false;
    }
    assert_eq!(poll(&mut driver), Ok(number(&UID4)));
}

#[test]
fn a_reader_back_before_the_next_poll_is_set_up_after_one_failed_poll() {
    let (fake, mut driver) = reader(vec![0]);
    poll(&mut driver).unwrap();
    // Power cycled between two polls: its search is endless again.
    fake.0.borrow_mut().bounded = false;
    assert_eq!(poll(&mut driver), Err(Pn532Error::NotReady));
    assert_eq!(poll(&mut driver), Ok(None));
}

#[test]
fn scenario_reader_returns() {
    let (fake, mut driver) = reader(card(&UID4, &[]));
    let mut filter = PresentationFilter::new();
    fake.0.borrow_mut().powered_off = true;
    let mut now = 0;
    let mut presented = 0;
    for at in 0..400 {
        if at == 20 {
            fake.0.borrow_mut().powered_off = false;
        }
        now += if at < 20 { 5000 } else { 200 };
        presented += u32::from(filter.observe(&poll(&mut driver), now).is_some());
    }
    assert_eq!(presented, 0);
    fake.0.borrow_mut().target = vec![0];
    for _ in 0..10 {
        now += 200;
        filter.observe(&poll(&mut driver), now);
    }
    fake.0.borrow_mut().target = card(&UID4, &[]);
    assert_eq!(filter.observe(&poll(&mut driver), now + 200), number(&UID4));
}

proptest! {
    #[test]
    fn arbitrary_replies_never_panic(
        code in prop::sample::select(vec![0x02u8, 0x14, 0x32, 0x4A]),
        raw in prop::collection::vec(any::<u8>(), 0..80),
    ) {
        let (fake, mut driver) = reader(vec![0]);
        fake.0.borrow_mut().raw_reply = Some((code, raw));
        let _ = poll(&mut driver);
    }

    #[test]
    fn arbitrary_target_data_never_panics(data in prop::collection::vec(any::<u8>(), 0..50)) {
        let (_, mut driver) = reader(data);
        let _ = poll(&mut driver);
    }
}
