//! When the running image may be marked valid (change `m1-firmware-integration`, design D9
//! "Image validity", task 6.3), as a sans-IO gate. The firmware samples it from the `config` task,
//! the one flash owner, and performs the mark itself (`firmware/esp32/src/validity.rs`).
//!
//! The image is healthy while all of these hold; it is marked after [`HEALTHY_FOR_MS`] of
//! unbroken health:
//! - the control core finished a turn within the last [`CORE1_STALL_MS`] (the bound the watchdog
//!   feed uses, D9: a stall past it breaks the stretch and the 30 s start again);
//! - the HTTP server listens ([`http_listening`]);
//! - the network came up at some point of this run (the access point is running, or a station
//!   connected: spec `firmware-runtime`, "the charging core and the network tasks have made
//!   progress"). Latched: the access point stopping when the station joins, or a router outage
//!   later, does not unmake it. A unit whose network is gone starts its access point after 60 s
//!   (design D10), so it is marked at about 90 s.
//!
//! It is never marked, for the rest of the run, when the configuration cannot be read: a record
//! was found unreadable at boot, or the record map is read-only (decided at boot or latched at
//! run time before the mark, D7). An image that cannot read its configuration should roll back
//! (spec `firmware-runtime`, "Image that cannot read its configuration"). Both facts only get
//! worse until a reboot, so the denial is final.
//!
//! Time is injected (`now_ms`, monotonic). Sample about once a second.

/// Unbroken health that earns the mark.
pub const HEALTHY_FOR_MS: u64 = 30_000;
/// Longest gap between control turns that still counts as the control core moving.
pub const CORE1_STALL_MS: u64 = 10_000;

/// [`Health::http_listening`] (change `m6-ap-memory`, design D3b). With no station connection in
/// this run the unit is reached through its access point only, whose connections take their memory
/// when it starts and may be without it: one of **them** must then be listening (`access_point`).
/// Otherwise any listening connection counts (`any`).
pub const fn http_listening(station_joined: bool, any: bool, access_point: bool) -> bool {
    if station_joined {
        any
    } else {
        access_point
    }
}

/// What the firmware knows at a sample.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Health {
    /// Completed control turns (wraps): only its changes matter.
    pub core1_turns: u32,
    /// The HTTP server has started listening.
    pub http_listening: bool,
    /// The access point is running or a station connection succeeded (any time in this run; the
    /// gate latches it).
    pub network_up: bool,
    /// Every stored record was absent or readable when the configuration loaded.
    pub records_readable: bool,
    /// The record map is writable: not read-only from boot and not latched since.
    pub storage_writable: bool,
}

/// Why the image will not be marked in this run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Denied {
    UnreadableRecord,
    StorageReadOnly,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Not yet: keep sampling.
    Wait,
    /// Mark the running slot valid now.
    Mark,
    /// Never in this run: stop sampling.
    Never(Denied),
}

/// The gate. One per boot; dropped once the mark was made or denied.
#[derive(Clone, Copy, Debug)]
pub struct ImageValidity {
    last_turns: Option<u32>,
    last_turn_at_ms: u64,
    healthy_since_ms: Option<u64>,
    network_seen: bool,
}

impl ImageValidity {
    pub const fn new() -> Self {
        ImageValidity {
            last_turns: None,
            last_turn_at_ms: 0,
            healthy_since_ms: None,
            network_seen: false,
        }
    }

    pub fn sample(&mut self, now_ms: u64, health: Health) -> Verdict {
        // The map first: a read-only map reads every record as unreadable, and it is the cause.
        if !health.storage_writable {
            return Verdict::Never(Denied::StorageReadOnly);
        }
        if !health.records_readable {
            return Verdict::Never(Denied::UnreadableRecord);
        }
        // The first sample counts as a turn: a core that never ran gets one stall bound, and
        // that is shorter than the stretch that earns the mark.
        if self.last_turns != Some(health.core1_turns) {
            self.last_turns = Some(health.core1_turns);
            self.last_turn_at_ms = now_ms;
        }
        self.network_seen |= health.network_up;
        let moving = now_ms.saturating_sub(self.last_turn_at_ms) <= CORE1_STALL_MS;
        if !(moving && health.http_listening && self.network_seen) {
            self.healthy_since_ms = None;
            return Verdict::Wait;
        }
        let since = *self.healthy_since_ms.get_or_insert(now_ms);
        if now_ms.saturating_sub(since) >= HEALTHY_FOR_MS {
            Verdict::Mark
        } else {
            Verdict::Wait
        }
    }
}

impl Default for ImageValidity {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn healthy(turns: u32) -> Health {
        Health {
            core1_turns: turns,
            http_listening: true,
            network_up: true,
            records_readable: true,
            storage_writable: true,
        }
    }

    /// Samples once a second with the control core turning, until `until_ms`.
    fn run(
        gate: &mut ImageValidity,
        from_ms: u64,
        until_ms: u64,
        h: impl Fn(u64) -> Health,
    ) -> Verdict {
        let mut last = Verdict::Wait;
        let mut t = from_ms;
        while t <= until_ms {
            last = gate.sample(t, h(t));
            if last != Verdict::Wait {
                return last;
            }
            t += 1000;
        }
        last
    }

    fn turning(t: u64) -> Health {
        healthy((t / 20) as u32)
    }

    /// A sample of a unit whose access point runs and whose station never connected.
    fn access_point_only(t: u64, ap_listening: bool) -> Health {
        Health {
            http_listening: http_listening(false, true, ap_listening),
            ..turning(t)
        }
    }

    #[test]
    fn scenario_access_point_without_its_page() {
        let mut gate = ImageValidity::new();
        // The station's connections listen, on a network that never came.
        let without = |t| access_point_only(t, false);
        assert_eq!(run(&mut gate, 0, 600_000, without), Verdict::Wait);
    }

    #[test]
    fn scenario_access_point_served() {
        let mut gate = ImageValidity::new();
        let served = |t: u64| access_point_only(t, t >= 5_000);
        assert_eq!(run(&mut gate, 0, 34_000, served), Verdict::Wait);
        assert_eq!(gate.sample(35_000, served(35_000)), Verdict::Mark);
    }

    #[test]
    fn a_station_connection_needs_no_access_point_connection() {
        assert!(http_listening(true, true, false));
        assert!(!http_listening(true, false, true));
    }

    #[test]
    fn scenario_first_start_after_an_ota_switch_marks_after_30_s() {
        let mut gate = ImageValidity::new();
        assert_eq!(run(&mut gate, 0, 29_000, turning), Verdict::Wait);
        assert_eq!(gate.sample(30_000, turning(30_000)), Verdict::Mark);
    }

    #[test]
    fn scenario_image_that_cannot_read_its_configuration_is_not_marked() {
        for (health, why) in [
            (
                Health {
                    records_readable: false,
                    ..healthy(1)
                },
                Denied::UnreadableRecord,
            ),
            (
                Health {
                    storage_writable: false,
                    ..healthy(1)
                },
                Denied::StorageReadOnly,
            ),
        ] {
            let mut gate = ImageValidity::new();
            assert_eq!(gate.sample(0, health), Verdict::Never(why));
            assert_eq!(gate.sample(120_000, health), Verdict::Never(why));
        }
    }

    #[test]
    fn a_read_only_map_is_named_before_the_records_it_makes_unreadable() {
        let both = Health {
            records_readable: false,
            storage_writable: false,
            ..healthy(1)
        };
        assert_eq!(
            ImageValidity::new().sample(0, both),
            Verdict::Never(Denied::StorageReadOnly)
        );
    }

    #[test]
    fn a_map_latched_read_only_before_the_mark_denies_it_for_good() {
        let mut gate = ImageValidity::new();
        assert_eq!(run(&mut gate, 0, 25_000, turning), Verdict::Wait);
        let latched = |t| Health {
            storage_writable: false,
            ..turning(t)
        };
        assert_eq!(
            gate.sample(26_000, latched(26_000)),
            Verdict::Never(Denied::StorageReadOnly)
        );
    }

    #[test]
    fn a_stalled_control_core_restarts_the_stretch() {
        let mut gate = ImageValidity::new();
        assert_eq!(run(&mut gate, 0, 10_000, turning), Verdict::Wait);
        // The counter freezes at 10 s: within the stall bound until 20 s, broken from 21 s on,
        // so the 30 s the stretch had at 40 s do not count.
        let frozen = |_t: u64| healthy(500);
        assert_eq!(run(&mut gate, 11_000, 60_000, frozen), Verdict::Wait);
        // It moves again at 61 s: 30 s more are needed from there.
        assert_eq!(run(&mut gate, 61_000, 90_000, turning), Verdict::Wait);
        assert_eq!(gate.sample(91_000, turning(91_000)), Verdict::Mark);
    }

    #[test]
    fn a_core_that_never_turns_is_never_marked() {
        let mut gate = ImageValidity::new();
        assert_eq!(run(&mut gate, 0, 300_000, |_| healthy(0)), Verdict::Wait);
    }

    #[test]
    fn the_stretch_starts_when_the_server_listens() {
        let mut gate = ImageValidity::new();
        let late = |t: u64| Health {
            http_listening: t >= 12_000,
            ..turning(t)
        };
        assert_eq!(run(&mut gate, 0, 41_000, late), Verdict::Wait);
        assert_eq!(gate.sample(42_000, late(42_000)), Verdict::Mark);
    }

    #[test]
    fn the_stretch_starts_when_the_network_comes_up_and_survives_its_loss() {
        let mut gate = ImageValidity::new();
        // No network for 60 s (a router that is gone: the access point starts at 60 s, D10).
        let late = |t: u64| Health {
            network_up: t >= 60_000,
            ..turning(t)
        };
        assert_eq!(run(&mut gate, 0, 89_000, late), Verdict::Wait);
        assert_eq!(gate.sample(90_000, late(90_000)), Verdict::Mark);
        // Latched: the network going away again between the samples does not break the stretch.
        let mut gate = ImageValidity::new();
        let flicker = |t: u64| Health {
            network_up: (10_000..11_000).contains(&t),
            ..turning(t)
        };
        assert_eq!(run(&mut gate, 0, 39_000, flicker), Verdict::Wait);
        assert_eq!(gate.sample(40_000, flicker(40_000)), Verdict::Mark);
    }

    #[test]
    fn a_unit_whose_network_never_comes_up_is_never_marked() {
        let mut gate = ImageValidity::new();
        let none = |t: u64| Health {
            network_up: false,
            ..turning(t)
        };
        assert_eq!(run(&mut gate, 0, 600_000, none), Verdict::Wait);
    }

    #[test]
    fn the_turn_counter_may_wrap() {
        let mut gate = ImageValidity::new();
        let wrapping = |t: u64| healthy(u32::MAX.wrapping_sub(5).wrapping_add((t / 20) as u32));
        assert_eq!(run(&mut gate, 0, 29_000, wrapping), Verdict::Wait);
        assert_eq!(gate.sample(30_000, wrapping(30_000)), Verdict::Mark);
    }
}
