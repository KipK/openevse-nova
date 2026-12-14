//! Streaming validator for an ESP-IDF application image (change `m1-ota`, design D3).
//!
//! Sans-IO and total: [`Parser::feed`] takes arbitrary slices (any split of the same bytes gives
//! the same verdict) and never panics. Layout, from the ESP-IDF "App Image Format" guide and
//! `esp_app_format.h` / `bootloader_support/src/esp_image_format.c` (Apache-2.0; references in
//! design D3):
//!
//! - header, 24 B: magic 0xE9 @0, segment count @1, SPI fields @2..4, entry address @4,
//!   `wp_pin` and `spi_pin_drv` @8..12, `chip_id` u16 @12, legacy `min_chip_rev` @14,
//!   `min_chip_rev_full` u16 @15, `max_chip_rev_full` u16 @17, reserved @19..23,
//!   `hash_appended` @23;
//! - per segment: `load_addr` u32, `data_len` u32 (a multiple of 4), then the data;
//! - then pad to a 16-byte boundary whose last byte is the checksum: the XOR of every segment data
//!   byte, seeded with 0xEF;
//! - the SHA-256 of every byte from offset 0 up to and including that checksum byte, then the
//!   32-byte digest, which ends the image;
//! - `esp_app_desc_t` starts the data of segment 0 (offset 32): magic 0xABCD5432, `version`
//!   @+16, `project_name` @+48, 256 B in all.

use sha2::{Digest, Sha256};

/// `chip_id` of the classic ESP32 (`ESP_CHIP_ID_ESP32`).
pub const CHIP_ESP32: u16 = 0;
/// `chip_id` of the ESP32-S3 (`ESP_CHIP_ID_ESP32S3`).
pub const CHIP_ESP32S3: u16 = 9;
/// `project_name` of Nova's app descriptor (`esp_app_desc!` in the firmware).
pub const NOVA_PROJECT: &[u8] = b"nova-esp32";

const HEADER_LEN: usize = 24;
const SEG_HEADER_LEN: usize = 8;
const MAGIC: u8 = 0xE9;
const MAX_SEGMENTS: u8 = 16;
const CHECKSUM_SEED: u8 = 0xEF;
const DESC_MAGIC: u32 = 0xABCD_5432;
const DESC_START: u64 = (HEADER_LEN + SEG_HEADER_LEN) as u64;
const DESC_LEN: u32 = 256;
/// Bytes of the descriptor kept: magic, secure version, two reserved words, `version`,
/// `project_name`.
const DESC_KEPT: usize = 80;
const DIGEST_LEN: usize = 32;
/// `max_chip_rev_full` of 0 or 0xFFFF means "no maximum" (ESP-IDF `IS_FIELD_SET`).
const REV_UNSET: [u16; 2] = [0, u16::MAX];

/// The chip the image must suit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChipTarget {
    pub chip_id: u16,
    /// Running revision as major * 100 + minor.
    pub revision_full: u16,
}

/// Why an image is refused; the `invalid_image` reason of the API ([`Refusal::as_str`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    Magic,
    SegmentCount,
    Chip,
    ChipRevision,
    NoHash,
    SegmentLength,
    NoAppDescriptor,
    Checksum,
    Sha256,
    /// The image end is not `Content-Length`: trailing data, a short stream, or a segment table that
    /// does not fit.
    Length,
}

impl Refusal {
    pub fn as_str(self) -> &'static str {
        match self {
            Refusal::Magic => "magic",
            Refusal::SegmentCount => "segment_count",
            Refusal::Chip => "chip",
            Refusal::ChipRevision => "chip_revision",
            Refusal::NoHash => "no_hash",
            Refusal::SegmentLength => "segment_length",
            Refusal::NoAppDescriptor => "no_app_descriptor",
            Refusal::Checksum => "checksum",
            Refusal::Sha256 => "sha256",
            Refusal::Length => "length",
        }
    }
}

/// The part of the app descriptor Nova reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AppDescriptor {
    project: [u8; 32],
    version: [u8; 32],
}

fn c_str(field: &[u8; 32]) -> &[u8] {
    let end = field.iter().position(|&b| b == 0).unwrap_or(field.len());
    &field[..end]
}

impl AppDescriptor {
    /// `project_name`, up to its NUL.
    pub fn project(&self) -> &[u8] {
        c_str(&self.project)
    }

    /// `version`, up to its NUL.
    pub fn version(&self) -> &[u8] {
        c_str(&self.version)
    }

    /// Nova's own image; anything else is foreign (design D3 (3)). A label, not a proof.
    pub fn is_nova(&self) -> bool {
        self.project() == NOVA_PROJECT
    }
}

/// A fully validated image.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Verified {
    /// Bytes of the image, digest included: equals `Content-Length`.
    pub len: u32,
    pub descriptor: AppDescriptor,
}

#[derive(Clone, Copy, Debug)]
enum State {
    Header,
    SegHeader,
    SegData {
        left: u32,
    },
    /// Padding, then the checksum byte, up to `end` (exclusive).
    Tail {
        end: u64,
    },
    Digest,
    Done,
}

#[derive(Clone)]
pub struct Parser {
    target: ChipTarget,
    content_length: u64,
    state: State,
    refused: Option<Refusal>,
    /// Bytes consumed so far (the file offset of the next byte).
    pos: u64,
    buf: [u8; HEADER_LEN],
    fill: usize,
    segments_left: u8,
    first_segment: bool,
    xor: u8,
    hasher: Sha256,
    digest: [u8; DIGEST_LEN],
    desc: [u8; DESC_KEPT],
    descriptor: Option<AppDescriptor>,
}

impl Parser {
    pub fn new(target: ChipTarget, content_length: u32) -> Self {
        Parser {
            target,
            content_length: u64::from(content_length),
            state: State::Header,
            refused: None,
            pos: 0,
            buf: [0; HEADER_LEN],
            fill: 0,
            segments_left: 0,
            first_segment: true,
            xor: CHECKSUM_SEED,
            hasher: Sha256::new(),
            digest: [0; DIGEST_LEN],
            desc: [0; DESC_KEPT],
            descriptor: None,
        }
    }

    /// Bytes consumed so far. For tests: the firmware counts the body itself.
    pub fn bytes_seen(&self) -> u64 {
        self.pos
    }

    /// The refusal, once one was found. It is sticky: later bytes are ignored. For tests: the
    /// firmware takes the refusal from [`Parser::feed`] and [`Parser::finish`].
    pub fn refusal(&self) -> Option<Refusal> {
        self.refused
    }

    /// The descriptor, from the moment its first 80 bytes have been fed (byte 112).
    pub fn descriptor(&self) -> Option<&AppDescriptor> {
        self.descriptor.as_ref()
    }

    /// Feeds the next bytes. The early refusals (`magic`, `segment_count`, `chip`,
    /// `chip_revision`, `no_hash`, `segment_length`, `no_app_descriptor`) come within the first 112
    /// bytes, whatever the image length.
    pub fn feed(&mut self, mut data: &[u8]) -> Result<(), Refusal> {
        if let Some(r) = self.refused {
            return Err(r);
        }
        while !data.is_empty() {
            match self.step(data) {
                Ok(used) => data = &data[used..],
                Err(r) => {
                    self.refused = Some(r);
                    return Err(r);
                }
            }
        }
        Ok(())
    }

    /// The verdict at the end of the body: the image is complete and valid, or refused.
    pub fn finish(&self) -> Result<Verified, Refusal> {
        if let Some(r) = self.refused {
            return Err(r);
        }
        match (self.state, self.descriptor) {
            (State::Done, Some(descriptor)) => Ok(Verified {
                len: u32::try_from(self.pos).map_err(|_| Refusal::Length)?,
                descriptor,
            }),
            _ => Err(Refusal::Length),
        }
    }

    /// Consumes at least one byte of `data` (never empty).
    fn step(&mut self, data: &[u8]) -> Result<usize, Refusal> {
        match self.state {
            State::Header => self.collect(data, HEADER_LEN, Self::header_done),
            State::SegHeader => self.collect(data, SEG_HEADER_LEN, Self::segment_header_done),
            State::SegData { left } => {
                let used = data.len().min(left as usize);
                self.segment_data(&data[..used])?;
                let left = left - used as u32;
                self.state = if left > 0 {
                    State::SegData { left }
                } else {
                    self.segment_done()?
                };
                Ok(used)
            }
            State::Tail { end } => {
                // Padding is hashed and unchecked; the last byte of the block is the checksum.
                let pad = (end - 1 - self.pos) as usize;
                if pad > 0 {
                    let used = data.len().min(pad);
                    self.hasher.update(&data[..used]);
                    self.pos += used as u64;
                    return Ok(used);
                }
                if data[0] != self.xor {
                    return Err(Refusal::Checksum);
                }
                self.hasher.update(&data[..1]);
                self.pos += 1;
                self.fill = 0;
                self.state = State::Digest;
                Ok(1)
            }
            State::Digest => {
                let used = data.len().min(DIGEST_LEN - self.fill);
                self.digest[self.fill..self.fill + used].copy_from_slice(&data[..used]);
                self.fill += used;
                self.pos += used as u64;
                if self.fill == DIGEST_LEN {
                    if self.hasher.clone().finalize().as_slice() != self.digest {
                        return Err(Refusal::Sha256);
                    }
                    self.state = State::Done;
                }
                Ok(used)
            }
            State::Done => Err(Refusal::Length),
        }
    }

    /// Fills `buf` to `len` bytes, hashing them, then runs `done`.
    fn collect(
        &mut self,
        data: &[u8],
        len: usize,
        done: fn(&mut Self) -> Result<State, Refusal>,
    ) -> Result<usize, Refusal> {
        let used = data.len().min(len - self.fill);
        self.buf[self.fill..self.fill + used].copy_from_slice(&data[..used]);
        self.hasher.update(&data[..used]);
        self.fill += used;
        self.pos += used as u64;
        if self.fill == len {
            self.fill = 0;
            self.state = done(self)?;
        }
        Ok(used)
    }

    fn header_done(&mut self) -> Result<State, Refusal> {
        let h = &self.buf;
        let word = |at: usize| u16::from_le_bytes([h[at], h[at + 1]]);
        if h[0] != MAGIC {
            return Err(Refusal::Magic);
        }
        if h[1] == 0 || h[1] > MAX_SEGMENTS {
            return Err(Refusal::SegmentCount);
        }
        if word(12) != self.target.chip_id {
            return Err(Refusal::Chip);
        }
        let (min, max) = (word(15), word(17));
        if min > self.target.revision_full
            || (!REV_UNSET.contains(&max) && max < self.target.revision_full)
        {
            return Err(Refusal::ChipRevision);
        }
        if h[23] != 1 {
            return Err(Refusal::NoHash);
        }
        self.segments_left = h[1];
        Ok(State::SegHeader)
    }

    fn segment_header_done(&mut self) -> Result<State, Refusal> {
        let b = &self.buf;
        let len = u32::from_le_bytes([b[4], b[5], b[6], b[7]]);
        if !len.is_multiple_of(4) {
            return Err(Refusal::SegmentLength);
        }
        if self.first_segment && len < DESC_LEN {
            return Err(Refusal::NoAppDescriptor);
        }
        if self.pos + u64::from(len) > self.content_length {
            return Err(Refusal::Length);
        }
        self.segments_left -= 1;
        Ok(if len == 0 {
            self.segment_done()?
        } else {
            State::SegData { left: len }
        })
    }

    fn segment_data(&mut self, data: &[u8]) -> Result<(), Refusal> {
        self.hasher.update(data);
        self.xor = data.iter().fold(self.xor, |acc, b| acc ^ b);
        // The part of the first segment that is the descriptor, copied as it goes by.
        let desc_end = DESC_START + DESC_KEPT as u64;
        if self.first_segment && self.pos < desc_end {
            // `data` covers file offsets `pos..pos + len`; its overlap with the kept bytes.
            let from = DESC_START.max(self.pos);
            let to = desc_end.min(self.pos + data.len() as u64);
            if from < to {
                self.desc[(from - DESC_START) as usize..(to - DESC_START) as usize]
                    .copy_from_slice(&data[(from - self.pos) as usize..(to - self.pos) as usize]);
            }
        }
        self.pos += data.len() as u64;
        // Judged as soon as its first 80 bytes are in, so a foreign file is refused early.
        if self.first_segment && self.descriptor.is_none() && self.pos >= desc_end {
            self.read_descriptor()?;
        }
        Ok(())
    }

    /// After a segment's last data byte.
    fn segment_done(&mut self) -> Result<State, Refusal> {
        self.first_segment = false;
        if self.segments_left > 0 {
            return Ok(State::SegHeader);
        }
        // Checksum byte on a 16-byte boundary, then the digest.
        let end = (self.pos + 1 + 15) & !15;
        if end + DIGEST_LEN as u64 != self.content_length {
            return Err(Refusal::Length);
        }
        Ok(State::Tail { end })
    }

    fn read_descriptor(&mut self) -> Result<(), Refusal> {
        let d = &self.desc;
        if u32::from_le_bytes([d[0], d[1], d[2], d[3]]) != DESC_MAGIC {
            return Err(Refusal::NoAppDescriptor);
        }
        let field = |from: usize| {
            let mut out = [0u8; 32];
            out.copy_from_slice(&d[from..from + 32]);
            out
        };
        self.descriptor = Some(AppDescriptor {
            version: field(16),
            project: field(48),
        });
        Ok(())
    }
}
