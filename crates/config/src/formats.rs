//! Which records may be written before the image mark, and storage that an earlier format left.
//!
//! Until the running image is marked valid, a rollback to the previous image is possible, and that
//! image must find every record that it can read, and none that it cannot (change `m1-ota`, design
//! D7). So, until [`ConfigManager::image_confirmed`](crate::ConfigManager::image_confirmed), only
//! the formats of [`ROLLBACK_SAFE`] are written; any other write waits for the mark or is refused.
use crate::codec::{intact, FIRST_VERSION};
use crate::record::{current_version, RecordKey};

/// A record kind and the version of its envelope.
pub type RecordFormat = (RecordKey, u8);

/// The formats that every image this one may roll back to can read. A new kind or version is not
/// one of them. The energy, MQTT, vehicle, RFID and input token records wait for the mark.
pub const ROLLBACK_SAFE: &[RecordFormat] = &[
    (RecordKey::User, FIRST_VERSION),
    (RecordKey::Installer, FIRST_VERSION),
    (RecordKey::System, FIRST_VERSION),
    (RecordKey::Credentials, FIRST_VERSION),
    (RecordKey::Provisioning, FIRST_VERSION),
];

/// The record kinds every image this one may roll back to knows (`m2-phases-energy-meter`:
/// kinds 1 to 6). Until the mark, the record map gives no other kind an item that it does not
/// already have: no tombstone, and no erase of an absent record (m2-mqtt-client D7 "Keys before
/// the mark", A10). An image from before `m6-github-update` 2.8 cannot tell an item of an unknown
/// kind from damage on a page whose collection a power cut interrupted, and latches read-only on it.
/// The firmware calls `nvs-map`'s `RecordMap::keep_every_kind` once the image is confirmed.
pub const ROLLBACK_KINDS: &[RecordKey] = &[
    RecordKey::User,
    RecordKey::Installer,
    RecordKey::System,
    RecordKey::Credentials,
    RecordKey::Provisioning,
    RecordKey::Energy,
];

const fn knows_every_kind(kinds: &[RecordKey], set: &[RecordFormat]) -> bool {
    let mut i = 0;
    while i < set.len() {
        let mut j = 0;
        while j < kinds.len() && kinds[j] as u8 != set[i].0 as u8 {
            j += 1;
        }
        if j == kinds.len() {
            return false;
        }
        i += 1;
    }
    true
}

// A format the previous image reads is of a kind it knows.
const _: () = assert!(
    knows_every_kind(ROLLBACK_KINDS, ROLLBACK_SAFE),
    "every kind of ROLLBACK_SAFE must be in ROLLBACK_KINDS (m2-mqtt-client D7)"
);

/// Whether `set` holds the format in which this image writes `key`.
pub(crate) const fn holds_current(set: &[RecordFormat], key: RecordKey) -> bool {
    let mut i = 0;
    while i < set.len() {
        if set[i].0 as u8 == key as u8 && set[i].1 == current_version(key) {
            return true;
        }
        i += 1;
    }
    false
}

// The user record carries the Off and the installer record a lower maximum: neither waits for the
// mark. The previous image cannot read a new version of one of them, so adding that version to
// `ROLLBACK_SAFE` is not enough: until the mark, they must be written in the earlier one. 0x80 and
// not `FIRST_VERSION`, which could move with them.
const _: () = assert!(
    current_version(RecordKey::User) == 0x80 && current_version(RecordKey::Installer) == 0x80,
    "write the before-mark rule first (evolve-nvs-config D4)"
);
const _: () = assert!(
    holds_current(ROLLBACK_SAFE, RecordKey::User)
        && holds_current(ROLLBACK_SAFE, RecordKey::Installer),
    "an Off and a lower maximum must be readable by the previous image (evolve-nvs-config D4)"
);

/// Whether this storage was never converted to the format of this image: at least one intact record
/// is of an earlier format, and none is of this one or a later one (evolve-nvs-config D5). The
/// caller then makes the storage read-only, which leaves every record as it is for the previous
/// image. `records` is what was loaded, each with the key it was stored under.
///
/// With both, an earlier record is only unreadable, by the rule of its kind. A damaged record does
/// not count, whatever its version reads.
pub fn storage_not_converted<'a>(records: impl IntoIterator<Item = (RecordKey, &'a [u8])>) -> bool {
    let (mut earlier, mut current) = (false, false);
    for (key, bytes) in records {
        match intact(key, bytes) {
            // Version 0 was never written.
            Err(_) | Ok((0, _)) => {}
            Ok((1..FIRST_VERSION, _)) => earlier = true,
            Ok(_) => current = true,
        }
    }
    earlier && !current
}
