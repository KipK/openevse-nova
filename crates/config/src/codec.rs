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
use crate::schema::{WithHttpInputs, HTTP_INPUTS_VERSION};

/// Largest record (envelope included); also the buffer size the backend must provide. Never raised
/// once a version is published (`nvs-map`, "Kinds of a later image").
pub const MAX_RECORD_LEN: usize = 560;

/// The largest record of `key` that is written, envelope included. A page of the record map holds
/// the newest record of every kind at its largest (evolve-nvs-config D7): `nvs-map` proves it.
pub const fn max_record_len(key: RecordKey) -> usize {
    match key {
        RecordKey::System | RecordKey::Mqtt | RecordKey::Vehicle | RecordKey::Rfid => {
            MAX_RECORD_LEN
        }
        RecordKey::User => 384,
        RecordKey::InputToken => 64,
        RecordKey::Installer
        | RecordKey::Credentials
        | RecordKey::Provisioning
        | RecordKey::Energy => 128,
    }
}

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
        $key:expr, version $version:expr, $record:ty, $entries:ident {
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

        // Without an entry, some of it is unused. An entry is compared with its default, which may
        // be `None`.
        #[allow(unused_variables, clippy::match_single_binding, clippy::partialeq_to_none)]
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
    parts(open(R::KEY, R::VERSION, bytes)?)
}

/// [`decode`] for a record of [`WithHttpInputs`]: the middle value is its HTTP inputs, none in a
/// record of the first version.
pub(crate) fn decode_with_http_inputs<'a, R: Stored + Deserialize<'a>>(
    bytes: &'a [u8],
) -> Result<(R, u8, R::Entries), DecodeError> {
    if let (FIRST_VERSION, body) = intact(R::KEY, bytes)? {
        let (fixed, entries) = parts(body)?;
        return Ok((fixed, 0, entries));
    }
    let (fixed, entries) = parts(open(R::KEY, HTTP_INPUTS_VERSION, bytes)?)?;
    let WithHttpInputs {
        record,
        http_inputs,
    } = fixed;
    Ok((record, http_inputs, entries))
}

/// The fixed part and the entries of the body of a record.
pub(crate) fn parts<'a, T: Deserialize<'a>, E: Entries + Default>(
    body: &'a [u8],
) -> Result<(T, E), DecodeError> {
    let (fixed, rest) = postcard::take_from_bytes(body).map_err(|_| DecodeError::Payload)?;
    let mut entries = E::default();
    read_entries(rest, &mut entries)?;
    Ok((fixed, entries))
}

/// What follows the version of an intact record of `version`.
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
    encode_as::<R, R>(R::VERSION, fixed, entries)
}

/// [`encode`] for a record of [`WithHttpInputs`]: of the first version without HTTP inputs, so that
/// a record that was full still fits.
pub(crate) fn encode_with_http_inputs<R: Stored + Serialize>(
    record: &R,
    http_inputs: u8,
    entries: &R::Entries,
) -> Result<RecordBytes, FieldError> {
    if http_inputs == 0 {
        return encode_as::<R, R>(FIRST_VERSION, record, entries);
    }
    let fixed = WithHttpInputs {
        record,
        http_inputs,
    };
    encode_as::<R, _>(HTTP_INPUTS_VERSION, &fixed, entries)
}

/// The record of the kind of `R`, in `version`, whose fixed part is `fixed`.
pub(crate) fn encode_as<R: Stored, T: Serialize>(
    version: u8,
    fixed: &T,
    entries: &R::Entries,
) -> Result<RecordBytes, FieldError> {
    let mut out = RecordBytes::new();
    // Cannot fail: under its capacity. The CRC comes after.
    out.resize(max_record_len(R::KEY) - CRC_LEN, 0)
        .map_err(|_| too_long())?;
    let [key, stored_version, room @ ..] = &mut out[..] else {
        return Err(too_long());
    };
    *key = R::KEY as u8;
    *stored_version = version;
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

/// [`encode`] for the user record, which carries the Off: whatever is wrong with an option, the fixed
/// part is stored. `validated` is the verdict on the whole value, `readable` what a start makes of a
/// record. A value refused only with its options is stored without any of them.
pub(crate) fn encode_despite_entries<R: Stored + Serialize>(
    fixed: &R,
    entries: &R::Entries,
    validated: Result<(), FieldError>,
    readable: fn(&[u8]) -> bool,
) -> Result<RecordBytes, FieldError> {
    let Err(refused) = validated else {
        return encode(fixed, entries);
    };
    let bytes = encode(fixed, &R::Entries::default())?;
    if readable(&bytes) {
        Ok(bytes)
    } else {
        Err(refused)
    }
}

/// End the record at `len` and add its CRC.
fn seal(out: &mut RecordBytes, len: usize) -> Result<(), FieldError> {
    out.truncate(len);
    let crc = crc32(out);
    out.extend_from_slice(&crc.to_le_bytes())
        .map_err(|_| too_long())
}

/// The length [`encode_with_http_inputs`] needs, above [`max_record_len`] or not.
pub(crate) fn size_with_http_inputs<R: Stored + Serialize>(
    record: &R,
    http_inputs: u8,
    entries: &R::Entries,
) -> Result<usize, FieldError> {
    let http_inputs_len = usize::from(http_inputs != 0);
    Ok(size_of(record, entries)? + http_inputs_len)
}

/// The length [`encode_as`] needs for this fixed part and these entries.
pub(crate) fn size_of<T: Serialize>(fixed: &T, entries: &dyn Entries) -> Result<usize, FieldError> {
    Ok(HEADER_LEN + value_size(fixed)? + entries.size()? + CRC_LEN)
}

fn value_size<T: Serialize>(value: &T) -> Result<usize, FieldError> {
    // Cannot fail for a value of the schema: counting bytes needs no buffer.
    postcard::experimental::serialized_size(value)
        .map_err(|_| FieldError::format("record", "cannot be serialised"))
}

pub(crate) fn entry_size<T: Serialize>(value: &T) -> Result<usize, FieldError> {
    Ok(ENTRY_HEADER_LEN + value_size(value)?)
}

/// Where the entries of a record are written, after its fixed part.
pub(crate) struct Writer<'a> {
    room: &'a mut [u8],
    used: usize,
    /// Leave out an entry that cannot be encoded, instead of refusing the record.
    leave_out: bool,
}

impl Writer<'_> {
    pub(crate) fn entry<T: Serialize>(&mut self, number: u8, value: &T) -> Result<(), FieldError> {
        let free = self.room.get_mut(self.used..);
        match free.and_then(|free| put_entry(free, number, value)) {
            Some(len) => self.used += len,
            None if self.leave_out => {}
            None => return Err(too_long()),
        }
        Ok(())
    }
}

/// The bytes written; `None` when the value cannot be serialised or does not fit.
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

#[cfg(test)]
mod tests {
    use super::*;

    /// One record as two images know it: the later one has added entry 2.
    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    struct Older {
        limit_ma: u32,
    }

    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    struct Newer {
        limit_ma: u32,
    }

    entries! { RecordKey::User, version 0x80, Older, OlderEntries {
        /// Battery charge, %.
        1 => charge_limit_pct: u8 = 100, if dropped "no limit";
    } }

    entries! { RecordKey::User, version 0x80, Newer, NewerEntries {
        /// Battery charge, %.
        1 => charge_limit_pct: u8 = 100, if dropped "no limit";
        2 => keep_warm: bool = false, if dropped "the battery is not kept warm";
    } }

    const OLDER: Older = Older { limit_ma: 16_000 };
    const NEWER: Newer = Newer { limit_ma: 16_000 };
    /// 16,000 mA in postcard.
    const FIXED: [u8; 2] = [0x80, 0x7D];

    /// A user record with these entries, written without [`encode`].
    fn record(entries: &[u8]) -> RecordBytes {
        let mut out = RecordBytes::new();
        out.extend_from_slice(&[1, 0x80]).unwrap();
        out.extend_from_slice(&FIXED).unwrap();
        out.extend_from_slice(entries).unwrap();
        let len = out.len();
        seal(&mut out, len).unwrap();
        out
    }

    fn newer_entries(charge_limit_pct: u8, keep_warm: bool) -> NewerEntries {
        NewerEntries {
            charge_limit_pct,
            keep_warm,
        }
    }

    #[test]
    fn entries_are_written_in_order_and_read_back() {
        let bytes = encode(&NEWER, &newer_entries(80, true)).unwrap();
        assert_eq!(bytes, record(&[1, 1, 0, 80, 2, 1, 0, 1]));
        let (fixed, entries) = decode::<Newer>(&bytes).unwrap();
        assert_eq!(fixed, NEWER);
        assert_eq!((entries.charge_limit_pct, entries.keep_warm), (80, true));
    }

    #[test]
    fn a_default_is_not_written_and_an_absent_entry_reads_as_it() {
        let bytes = encode(&NEWER, &NewerEntries::default()).unwrap();
        assert_eq!(bytes, record(&[]));
        let (_, entries) = decode::<Newer>(&bytes).unwrap();
        assert_eq!((entries.charge_limit_pct, entries.keep_warm), (100, false));
        // One at its default, the other not.
        let bytes = encode(&NEWER, &newer_entries(100, true)).unwrap();
        assert_eq!(bytes, record(&[2, 1, 0, 1]));
    }

    /// Spec "Edit after a rollback": the older image keeps what it knows and drops the rest.
    #[test]
    fn an_unknown_entry_is_skipped_and_dropped_by_the_next_write() {
        let newer = encode(&NEWER, &newer_entries(80, true)).unwrap();
        let (fixed, entries) = decode::<Older>(&newer).unwrap();
        assert_eq!((&fixed, entries.charge_limit_pct), (&OLDER, 80));
        let older = encode(&fixed, &entries).unwrap();
        assert_eq!(older, record(&[1, 1, 0, 80]));
        let (_, entries) = decode::<Newer>(&older).unwrap();
        assert_eq!((entries.charge_limit_pct, entries.keep_warm), (80, false));
    }

    #[test]
    fn malformed_or_invalid_entries_make_the_record_unreadable() {
        let cases: [(&str, &[u8]); 11] = [
            ("number 0", &[0, 1, 0, 80]),
            ("repeated", &[1, 1, 0, 80, 1, 1, 0, 80]),
            ("out of order", &[2, 1, 0, 1, 1, 1, 0, 80]),
            ("unknown one repeated", &[9, 0, 0, 9, 0, 0]),
            ("no length", &[1]),
            ("half a length", &[1, 1]),
            ("length past the end", &[1, 2, 0, 80]),
            ("length shorter than the value", &[2, 0, 0]),
            ("length longer than the value", &[2, 2, 0, 1, 1]),
            ("bytes left over", &[1, 1, 0, 80, 0]),
            ("not a boolean", &[2, 1, 0, 2]),
        ];
        for (name, entries) in cases {
            assert_eq!(
                decode::<Newer>(&record(entries)).err(),
                Some(DecodeError::Payload),
                "{name}"
            );
        }
    }

    #[test]
    fn the_size_counts_the_entries() {
        for entries in [
            NewerEntries::default(),
            newer_entries(80, false),
            newer_entries(80, true),
        ] {
            for http_inputs in [0, 1, 0xFF] {
                let bytes = encode_with_http_inputs(&NEWER, http_inputs, &entries).unwrap();
                assert_eq!(
                    size_with_http_inputs(&NEWER, http_inputs, &entries),
                    Ok(bytes.len())
                );
            }
        }
        // Also above the largest record.
        let big = BigEntries {
            text: filled(),
            ..BigEntries::default()
        };
        // Header, fixed part, entry (number, length, a 2-byte count, 600 bytes), CRC.
        assert_eq!(
            size_with_http_inputs(&Big { limit_ma: 1 }, 0, &big),
            Ok(2 + 1 + 3 + 602 + 4)
        );
    }

    type Text = Vec<u8, 600>;

    fn filled() -> Text {
        let mut text = Text::new();
        text.resize(600, 7).unwrap();
        text
    }

    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    struct BigUser {
        limit_ma: u32,
    }

    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    struct Big {
        limit_ma: u32,
    }

    entries! { RecordKey::User, version 0x80, BigUser, BigUserEntries {
        1 => before: u8 = 0, if dropped "nothing";
        2 => text: Text = Text::new(), if dropped "nothing";
        3 => after: u8 = 0, if dropped "nothing";
    } }

    entries! { RecordKey::System, version 0x80, Big, BigEntries {
        1 => before: u8 = 0, if dropped "nothing";
        2 => text: Text = Text::new(), if dropped "nothing";
    } }

    /// I4: the Off is in the fixed part of the user record, so an entry never keeps it from being written.
    #[test]
    fn an_entry_that_cannot_be_encoded_is_left_out_of_a_user_record_only() {
        let entries = BigUserEntries {
            before: 1,
            text: filled(),
            after: 3,
        };
        let bytes = encode(&BigUser { limit_ma: 16_000 }, &entries).unwrap();
        assert_eq!(bytes, record(&[1, 1, 0, 1, 3, 1, 0, 3]));
        let entries = BigEntries {
            before: 1,
            text: filled(),
        };
        assert!(encode(&Big { limit_ma: 16_000 }, &entries).is_err());
    }

    #[derive(Serialize, Deserialize)]
    struct Switch {
        off: bool,
        limit_ma: u32,
    }

    entries! { RecordKey::User, version FIRST_VERSION, Switch, SwitchEntries {
        1 => charge_limit_pct: u8 = 100, if dropped "no limit";
        2 => keep_warm: bool = false, if dropped "the battery is not kept warm";
    } }

    /// The author of entry 1 put its range with the others of the record, as `validate.rs` does.
    fn validate_switch(s: &Switch, e: &SwitchEntries) -> Result<(), FieldError> {
        if s.limit_ma < 6_000 {
            return Err(FieldError::range("limit_ma", 6_000, 80_000));
        }
        if e.charge_limit_pct > 100 {
            return Err(FieldError::range("charge_limit_pct", 0, 100));
        }
        Ok(())
    }

    /// I4: an option out of range never keeps an Off from being written.
    #[test]
    fn an_off_is_stored_beside_an_option_out_of_range() {
        let readable = |bytes: &[u8]| {
            decode::<Switch>(bytes).is_ok_and(|(s, e)| validate_switch(&s, &e).is_ok())
        };
        let store = |limit_ma, charge_limit_pct| {
            let off = Switch {
                off: true,
                limit_ma,
            };
            let entries = SwitchEntries {
                charge_limit_pct,
                keep_warm: true,
            };
            let validated = validate_switch(&off, &entries);
            encode_despite_entries(&off, &entries, validated, readable)
        };
        for (pct, kept) in [(80, (80, true)), (101, (100, false))] {
            let bytes = store(16_000, pct).unwrap();
            assert!(readable(&bytes), "{pct}");
            let (s, e) = decode::<Switch>(&bytes).unwrap();
            assert_eq!((s.off, s.limit_ma), (true, 16_000), "{pct}");
            assert_eq!((e.charge_limit_pct, e.keep_warm), kept, "{pct}");
        }
        // The fixed part itself is refused, with the first error.
        for pct in [80, 101] {
            let refused = FieldError::range("limit_ma", 6_000, 80_000);
            assert_eq!(store(5_999, pct), Err(refused), "{pct}");
        }
    }

    /// The last byte of room can be used, and no byte of the CRC is ever taken.
    #[test]
    fn an_entry_fits_up_to_the_last_byte() {
        // Header 2, fixed part 1, entry header 3, count 2, CRC 4.
        let room = MAX_RECORD_LEN - 12;
        for (len, fits) in [(room, true), (room + 1, false)] {
            let mut text = Text::new();
            text.resize(len, 7).unwrap();
            let entries = BigEntries { before: 0, text };
            let bytes = encode(&Big { limit_ma: 1 }, &entries);
            assert_eq!(bytes.is_ok(), fits, "{len}");
            if let Ok(bytes) = bytes {
                assert_eq!(bytes.len(), MAX_RECORD_LEN);
                let (_, back) = decode::<Big>(&bytes).unwrap();
                assert_eq!(back.text, entries.text);
            }
        }
    }

    #[test]
    fn entry_numbers_ascend_from_one() {
        for (numbers, ok) in [
            (&[][..], true),
            (&[1, 2, 7], true),
            (&[3], true),
            (&[0], false),
            (&[0, 1], false),
            (&[1, 1], false),
            (&[2, 1], false),
        ] {
            assert_eq!(ascend_from_one(numbers), ok, "{numbers:?}");
        }
        assert_eq!(NewerEntries::NUMBERS, [1, 2]);
    }
}
