//! The access settings and the badges (change `m4-rfid`, design D5): one fixed list of
//! [`BADGE_SLOTS`] places. A badge keeps its place, so that a removal moves no other.
//!
//! A number is compared by its exact length and bytes, never as an integer. `Debug` shows no number
//! and no name.
use core::fmt;

use evse_core::charger::{BadgeTap, RfidInput, RfidPolicy, BADGE_SLOTS};
use heapless::String;

use crate::error::FieldError;
use crate::validate::{validate_badge_name, validate_badge_number};

/// Longest badge number, in bytes (ISO 14443-3 triple size).
pub const BADGE_NUMBER_MAX: usize = 10;
/// Longest badge name, in UTF-8 bytes.
pub const BADGE_NAME_MAX: usize = 20;
/// Places of the list.
pub const BADGES: usize = BADGE_SLOTS as usize;

/// One place of the list; both lengths are 0 in an empty one. Built only from a valid number and
/// name.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Badge {
    pub(crate) number_len: u8,
    pub(crate) name_len: u8,
    pub(crate) number: [u8; BADGE_NUMBER_MAX],
    pub(crate) name: [u8; BADGE_NAME_MAX],
}

impl Badge {
    pub(crate) const EMPTY: Badge = Badge {
        number_len: 0,
        name_len: 0,
        number: [0; BADGE_NUMBER_MAX],
        name: [0; BADGE_NAME_MAX],
    };

    pub(crate) fn new(number: &[u8], name: &str) -> Result<Badge, FieldError> {
        validate_badge_number(number)?;
        validate_badge_name(name)?;
        let mut badge = Badge {
            // The lengths were just checked.
            number_len: number.len() as u8,
            name_len: name.len() as u8,
            ..Badge::EMPTY
        };
        for (to, from) in badge.number.iter_mut().zip(number) {
            *to = *from;
        }
        for (to, from) in badge.name.iter_mut().zip(name.bytes()) {
            *to = from;
        }
        Ok(badge)
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.number_len == 0
    }

    pub(crate) fn number(&self) -> &[u8] {
        self.number
            .get(..usize::from(self.number_len))
            .unwrap_or_default()
    }

    pub(crate) fn name(&self) -> &str {
        let bytes = self.name.get(..usize::from(self.name_len));
        // Cannot fail: copied from a `str`.
        core::str::from_utf8(bytes.unwrap_or_default()).unwrap_or_default()
    }
}

/// The stored access settings. The default, both off and no badge, is also what an absent record
/// gives. Changed only by a [`ConfigManager`](crate::ConfigManager) job.
#[derive(Clone, PartialEq, Eq)]
pub struct RfidSettings {
    pub(crate) required: bool,
    pub(crate) remote_start: bool,
    pub(crate) badges: [Badge; BADGES],
}

impl Default for RfidSettings {
    fn default() -> RfidSettings {
        RfidSettings {
            required: false,
            remote_start: false,
            badges: [Badge::EMPTY; BADGES],
        }
    }
}

impl RfidSettings {
    /// A badge is needed to charge.
    pub fn required(&self) -> bool {
        self.required
    }

    /// A remote Resume may stand for a badge.
    pub fn remote_start(&self) -> bool {
        self.remote_start
    }

    /// The place of the badge with exactly this number.
    pub fn slot_of(&self, number: &[u8]) -> Option<u8> {
        (0..BADGE_SLOTS)
            .zip(&self.badges)
            .find(|(_, b)| !b.is_empty() && b.number() == number)
            .map(|(slot, _)| slot)
    }

    /// The badges as place and name, in the order of the places.
    pub fn badges(&self) -> impl Iterator<Item = (u8, &str)> {
        (0..BADGE_SLOTS)
            .zip(&self.badges)
            .filter(|(_, b)| !b.is_empty())
            .map(|(slot, b)| (slot, b.name()))
    }

    /// The place a new badge called `name` would take, `number` being unknown until it is
    /// presented.
    pub(crate) fn place_for(&self, name: &str, number: Option<&[u8]>) -> Result<usize, RfidError> {
        if self.slot_named(name).is_some() {
            return Err(RfidError::NameTaken);
        }
        if number.is_some_and(|n| self.slot_of(n).is_some()) {
            return Err(RfidError::Known);
        }
        let free = self.badges.iter().position(Badge::is_empty);
        free.ok_or(RfidError::Full)
    }

    /// A list built by the rules of the changes, for `tools/nova-nvs`: the firmware changes the
    /// stored one only through the [`ConfigManager`](crate::ConfigManager).
    pub fn with_badges(
        required: bool,
        remote_start: bool,
        badges: &[(&str, &[u8])],
    ) -> Result<RfidSettings, RfidError> {
        let mut settings = RfidSettings::default();
        for &(name, number) in badges {
            let badge = Badge::new(number, name).map_err(RfidError::Invalid)?;
            settings = RfidJob::Add(badge).apply(&settings, false)?.0;
        }
        let flags = RfidJob::Flags {
            required,
            remote_start,
        };
        Ok(flags.apply(&settings, false)?.0)
    }

    pub(crate) fn slot_named(&self, name: &str) -> Option<usize> {
        self.badges
            .iter()
            .position(|b| !b.is_empty() && b.name() == name)
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.badges.iter().all(Badge::is_empty)
    }
}

impl fmt::Debug for RfidSettings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RfidSettings")
            .field("required", &self.required)
            .field("remote_start", &self.remote_start)
            .field("badges", &self.badges().count())
            .finish()
    }
}

/// What core 0 shares with the control turn about the badges (design D7). The firmware keeps one
/// behind a lock, and each method is one hold of it.
#[derive(Clone, Copy, Debug)]
pub struct RfidShare(RfidInput);

impl RfidShare {
    /// Before the record is read: access required, no reader.
    pub const CLOSED: RfidShare = RfidShare(RfidInput {
        policy: RfidPolicy {
            required_rev: 0,
            remote_start_rev: 0,
            record_ok: false,
            required: true,
            remote_start: false,
        },
        polled_at_ms: None,
        revoked: 0,
        tap: None,
    });

    /// The policy in force, at boot and after a successful store only, with the places that store
    /// emptied: they add up until taken. A waiting tap of one starts nothing, since the place may
    /// hold another badge.
    pub fn publish(&mut self, policy: RfidPolicy, revoked: u16) {
        self.0.policy = policy;
        self.0.revoked |= revoked;
        let emptied = |tap: &BadgeTap| revoked.checked_shr(tap.slot.into()).unwrap_or(0) & 1 == 1;
        if self.0.tap.as_ref().is_some_and(emptied) {
            self.tap_only_stops();
        }
    }

    /// When the reader last completed a poll; `None`: none since boot.
    pub fn polled_at_ms(&self) -> Option<u64> {
        self.0.polled_at_ms
    }

    /// The reader completed a poll.
    pub fn polled(&mut self, at_ms: u64) {
        self.0.polled_at_ms = Some(at_ms);
    }

    /// A known badge was presented. The latest one wins.
    pub fn tap(&mut self, slot: u8, at_ms: u64) {
        self.0.tap = Some(BadgeTap { slot, at_ms });
    }

    /// A scan for a new badge starts: a tap not taken yet starts nothing.
    pub fn scan_started(&mut self) {
        self.tap_only_stops();
    }

    /// The waiting tap becomes too old for a start. It stays, since a stop is never lost and a stop
    /// has no age limit. The link is not up yet in the first second after boot, when 0 is recent.
    fn tap_only_stops(&mut self) {
        if let Some(tap) = &mut self.0.tap {
            tap.at_ms = 0;
        }
    }

    /// What the control turn gives the charger. The revoked places and the tap are given once.
    pub fn take(&mut self) -> RfidInput {
        let taken = self.0;
        self.0.revoked = 0;
        self.0.tap = None;
        taken
    }
}

/// Why a change of the access settings was refused. Nothing was queued.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RfidError {
    /// A factory reset is running.
    Resetting,
    /// As for the installer limits: the API already requires an installer session.
    NotClaimed,
    /// Every change waits for the image mark: 409 `image_not_confirmed`.
    ImageNotConfirmed,
    /// A change is queued or being stored.
    Busy,
    /// The record is unreadable: only both options off is accepted, which clears it.
    Damaged,
    Invalid(FieldError),
    NameTaken,
    /// The number is in the list.
    Known,
    /// Every place is taken.
    Full,
    /// Requiring a badge needs one.
    NoBadge,
    /// The last badge stays while one is required.
    LastBadge,
    UnknownName,
}

/// A change waiting to be stored: the record is built when its store starts.
#[derive(Clone)]
pub(crate) enum RfidJob {
    Add(Badge),
    /// By name.
    Remove(String<BADGE_NAME_MAX>),
    Flags {
        required: bool,
        remote_start: bool,
    },
}

impl RfidJob {
    /// The settings with this change, and the places revoked by it, one bit each. The one place of
    /// the rules: staging, the write and its completion all use it. `damaged`: the stored record is
    /// unreadable.
    pub(crate) fn apply(
        &self,
        current: &RfidSettings,
        damaged: bool,
    ) -> Result<(RfidSettings, u16), RfidError> {
        let clears = matches!(
            self,
            RfidJob::Flags {
                required: false,
                remote_start: false,
            }
        );
        if damaged && !clears {
            return Err(RfidError::Damaged);
        }
        let mut next = current.clone();
        let mut revoked = 0;
        match self {
            &RfidJob::Add(badge) => {
                let place = next.place_for(badge.name(), Some(badge.number()))?;
                if let Some(free) = next.badges.get_mut(place) {
                    *free = badge;
                }
            }
            RfidJob::Remove(name) => {
                let slot = next.slot_named(name).ok_or(RfidError::UnknownName)?;
                if let Some(badge) = next.badges.get_mut(slot) {
                    *badge = Badge::EMPTY;
                    revoked = 1 << slot;
                }
                if next.required && next.is_empty() {
                    return Err(RfidError::LastBadge);
                }
            }
            &RfidJob::Flags {
                required,
                remote_start,
            } => {
                if required && next.is_empty() {
                    return Err(RfidError::NoBadge);
                }
                next.required = required;
                // Free access has no remote start.
                next.remote_start = remote_start && required;
            }
        }
        Ok((next, revoked))
    }
}

/// No name, no number.
impl fmt::Debug for RfidJob {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RfidJob::Add(_) => f.write_str("Add"),
            RfidJob::Remove(_) => f.write_str("Remove"),
            RfidJob::Flags {
                required,
                remote_start,
            } => f
                .debug_struct("Flags")
                .field("required", required)
                .field("remote_start", remote_start)
                .finish(),
        }
    }
}
