//! PN532 on I2C (NXP UM0701-02, <https://www.nxp.com/docs/en/user-guide/141520.pdf>).
//!
//! An exchange is: write the command frame, wait until ready, read the ACK, wait until ready,
//! read the reply (§6.2.4). Every read starts with a status byte whose bit 0 says ready. Before
//! that, a read may also be refused. The bus is free between transfers.
//!
//! No transfer is wrapped in a timeout nor dropped midway: the bus of the caller bounds each one.
//! The first failed transfer ends the poll (but for the refused address of a command, tried
//! [`WRITE_TRIES`] times), and the next one starts again from the setup, which
//! is also how a reader that lost its power is configured again: left at its defaults it looks
//! for a card for ever, so its reply never becomes ready.

use embedded_hal_async::delay::DelayNs;
use embedded_hal_async::i2c::{Error as _, ErrorKind, I2c};

use crate::frame::{self, FrameError};
use crate::{BadgeNumber, BadgeReader};

/// Seven-bit I2C address (§6.2.4).
pub const ADDRESS: u8 = 0x24;
/// Wait before each look at the status byte.
pub const READY_INTERVAL_MS: u32 = 5;
/// Looks at the status byte before a reply is given up.
pub const READY_CHECKS: u32 = 40;
/// Writes of a command before an address left unacknowledged is a failure, [`READY_INTERVAL_MS`]
/// apart: the reader may refuse it right after an exchange (§6.2.4), and commands follow each other.
pub const WRITE_TRIES: u32 = 4;

const GET_FIRMWARE_VERSION: u8 = 0x02;
const SAM_CONFIGURATION: u8 = 0x14;
const RF_CONFIGURATION: u8 = 0x32;
const IN_LIST_PASSIVE_TARGET: u8 = 0x4A;

/// The IC byte of GetFirmwareVersion (§7.2.2).
const IC_PN532: u8 = 0x32;
/// Longest command with its parameters (MaxRetries).
const MAX_COMMAND: usize = 5;
/// Status byte and reply frame of the longest read: a 10-byte number with a 20-byte ATS takes 45.
/// The longest ATS read is 39 bytes after a 10-byte number; a longer one fails the poll.
const MAX_READ: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pn532Error<E> {
    /// A transfer failed.
    Bus(E),
    /// Still not ready after [`READY_CHECKS`].
    NotReady,
    /// The command was not acknowledged.
    Ack,
    Frame(FrameError),
    /// The chip that answered is no PN532.
    WrongChip,
    /// A well framed reply whose content does not fit the command.
    Reply,
}

pub struct Pn532<I, D> {
    i2c: I,
    delay: D,
    set_up: bool,
}

impl<I: I2c, D: DelayNs> Pn532<I, D> {
    /// `i2c` must give each transfer a timeout of its own.
    pub fn new(i2c: I, delay: D) -> Self {
        Self {
            i2c,
            delay,
            set_up: false,
        }
    }

    async fn set_up(&mut self) -> Result<(), Pn532Error<I::Error>> {
        let mut read = [0; MAX_READ];
        let version = self.exchange(&[GET_FIRMWARE_VERSION], 4, &mut read).await?;
        if version.first() != Some(&IC_PN532) {
            return Err(Pn532Error::WrongChip);
        }
        // §7.2.10: normal mode, the SAM is not used.
        self.exchange(&[SAM_CONFIGURATION, 0x01], 0, &mut read)
            .await?;
        // §7.3.1 item 5: the two defaults, then one retry of the passive activation instead of
        // endless ones, so that every search ends.
        self.exchange(&[RF_CONFIGURATION, 0x05, 0xFF, 0x01, 0x01], 0, &mut read)
            .await?;
        Ok(())
    }

    /// Looks for one 106 kbps type A target (§7.3.5), then switches the field off (§7.3.1 item
    /// 1): a card that was selected, ISO-DEP ones included, answers the next search only after
    /// losing its power.
    ///
    /// Also says whether the field went off. A badge read is given even if it did not: it may be
    /// a stop, and the next poll sets the reader up again.
    async fn search(&mut self) -> Result<(Option<BadgeNumber>, bool), Pn532Error<I::Error>> {
        let mut read = [0; MAX_READ];
        let data = self
            .exchange(
                &[IN_LIST_PASSIVE_TARGET, 0x01, 0x00],
                MAX_READ - 1 - frame::OVERHEAD,
                &mut read,
            )
            .await?;
        let badge = target(data).ok_or(Pn532Error::Reply)?;
        let off = self
            .exchange(&[RF_CONFIGURATION, 0x01, 0x00], 0, &mut read)
            .await
            .map(|_| ());
        match (badge, off) {
            (Some(_), Err(_)) => Ok((badge, false)),
            (_, off) => off.map(|()| (badge, true)),
        }
    }

    /// Sends `command` and returns the data of its reply, of at most `max_data` bytes.
    async fn exchange<'a>(
        &mut self,
        command: &[u8],
        max_data: usize,
        read: &'a mut [u8; MAX_READ],
    ) -> Result<&'a [u8], Pn532Error<I::Error>> {
        let mut out = [0; MAX_COMMAND + frame::OVERHEAD];
        self.write(frame::encode(command, &mut out)).await?;

        self.wait_ready().await?;
        let ack = &mut read[..1 + frame::ACK.len()];
        self.i2c.read(ADDRESS, ack).await.map_err(Pn532Error::Bus)?;
        if ack[0] & 1 == 0 || ack[1..] != frame::ACK {
            return Err(Pn532Error::Ack);
        }

        self.wait_ready().await?;
        let reply = &mut read[..1 + frame::OVERHEAD + max_data];
        self.i2c
            .read(ADDRESS, reply)
            .await
            .map_err(Pn532Error::Bus)?;
        if reply[0] & 1 == 0 {
            return Err(Pn532Error::NotReady);
        }
        frame::parse(&reply[1..], command[0]).map_err(Pn532Error::Frame)
    }

    async fn write(&mut self, frame: &[u8]) -> Result<(), Pn532Error<I::Error>> {
        let mut tries = 1;
        loop {
            match self.i2c.write(ADDRESS, frame).await {
                Ok(()) => return Ok(()),
                Err(error)
                    if tries < WRITE_TRIES
                        && matches!(error.kind(), ErrorKind::NoAcknowledge(_)) => {}
                Err(error) => return Err(Pn532Error::Bus(error)),
            }
            tries += 1;
            self.delay.delay_ms(READY_INTERVAL_MS).await;
        }
    }

    async fn wait_ready(&mut self) -> Result<(), Pn532Error<I::Error>> {
        for _ in 0..READY_CHECKS {
            self.delay.delay_ms(READY_INTERVAL_MS).await;
            let mut status = [0];
            match self.i2c.read(ADDRESS, &mut status).await {
                Ok(()) if status[0] & 1 != 0 => return Ok(()),
                Ok(()) => {}
                // Refused: not ready either, and it costs no timeout.
                Err(error) if matches!(error.kind(), ErrorKind::NoAcknowledge(_)) => {}
                Err(error) => return Err(Pn532Error::Bus(error)),
            }
        }
        Err(Pn532Error::NotReady)
    }
}

impl<I: I2c, D: DelayNs> BadgeReader for Pn532<I, D> {
    type Error = Pn532Error<I::Error>;

    fn is_bus_error(error: &Self::Error) -> bool {
        matches!(error, Pn532Error::Bus(_))
    }

    async fn poll(&mut self) -> Result<Option<BadgeNumber>, Self::Error> {
        // Restored on success only: after a failure, or a poll dropped midway, set up again.
        if !core::mem::take(&mut self.set_up) {
            self.set_up().await?;
        }
        let (badge, field_off) = self.search().await?;
        self.set_up = field_off;
        Ok(badge)
    }
}

/// The reply data of InListPassiveTarget: `NbTg`, then for a type A target `Tg SENS_RES(2)
/// SEL_RES NFCIDLength NFCID1 [ATS]`, the ATS starting with its own length. The outer `None` is
/// a reply that does not have this shape.
fn target(data: &[u8]) -> Option<Option<BadgeNumber>> {
    match data {
        [0] => Some(None),
        [1, _tg, _atqa0, _atqa1, _sak, len, rest @ ..] => {
            let len = usize::from(*len);
            let number = BadgeNumber::new(rest.get(..len)?)?;
            match &rest[len..] {
                [] => Some(Some(number)),
                ats @ [ats_len, ..] if usize::from(*ats_len) == ats.len() => Some(Some(number)),
                _ => None,
            }
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use proptest::prelude::*;

    use super::*;

    proptest! {
        #[test]
        fn any_target_data_is_read_or_refused(data in prop::collection::vec(any::<u8>(), 0..64)) {
            let _ = target(&data);
            let mut one = std::vec![1, 1, 0, 4, 8];
            one.extend(data);
            let _ = target(&one);
        }
    }
}
