//! Record formats wait for the image mark (change `m1-ota`, design D7, safety review 7 and
//! re-pass S5).
//!
//! Until the running image is marked valid, a rollback to the previous image is possible, and
//! that image must find every record it can read and none it cannot. So, until
//! [`FormatGate::confirm`]:
//! - an existing record is rewritten in the version it was read in (no migration runs);
//! - an absent record (or an unreadable one, which no image reads either) is created only in a
//!   format of [`ROLLBACK_SAFE`]; otherwise its write waits for the mark.
//!
//! Nothing relies on older images ignoring unknown keys or versions: m1-config D4 reads those
//! as unreadable and fails safe.
//!
//! No downgrade below the change `m2-phases-energy-meter` is supported, so [`ROLLBACK_SAFE`]
//! stays as it is: a new record kind or a new version is simply not in it and waits for the
//! mark (design D9). An encoder of each version an image still reads is kept, so an existing
//! record can be rewritten in its own version before the mark.
use crate::manager::status_index;
use crate::record::{RecordKey, USER_VERSION_WITHOUT_LIMIT};

/// A record kind and the version of its envelope.
pub type RecordFormat = (RecordKey, u8);

/// The formats every image this one may roll back to can read. Installer v2 to v4 and the energy
/// record are not listed: they wait for the mark (m2-phases-energy-meter D9), except a
/// single-phase installer record without shedding or solar settings, which is written in v1 until
/// then.
pub const ROLLBACK_SAFE: &[RecordFormat] = &[
    (RecordKey::User, 1),
    (RecordKey::Installer, 1),
    (RecordKey::System, 1),
    (RecordKey::Credentials, 1),
    (RecordKey::Provisioning, 1),
];

/// The record kinds every image this one may roll back to knows (`m2-phases-energy-meter`:
/// kinds 1 to 6). Until the mark, the record map gives no other kind an item that it does not
/// already have: no tombstone, and no erase of an absent record (m2-mqtt-client D7 "Keys before
/// the mark", A10). An older image cannot tell an item of an unknown kind from damage on a
/// page whose collection a power cut interrupted, and latches read-only on it. The firmware
/// calls `nvs-map`'s `RecordMap::keep_every_kind` once [`FormatGate::confirm`] holds.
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

const fn lists(set: &[RecordFormat], key: RecordKey, version: u8) -> bool {
    let mut i = 0;
    while i < set.len() {
        if set[i].0 as u8 == key as u8 && set[i].1 == version {
            return true;
        }
        i += 1;
    }
    false
}

// The user record carries the mode: an Off must reach flash at once (m1-config D6), so the
// manager never defers it (see `ConfigManager`), and a format the previous image cannot read would
// come back as "unreadable" (Off, `user_settings_lost`) after a rollback. So a value without a
// session limit is written in a rollback-safe version, and before the mark the limit is left out
// unless its own version may be written (`ConfigManager`, m2-session-limits D6).
const _: () = assert!(
    lists(ROLLBACK_SAFE, RecordKey::User, USER_VERSION_WITHOUT_LIMIT),
    "a user record without a session limit must be in ROLLBACK_SAFE (m1-ota D7)"
);

/// The D7 rule for one boot: which version a record may be written in now.
#[derive(Clone, Copy, Debug)]
pub struct FormatGate {
    confirmed: bool,
    rollback_safe: &'static [RecordFormat],
    /// Version of each record present and readable, by `status_index`; `None` when absent or
    /// unreadable.
    stored: [Option<u8>; 7],
}

impl FormatGate {
    /// Unconfirmed, with every record absent.
    pub fn new(rollback_safe: &'static [RecordFormat]) -> FormatGate {
        FormatGate {
            confirmed: false,
            rollback_safe,
            stored: [None; 7],
        }
    }

    /// The same state under another rollback-safe set.
    pub fn with_rollback_safe(self, rollback_safe: &'static [RecordFormat]) -> FormatGate {
        FormatGate {
            rollback_safe,
            ..self
        }
    }

    /// The record of `key` is stored, readable, in `version` (read at boot).
    pub fn found(&mut self, key: RecordKey, version: u8) {
        self.stored[status_index(key)] = Some(version);
    }

    /// The record of `key` was erased.
    pub fn erased(&mut self, key: RecordKey) {
        self.stored[status_index(key)] = None;
    }

    /// The running image is marked valid, or cannot be rolled back: every write is free from
    /// now on. Idempotent; never undone until the next boot.
    pub fn confirm(&mut self) {
        self.confirmed = true;
    }

    pub fn is_confirmed(&self) -> bool {
        self.confirmed
    }

    /// The version to write `key` in now, given the version this image writes (`current`);
    /// `None`: the write waits for the mark.
    ///
    /// A write leaves the record in the version returned here, so the answer for the next write
    /// of the same kind is unchanged: the manager needs to report only erases.
    pub fn write_version(&self, key: RecordKey, current: u8) -> Option<u8> {
        if self.confirmed {
            return Some(current);
        }
        match self.stored[status_index(key)] {
            Some(read) => Some(read),
            None => lists(self.rollback_safe, key, current).then_some(current),
        }
    }

    /// Whether `key` may be written in `version` now: after the mark, or in the version the
    /// record was read in or an older one (the image that wrote it reads those), or, absent or
    /// unreadable, in a rollback-safe format. For a kind whose version depends on the value (the
    /// installer record, D9, and the user record).
    pub fn may_write(&self, key: RecordKey, version: u8) -> bool {
        self.confirmed
            || match self.stored[status_index(key)] {
                Some(read) => version <= read,
                None => lists(self.rollback_safe, key, version),
            }
    }
}
