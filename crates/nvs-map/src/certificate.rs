//! The broker certificate in sector 30 of the data partition (change `m6-mqtt-tls`, design D2;
//! spec `config`). When it is stored, erased and read is decided by `config`.
//!
//! The sector: the mark, Nova's and the number of the format; the length, `u32` LE; the CRC-32 of
//! the length and the certificate; the certificate (DER), padded with `0xFF` to a flash word
//! ([`config::StagedCertificate`] builds all of it but the mark). The mark is written last: a
//! store that is cut leaves none, and without it there is no certificate. A power cut during an
//! erase may leave the mark over damaged data: the state is then [`Certificate::Damaged`].

use alloc::vec::Vec;

use config::{certificate_checksum, CertificateOp, CERTIFICATE_MAX};
use embedded_storage_async::nor_flash::{NorFlash, ReadNorFlash};

use crate::{FLASH_SECTOR, FLASH_WORD};

/// The sector of the certificate, counted from 0 in the data partition.
pub const CERTIFICATE_SECTOR: u32 = 30;
const MARK: [u8; 4] = *b"NvC\x01";
/// The mark, the length and the CRC.
const HEADER: usize = 12;

/// The sector of the certificate, from [`find_certificate_sector`](crate::find_certificate_sector)
/// only.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CertificateArea(pub(crate) u32);

impl CertificateArea {
    pub fn range(&self) -> core::ops::Range<u32> {
        self.0..self.0 + FLASH_SECTOR as u32
    }

    /// Whether `len` bytes at `at` lie whole inside the sector: asked before every flash call.
    fn holds(&self, at: u32, len: usize) -> bool {
        let end = u32::try_from(len).ok().and_then(|len| at.checked_add(len));
        at >= self.0 && end.is_some_and(|end| end <= self.range().end)
    }

    /// Whether the mark is there, the only thing read at the start. A sector that cannot be read
    /// counts as marked: its certificate is damaged, not absent.
    pub async fn marked<F: ReadNorFlash>(&self, flash: &mut F) -> bool {
        let mut mark = [0; MARK.len()];
        !self.read_at(flash, 0, &mut mark).await || mark == MARK
    }

    /// The certificate, for a connection.
    pub async fn load<F: ReadNorFlash>(&self, flash: &mut F) -> Certificate {
        let mut header = [0; HEADER];
        if !self.read_at(flash, 0, &mut header).await {
            return Certificate::Damaged;
        }
        let [m0, m1, m2, m3, l0, l1, l2, l3, c0, c1, c2, c3] = header;
        if [m0, m1, m2, m3] != MARK {
            return Certificate::None;
        }
        let len = usize::try_from(u32::from_le_bytes([l0, l1, l2, l3])).unwrap_or(usize::MAX);
        if len == 0 || len > CERTIFICATE_MAX {
            return Certificate::Damaged;
        }
        let Some(mut der) = zeroed(len.next_multiple_of(FLASH_WORD)) else {
            return Certificate::NoMemory;
        };
        if !self.read_at(flash, HEADER, &mut der).await {
            return Certificate::Damaged;
        }
        der.truncate(len);
        if u32::from_le_bytes([c0, c1, c2, c3]) != certificate_checksum(&[l0, l1, l2, l3], &der) {
            return Certificate::Damaged;
        }
        Certificate::Stored(der)
    }

    /// One flash call at most, and its verdict for
    /// [`ConfigManager::done_certificate`](config::ConfigManager::done_certificate): whether it
    /// succeeded, and for [`CertificateOp::Check`] whether the mark is there. A dropped future is
    /// like a failed call.
    pub async fn perform<F: NorFlash>(&self, flash: &mut F, op: &mut CertificateOp) -> bool {
        // One write for two operations: each one written out is code in the image.
        let (at, bytes) = match op {
            CertificateOp::Erase { .. } => {
                return self.holds(self.0, FLASH_SECTOR)
                    && flash.erase(self.0, self.range().end).await.is_ok();
            }
            CertificateOp::Verify(staged) => {
                return self.read_at(flash, MARK.len(), &mut staged.read_back).await
                    && staged.read_back == staged.image;
            }
            CertificateOp::Check => return self.marked(flash).await,
            CertificateOp::Write(staged) => (MARK.len(), &staged.image[..]),
            CertificateOp::Mark => (0, &MARK[..]),
        };
        self.write_at(flash, at, bytes).await
    }

    async fn read_at<F: ReadNorFlash>(&self, flash: &mut F, at: usize, bytes: &mut [u8]) -> bool {
        let at = self.0 + at as u32;
        self.holds(at, bytes.len()) && flash.read(at, bytes).await.is_ok()
    }

    async fn write_at<F: NorFlash>(&self, flash: &mut F, at: usize, bytes: &[u8]) -> bool {
        let at = self.0 + at as u32;
        self.holds(at, bytes.len()) && flash.write(at, bytes).await.is_ok()
    }
}

/// What the sector holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Certificate {
    /// Blank, data of another firmware, or a store that was cut.
    None,
    /// DER.
    Stored(Vec<u8>),
    /// Nova's mark, and a certificate that cannot be read or is not the one written.
    Damaged,
    NoMemory,
}

fn zeroed(len: usize) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(len).ok()?;
    bytes.resize(len, 0);
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_lies_whole_inside_the_sector_is_admitted() {
        let area = CertificateArea(0xA000);
        assert!(area.holds(0xA000, FLASH_SECTOR) && area.holds(0xAFFC, 4));
        assert!(!area.holds(0x9FFC, 4), "starts before");
        assert!(!area.holds(0xAFFC, 8), "ends after");
        assert!(!area.holds(0xB000, 4), "starts after");
        assert!(!area.holds(0xA000, FLASH_SECTOR + 4));
        assert!(!area.holds(u32::MAX, 4));
    }
}
