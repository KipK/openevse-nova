//! The charger core (change `m1-charge-control`, design D1): a sans-IO composite that owns
//! the RAPI link. The runtime feeds bytes, ticks, commands and the wall clock, writes the
//! frames returned by [`Charger::poll_transmit`] and reads the state and events.
//!
//! Scaffold (task 2.1): the boundary types and the link plumbing. Until the control loop
//! (task 3.1) the charger sets no target, so the link only resyncs and polls: no control
//! frame and no heartbeat pulse is ever sent.
mod inputs;
mod types;

pub use inputs::{is_fault_state, resolver_inputs, MaxAges, READING_POLL_PERIODS};
pub use types::{
    Accepted, ButtonAction, ChargeStatus, ChargerConfig, ChargerState, Command, ControllerFault,
    Event, EventKind, LinkStatus, Mode, PauseCause, PausedBy, Rejected, TemporarySetting,
    UserSettings, Value, Warning, DEFAULT_RESUME_DWELL_MS, EVENT_QUEUE_CAP, MIN_LIMIT_MA,
    TEMPORARY_MAX_S, TEMPORARY_MIN_S,
};

use rapi::link::Link;
use rapi::Frame;

/// See the module documentation. Single owner: one task drives it; no locking inside.
#[derive(Debug)]
pub struct Charger {
    cfg: ChargerConfig,
    settings: UserSettings,
    link: Link,
}

impl Charger {
    pub fn new(cfg: ChargerConfig, settings: UserSettings) -> Charger {
        Charger {
            link: Link::new(cfg.link),
            cfg,
            settings,
        }
    }

    pub fn config(&self) -> &ChargerConfig {
        &self.cfg
    }

    pub fn settings(&self) -> UserSettings {
        self.settings
    }

    /// Feed bytes received from the UART.
    pub fn handle_bytes(&mut self, now_ms: u64, rx: &[u8]) {
        self.link.handle_bytes(now_ms, rx);
    }

    /// Call at [`Charger::next_deadline_ms`] (or any time).
    pub fn handle_tick(&mut self, now_ms: u64) {
        self.link.handle_tick(now_ms);
    }

    /// The next frame to write to the UART, chosen now (link design D3).
    pub fn poll_transmit(&mut self, now_ms: u64) -> Option<Frame> {
        self.link.poll_transmit(now_ms)
    }

    pub fn next_deadline_ms(&self) -> Option<u64> {
        self.link.next_deadline_ms()
    }
}
