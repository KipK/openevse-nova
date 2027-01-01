//! The published image that a download fetches (change `m6-github-update`, design D1, D2, D4): its
//! address, the request of one range, and the answer to it.
//!
//! The address is made of fixed text, a [`Version`] and the [`Chip`]. Nothing else of a request gets
//! into it, so no request leads to another host or another file.

use heapless::Vec;

use crate::error::ApiError;

/// The one host: the name to resolve, the name that its certificate must hold, and the `Host` header.
pub const HOST: &str = "kipk.github.io";
pub const PORT: u16 = 443;

/// One range is one sector of the flash.
const SECTOR: u32 = 4096;
/// Five digits a number. With `0.0.0+` before it, it fills the 32 bytes of an image's version.
const VERSION_MAX: usize = "v99999.99999.99999-beta.99".len();
/// The longest request: the longest version and chip name, two offsets of ten digits.
const REQUEST_MAX: usize = 142;

/// Why nothing, or not all, was fetched: the `reason` of `download_failed`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DownloadFailure {
    /// The name of the host was not found.
    Dns,
    /// Not connected, or cut.
    Tcp,
    Timeout,
    TlsCertificate,
    TlsHandshake,
    /// 404: no such version on the site, or not yet.
    NotPublished,
    /// Any other answer than the range asked for.
    Http,
}

impl DownloadFailure {
    pub fn reason(self) -> &'static str {
        names!(self, DownloadFailure {
            Dns => "dns",
            Tcp => "tcp",
            Timeout => "timeout",
            TlsCertificate => "tls_certificate",
            TlsHandshake => "tls_handshake",
            NotPublished => "not_published",
            Http => "http",
        })
    }
}

impl From<DownloadFailure> for ApiError {
    fn from(reason: DownloadFailure) -> Self {
        Self::DownloadFailed { reason }
    }
}

/// A published version, in one of three forms: `vX.Y.Z`, a release; `vX.Y.Z-beta.N`, a beta with N
/// from 1 to 99; 7 lowercase hex characters, the commit of a development build. X, Y and Z have one
/// to five digits; no number has a sign or a leading zero.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version(Vec<u8, VERSION_MAX>);

impl Version {
    pub fn parse(text: &[u8]) -> Option<Self> {
        let accepted = match text.strip_prefix(b"v") {
            Some(rest) => is_numbered(rest),
            None => text.len() == 7 && text.iter().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')),
        };
        if !accepted {
            return None;
        }
        Vec::from_slice(text).ok().map(Self)
    }

    /// Before the first erase: the image is Nova's, and what follows the `+` of its version is the
    /// version asked for. `image_version` is that of its descriptor, `0.0.0+v1.2.0` or `0.0.0+1a2b3c4`.
    pub fn check_image(&self, is_nova: bool, image_version: &[u8]) -> Result<(), ApiError> {
        let asked = split(image_version, b'+').is_some_and(|(_, build)| build == self.0);
        if is_nova && asked {
            Ok(())
        } else {
            Err(ApiError::InvalidImage { reason: "version" })
        }
    }
}

/// What follows the `v` of a release or of a beta.
fn is_numbered(text: &[u8]) -> bool {
    let (release, pre) = match split(text, b'-') {
        Some((release, pre)) => (release, Some(pre)),
        None => (text, None),
    };
    let beta = pre.is_none_or(|pre| {
        pre.strip_prefix(b"beta.")
            .is_some_and(|n| n.len() <= 2 && n != b"0" && is_number(n))
    });
    let mut numbers = release.split(|&b| b == b'.');
    let three = numbers.by_ref().take(3).filter(|n| is_number(n)).count() == 3;
    beta && three && numbers.next().is_none()
}

fn is_number(text: &[u8]) -> bool {
    (1..=5).contains(&text.len())
        && text.iter().all(u8::is_ascii_digit)
        && (text.len() == 1 || !text.starts_with(b"0"))
}

/// The chip of this unit, as the name of its image has it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Chip {
    Esp32,
    Esp32s3,
}

impl Chip {
    fn name(self) -> &'static str {
        match self {
            Self::Esp32 => "esp32",
            Self::Esp32s3 => "esp32s3",
        }
    }
}

/// One sector of the image, or what is left of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Range {
    start: u32,
    /// The size of the image, once the first answer has given it.
    total: Option<u32>,
}

/// What an accepted answer gives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Answer {
    /// The size of the image.
    pub total: u32,
    /// The length of the range.
    pub len: usize,
    /// How much of the range came with the headers: it is now at the front of the block. The rest is
    /// to be read behind it, up to `len` and not further.
    pub received: usize,
}

impl Range {
    pub const FIRST: Self = Self {
        start: 0,
        total: None,
    };

    /// The range that follows the `received` bytes of an image of `total`. The caller stops at
    /// `total`.
    pub fn after(received: u32, total: u32) -> Self {
        Self {
            start: received,
            total: Some(total),
        }
    }

    /// The length of this range in an image of `total` bytes.
    fn len_in(self, total: u32) -> u32 {
        total.saturating_sub(self.start).min(SECTOR)
    }

    /// The request to send. Not inlined, like [`Self::answer`]: neither adds to the frame of a caller
    /// that waits.
    #[inline(never)]
    pub fn request(self, version: &Version, chip: Chip) -> Vec<u8, REQUEST_MAX> {
        let len = self.total.map_or(SECTOR, |total| self.len_in(total));
        let last = self.start.saturating_add(len.saturating_sub(1));
        let mut out = Vec::new();
        let parts: [&[u8]; 11] = [
            b"GET /openevse-nova/firmware/",
            version.0.as_slice(),
            b"/nova-",
            chip.name().as_bytes(),
            b".bin HTTP/1.1\r\nHost: ",
            HOST.as_bytes(),
            b"\r\nRange: bytes=",
            &decimal(self.start),
            b"-",
            &decimal(last),
            b"\r\n\r\n",
        ];
        for part in parts {
            // Cannot fail: the longest request fits.
            let _ = out.extend_from_slice(part);
        }
        out
    }

    /// Looks at the first `received` bytes of the answer, all of it so far, in `block`, the buffer of
    /// the sector. `None`: the headers go on, read more behind them. With the end of the headers, the
    /// bytes of the range move to the front of `block`.
    ///
    /// The headers fit in `block` or the answer is refused. The status is judged as soon as its line
    /// is there: what follows a refusal can be too large to receive.
    #[inline(never)]
    pub fn answer(
        self,
        block: &mut [u8],
        received: usize,
    ) -> Result<Option<Answer>, DownloadFailure> {
        const REFUSED: DownloadFailure = DownloadFailure::Http;
        let bytes = block.get(..received).ok_or(REFUSED)?;
        let unfinished = if received < block.len() {
            Ok(None)
        } else {
            Err(REFUSED)
        };
        let Some((status, mut rest)) = line(bytes) else {
            return unfinished;
        };
        match status.strip_prefix(b"HTTP/1.1 ").ok_or(REFUSED)? {
            [b'2', b'0', b'6'] | [b'2', b'0', b'6', b' ', ..] => {}
            [b'4', b'0', b'4'] | [b'4', b'0', b'4', b' ', ..] => {
                return Err(DownloadFailure::NotPublished)
            }
            _ => return Err(REFUSED),
        }
        let (mut length, mut range) = (None, None);
        loop {
            let Some((header, after)) = line(rest) else {
                return unfinished;
            };
            rest = after;
            if header.is_empty() {
                break;
            }
            let (name, value) = split(header, b':').ok_or(REFUSED)?;
            // A space in a name is a header folded over two lines, or one that hides from the
            // comparisons below.
            if name.is_empty() || name.iter().any(u8::is_ascii_whitespace) {
                return Err(REFUSED);
            }
            let is = |other: &[u8]| name.eq_ignore_ascii_case(other);
            // Any encoding is refused, and a length or a range given twice, whatever its values.
            let refused = if is(b"content-length") {
                length
                    .replace(number(value.trim_ascii()).ok_or(REFUSED)?)
                    .is_some()
            } else if is(b"content-range") {
                range
                    .replace(content_range(value.trim_ascii()).ok_or(REFUSED)?)
                    .is_some()
            } else {
                is(b"transfer-encoding") || is(b"content-encoding")
            };
            if refused {
                return Err(REFUSED);
            }
        }
        let (Some(length), Some((start, last, total))) = (length, range) else {
            return Err(REFUSED);
        };
        let len = self.len_in(total);
        let as_asked = len > 0
            && length == len
            && start == self.start
            && last.checked_sub(start) == Some(len - 1)
            && self.total.is_none_or(|first| first == total);
        let (len, body) = (len as usize, rest.len());
        if !as_asked || body > len {
            return Err(REFUSED);
        }
        block.copy_within(received - body..received, 0);
        Ok(Some(Answer {
            total,
            len,
            received: body,
        }))
    }
}

/// The text up to the first CRLF, and what follows it.
fn line(bytes: &[u8]) -> Option<(&[u8], &[u8])> {
    let end = bytes.windows(2).position(|two| two == b"\r\n")?;
    Some((bytes.get(..end)?, bytes.get(end + 2..)?))
}

/// What is before and after the first `at`.
fn split(text: &[u8], at: u8) -> Option<(&[u8], &[u8])> {
    let end = text.iter().position(|&b| b == at)?;
    Some((text.get(..end)?, text.get(end + 1..)?))
}

/// `bytes <first>-<last>/<size of the file>`.
fn content_range(text: &[u8]) -> Option<(u32, u32, u32)> {
    let (first, rest) = split(text.strip_prefix(b"bytes ")?, b'-')?;
    let (last, total) = split(rest, b'/')?;
    Some((number(first)?, number(last)?, number(total)?))
}

/// Digits only. A number that does not fit becomes the largest one, which is refused as too large
/// where it is used.
fn number(text: &[u8]) -> Option<u32> {
    if text.is_empty() {
        return None;
    }
    text.iter().try_fold(0u32, |n, b| {
        b.is_ascii_digit()
            .then(|| n.saturating_mul(10).saturating_add(u32::from(b - b'0')))
    })
}

fn decimal(mut n: u32) -> Vec<u8, 10> {
    let mut digits = Vec::new();
    loop {
        // Cannot fail: a `u32` has at most ten digits.
        let _ = digits.push(b'0' + (n % 10) as u8);
        n /= 10;
        if n == 0 {
            break;
        }
    }
    digits.reverse();
    digits
}

#[cfg(test)]
mod tests;
