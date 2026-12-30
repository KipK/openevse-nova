//! Revision numbers of the installer resources (`m1-web-ui` A10, design D17). The documents of
//! `GET installer/limits`, `.../system`, `.../shedding` and `.../solar` must never go on the open event stream, so
//! the state carries only a counter per document: it moves whenever the document changes, and an
//! installer client that holds the document re-reads it.
//!
//! **One owner.** The documents change on two cores (`apply_pending` on core 1, `saved` in the
//! `config` task), so no task can bump a counter at the change. Instead one [`RevisionObserver`]
//! per resource lives on core 0 and is fed the digest of the current document by every
//! `state_context()` and every `GET` of that document; nothing else bumps it. Because the GET
//! handlers feed it too, a document read during a short excursion (A, then B read by the UI,
//! then A again) still counts the change back.
//!
//! **No hash under a lock.** The digest functions take the document by reference and lock
//! nothing. The glue copies the document out of its critical section (the config lock, then the
//! applier's, in that order) and hashes the copy after the lock is released, so a lock is held
//! for a copy and never for a hash.
//!
//! The digest is 64-bit FNV-1a over a length-delimited encoding of the fields. A collision would
//! hold one change back until the next one; it can never show a change that did not happen.

use config::SystemConfig;
use evse_core::schedule::{Schedule, Summer, Zone};
use evse_core::shedding::{Fallback, Settings as Shedding};
use evse_core::solar::{Battery, Reference, Settings as Solar};
use evse_core::status_led;

use crate::installer::LimitsView;

/// FNV-1a, 64 bits. Not a security primitive: it only tells two documents apart.
#[derive(Debug, Clone, Copy)]
pub struct Digest(u64);

impl Digest {
    pub const fn new() -> Digest {
        Digest(0xcbf2_9ce4_8422_2325)
    }

    /// The digest of `bytes` alone.
    pub fn of(bytes: &[u8]) -> u64 {
        let mut d = Digest::new();
        d.write(bytes);
        d.finish()
    }

    pub fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 = (self.0 ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3);
        }
    }

    pub fn write_u32(&mut self, value: u32) {
        self.write(&value.to_be_bytes());
    }

    pub fn write_bool(&mut self, value: bool) {
        self.write(&[u8::from(value)]);
    }

    /// A length-prefixed string, so that `("ab", "c")` and `("a", "bc")` differ.
    pub fn write_str(&mut self, value: &str) {
        self.write_u32(u32::try_from(value.len()).unwrap_or(u32::MAX));
        self.write(value.as_bytes());
    }

    pub const fn finish(self) -> u64 {
        self.0
    }
}

impl Default for Digest {
    fn default() -> Self {
        Digest::new()
    }
}

/// The digest of the `installer/limits` document.
pub fn limits_digest(view: &LimitsView) -> u64 {
    let mut d = Digest::new();
    d.write_bool(view.max_current_ma.is_some());
    d.write_u32(view.max_current_ma.unwrap_or(0));
    d.write_u32(u32::from(view.phases));
    d.write_bool(view.phases_defaulted);
    d.write_bool(view.saved);
    d.write_bool(view.apply_pending);
    d.finish()
}

/// Digest of every document backed by the system record, including the wake options.
/// Only the presence of the Wi-Fi password is visible.
pub fn system_digest(system: &SystemConfig) -> u64 {
    let mut d = Digest::new();
    d.write_u32(system.nominal_voltage_mv);
    d.write_str(&system.hostname);
    d.write_str(&system.wifi_ssid);
    d.write_bool(system.wifi_psk.is_set());
    d.write_str(&system.sntp_server);
    d.write_u32(u32::try_from(system.extra_host_names.len()).unwrap_or(u32::MAX));
    for name in &system.extra_host_names {
        d.write_str(name);
    }
    // Destructured without `..`: a new setting fails to compile here until it is digested.
    let status_led::Settings {
        brightness_pct,
        rest_brightness_pct,
        rest_delay_s,
    } = system.led;
    d.write(&[brightness_pct, rest_brightness_pct]);
    d.write_u32(u32::from(rest_delay_s));
    d.write(system.display_text.name().as_bytes());
    d.write_bool(system.display_off_at_rest);
    d.write_bool(system.wake.wake_vehicle);
    d.write_bool(system.wake.short_charge);
    d.write_bool(system.wake.manual_start);
    d.finish()
}

/// The digest of the `installer/shedding` document.
pub fn shedding_digest(settings: &Shedding) -> u64 {
    // Destructured without `..`: a new setting fails to compile here until it is digested.
    let Shedding {
        enabled,
        power_limit_w,
        current_limit_ma,
        refresh_delay_s,
        fallback,
        rise_filter_s,
    } = *settings;
    let mut d = Digest::new();
    d.write_bool(enabled);
    d.write_u32(power_limit_w);
    d.write_u32(current_limit_ma);
    d.write_u32(u32::from(refresh_delay_s));
    d.write_bool(fallback == Fallback::Min);
    d.write_u32(u32::from(rise_filter_s));
    d.finish()
}

/// The digest of the `schedule` document, the source of `schedule.rev` in the state.
pub fn schedule_digest(schedule: &Schedule) -> u64 {
    // Destructured without `..`: a new setting fails to compile here until it is digested.
    let Schedule {
        enabled,
        slots,
        sun_outside,
        goal_wh,
        zone,
        random_start_min,
    } = *schedule;
    let mut d = Digest::new();
    d.write_bool(enabled);
    d.write_u32(u32::try_from(slots.as_slice().len()).unwrap_or(u32::MAX));
    for slot in slots.as_slice() {
        d.write(&[slot.days]);
        d.write(&slot.start_minute.to_be_bytes());
        d.write(&slot.end_minute.to_be_bytes());
    }
    d.write_bool(sun_outside);
    d.write_bool(goal_wh.is_some());
    d.write_u32(goal_wh.unwrap_or(0));
    d.write(&[random_start_min]);
    d.write_bool(zone.is_some());
    if let Some(Zone {
        name,
        offset_min,
        summer,
    }) = zone
    {
        d.write_str(name.as_str());
        d.write(&offset_min.to_be_bytes());
        d.write_bool(summer.is_some());
        if let Some(Summer {
            offset_min,
            start,
            end,
        }) = summer
        {
            d.write(&offset_min.to_be_bytes());
            for change in [start, end] {
                d.write(&[change.month, change.week, change.weekday]);
                d.write(&change.minute.to_be_bytes());
            }
        }
    }
    d.finish()
}

/// The digest of the `installer/solar` document, the shared refresh delay included.
pub fn solar_digest(settings: &Solar, refresh_delay_s: u16) -> u64 {
    let Solar {
        enabled,
        reference,
        accepted_w,
        hold_s,
        battery,
    } = *settings;
    let mut d = Digest::new();
    d.write_bool(enabled);
    d.write_bool(reference == Reference::SolarPower);
    d.write_u32(accepted_w);
    d.write_u32(u32::from(hold_s));
    d.write(&[match battery {
        Battery::None => 0,
        Battery::BatteryFirst => 1,
        Battery::CarFirst => 2,
    }]);
    d.write_u32(u32::from(refresh_delay_s));
    d.finish()
}

/// The counter of one resource: starts at 0 at boot and increases whenever an observed digest
/// differs from the one observed before it. The first observation only records.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RevisionObserver {
    last: Option<u64>,
    counter: u32,
}

impl RevisionObserver {
    pub const fn new() -> RevisionObserver {
        RevisionObserver {
            last: None,
            counter: 0,
        }
    }

    /// Records `digest` and returns the revision after it.
    pub fn observe(&mut self, digest: u64) -> u32 {
        if self.last.is_some_and(|last| last != digest) {
            self.counter = self.counter.wrapping_add(1);
        }
        self.last = Some(digest);
        self.counter
    }

    pub const fn revision(&self) -> u32 {
        self.counter
    }
}
