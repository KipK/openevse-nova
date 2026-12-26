//! The bytes of a stored record. What a record holds is in [`crate::schema`].
//!
//! `key u8 | version u8 | fixed part | entries | CRC-32 LE`, the CRC covering everything before it.
//! The fixed part is one postcard value. An entry is `number u8 | length u16 LE | value`, the value
//! being one postcard value of exactly that length; numbers ascend and are never 0.
use heapless::Vec;
use serde::{Deserialize, Serialize};

use crate::crc::crc32;
use crate::error::{DecodeError, FieldError};
use crate::record::RecordKey;

/// Largest record (envelope included); also the buffer size the backend must provide.
pub const MAX_RECORD_LEN: usize = 560;

pub type RecordBytes = Vec<u8, MAX_RECORD_LEN>;

/// The lowest version of this format. A record below it is of an earlier one, which this image
/// recognises and never decodes (evolve-nvs-config D5).
pub(crate) const FIRST_VERSION: u8 = 0x80;

const HEADER_LEN: usize = 2;
const CRC_LEN: usize = 4;
/// The number and the length of an entry.
const ENTRY_HEADER_LEN: usize = 3;

/// A record of the schema: its fixed part, and what goes with it. Implemented by [`entries!`].
pub(crate) trait Stored {
    const KEY: RecordKey;
    const VERSION: u8;
    type Entries: Entries + Default;
}

/// The optional entries of one record kind. Implemented by [`entries!`].
pub(crate) trait Entries {
    /// Take the value of entry `number`; an unknown number is ignored.
    fn read(&mut self, number: u8, value: &[u8]) -> Result<(), DecodeError>;
    /// Write each entry that is not at its default, in the order of the numbers.
    fn write(&self, out: &mut Writer<'_>) -> Result<(), FieldError>;
    /// The bytes that [`Entries::write`] needs.
    fn size(&self) -> Result<usize, FieldError>;
}

/// Declares the optional entries of a record: `number => field: type = default, if dropped "text";`.
/// See the rules in [`crate::schema`].
macro_rules! entries {
    (
        $key:expr, version $version:literal, $record:ty, $entries:ident {
            $(
                $(#[$doc:meta])*
                $number:literal => $field:ident: $type:ty = $default:expr,
                    if dropped $if_dropped:literal;
            )*
        }
    ) => {
        pub(crate) struct $entries {
            $(
                $(#[$doc])*
                #[doc = concat!("\n\nIf an older image drops it: ", $if_dropped)]
                pub $field: $type,
            )*
        }

        impl $entries {
            pub(crate) const NUMBERS: &'static [u8] = &[$($number),*];
        }

        const _: () = assert!(
            $crate::codec::ascend_from_one($entries::NUMBERS),
            "the numbers of the entries must ascend from 1"
        );

        impl Default for $entries {
            fn default() -> Self {
                $entries { $($field: $default),* }
            }
        }

        // Without an entry, some of it is unused.
        #[allow(unused_variables, clippy::match_single_binding)]
        impl $crate::codec::Entries for $entries {
            fn read(&mut self, number: u8, value: &[u8]) -> Result<(), $crate::error::DecodeError> {
                match number {
                    $($number => self.$field = $crate::codec::entry_value(value)?,)*
                    _ => {}
                }
                Ok(())
            }

            fn write(
                &self,
                out: &mut $crate::codec::Writer<'_>,
            ) -> Result<(), $crate::error::FieldError> {
                $(if self.$field != $default {
                    out.entry($number, &self.$field)?;
                })*
                Ok(())
            }

            fn size(&self) -> Result<usize, $crate::error::FieldError> {
                Ok(0 $(+ if self.$field != $default {
                    $crate::codec::entry_size(&self.$field)?
                } else {
                    0
                })*)
            }
        }

        impl $crate::codec::Stored for $record {
            const KEY: $crate::record::RecordKey = $key;
            const VERSION: u8 = $version;
            type Entries = $entries;
        }
    };
}
pub(crate) use entries;

pub(crate) const fn ascend_from_one(numbers: &[u8]) -> bool {
    let mut last = 0;
    let mut i = 0;
    while i < numbers.len() {
        if numbers[i] <= last {
            return false;
        }
        last = numbers[i];
        i += 1;
    }
    true
}

// ---- reading ----

/// The record stored under the key of `R`. Total over arbitrary bytes. The values are not
/// validated here.
pub(crate) fn decode<'a, R: Stored + Deserialize<'a>>(
    bytes: &'a [u8],
) -> Result<(R, R::Entries), DecodeError> {
    let body = open(R::KEY, R::VERSION, bytes)?;
    let (fixed, rest) = postcard::take_from_bytes(body).map_err(|_| DecodeError::Payload)?;
    let mut entries = R::Entries::default();
    read_entries(rest, &mut entries)?;
    Ok((fixed, entries))
}

/// The fixed part and the entries of an intact record of `version`.
fn open(key: RecordKey, version: u8, bytes: &[u8]) -> Result<&[u8], DecodeError> {
    match intact(key, bytes)? {
        (v, body) if v == version => Ok(body),
        (v, _) if v > version => Err(DecodeError::NewerVersion(v)),
        (v, _) => Err(DecodeError::EarlierVersion(v)),
    }
}

/// The version of the record stored under `key`, and what follows it. An intact record has a
/// correct length, CRC and key; its content is not looked at.
pub(crate) fn intact(key: RecordKey, bytes: &[u8]) -> Result<(u8, &[u8]), DecodeError> {
    if bytes.len() < HEADER_LEN + CRC_LEN {
        return Err(DecodeError::TooShort);
    }
    if bytes.len() > MAX_RECORD_LEN {
        return Err(DecodeError::TooLong);
    }
    let (body, crc_bytes) = bytes.split_at(bytes.len() - CRC_LEN);
    let stored = crc_bytes
        .try_into()
        .map(u32::from_le_bytes)
        .map_err(|_| DecodeError::TooShort)?;
    if crc32(body) != stored {
        return Err(DecodeError::BadCrc);
    }
    let [stored_key, version, rest @ ..] = body else {
        return Err(DecodeError::TooShort);
    };
    if *stored_key != key as u8 {
        return Err(DecodeError::WrongKey);
    }
    Ok((*version, rest))
}

/// A number out of order, a length past the end or bytes left over make the record unreadable.
fn read_entries(mut bytes: &[u8], known: &mut dyn Entries) -> Result<(), DecodeError> {
    let mut last = 0;
    while let [number, low, high, rest @ ..] = bytes {
        let len = usize::from(u16::from_le_bytes([*low, *high]));
        let (value, rest) = rest.split_at_checked(len).ok_or(DecodeError::Payload)?;
        if *number <= last {
            return Err(DecodeError::Payload);
        }
        known.read(*number, value)?;
        last = *number;
        bytes = rest;
    }
    if bytes.is_empty() {
        Ok(())
    } else {
        Err(DecodeError::Payload)
    }
}

// `allow(dead_code)`, here and below: no record has an entry yet. To remove with the first one.
#[allow(dead_code)]
pub(crate) fn entry_value<'a, T: Deserialize<'a>>(bytes: &'a [u8]) -> Result<T, DecodeError> {
    match postcard::take_from_bytes(bytes) {
        Ok((value, [])) => Ok(value),
        _ => Err(DecodeError::Payload),
    }
}

// ---- writing ----

/// The bytes to store. The caller has validated the values.
pub(crate) fn encode<R: Stored + Serialize>(
    fixed: &R,
    entries: &R::Entries,
) -> Result<RecordBytes, FieldError> {
    let mut out = RecordBytes::new();
    // Cannot fail: exactly its capacity.
    out.resize(MAX_RECORD_LEN, 0).map_err(|()| too_long())?;
    let [key, version, room @ ..] = &mut out[..] else {
        return Err(too_long());
    };
    *key = R::KEY as u8;
    *version = R::VERSION;
    let used = postcard::to_slice(fixed, room)
        .map_err(|_| too_long())?
        .len();
    let mut writer = Writer {
        room,
        used,
        // An Off is in the fixed part of the user record: no option may keep it from being written.
        leave_out: matches!(R::KEY, RecordKey::User),
    };
    entries.write(&mut writer)?;
    let used = writer.used;
    seal(&mut out, HEADER_LEN + used)?;
    Ok(out)
}

/// End the record at `len` and add its CRC.
fn seal(out: &mut RecordBytes, len: usize) -> Result<(), FieldError> {
    out.truncate(len);
    let crc = crc32(out);
    out.extend_from_slice(&crc.to_le_bytes())
        .map_err(|()| too_long())
}

/// The length [`encode`] needs, above [`MAX_RECORD_LEN`] or not.
pub(crate) fn size<R: Stored + Serialize>(
    fixed: &R,
    entries: &R::Entries,
) -> Result<usize, FieldError> {
    Ok(HEADER_LEN + value_size(fixed)? + entries.size()? + CRC_LEN)
}

fn value_size<T: Serialize>(value: &T) -> Result<usize, FieldError> {
    // Cannot fail for a value of the schema: counting bytes needs no buffer.
    postcard::experimental::serialized_size(value)
        .map_err(|_| FieldError::format("record", "cannot be serialised"))
}

#[allow(dead_code)]
pub(crate) fn entry_size<T: Serialize>(value: &T) -> Result<usize, FieldError> {
    Ok(ENTRY_HEADER_LEN + value_size(value)?)
}

/// Where the entries of a record are written, after its fixed part.
#[allow(dead_code)]
pub(crate) struct Writer<'a> {
    room: &'a mut [u8],
    used: usize,
    /// Leave out an entry that cannot be encoded, instead of refusing the record.
    leave_out: bool,
}

#[allow(dead_code)]
impl Writer<'_> {
    pub(crate) fn entry<T: Serialize>(&mut self, number: u8, value: &T) -> Result<(), FieldError> {
        // The CRC comes after the entries.
        let end = self.room.len().saturating_sub(CRC_LEN);
        let free = self.room.get_mut(self.used..end);
        match free.and_then(|free| put_entry(free, number, value)) {
            Some(len) => self.used += len,
            None if self.leave_out => {}
            None => return Err(too_long()),
        }
        Ok(())
    }
}

/// The bytes written; `None` when the value cannot be serialised or does not fit.
#[allow(dead_code)]
fn put_entry<T: Serialize>(free: &mut [u8], number: u8, value: &T) -> Option<usize> {
    let (header, free) = free.split_at_mut_checked(ENTRY_HEADER_LEN)?;
    let len = postcard::to_slice(value, free).ok()?.len();
    let [low, high] = u16::try_from(len).ok()?.to_le_bytes();
    header.copy_from_slice(&[number, low, high]);
    Some(ENTRY_HEADER_LEN + len)
}

fn too_long() -> FieldError {
    FieldError::format("record", "does not fit in 560 bytes")
}
