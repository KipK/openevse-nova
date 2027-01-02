//! The control turn on core 1 (change `m1-firmware-integration`, design D4; safety path).
//!
//! The `control` task owns the `Charger` (a static, about 3 KB) and the RAPI UART TX; nothing else
//! touches either. Its inputs are the RX pipe (`uart_rx`, same core) and the cross-core statics of
//! `shared` (design D3); it never waits on the network, the flash or a lock held across an `.await`.
//! Every call into the charger takes a fresh monotonic time.
//!
//! Cancellation: the task never ends. A stalled turn publishes nothing (core 0 serves `unknown`
//! once the snapshot is too old), applies no queued command past its deadline (`Slots::run`
//! refuses it) and stops the heartbeat pulses once the target is older than its TTL (link D7).
//! A stalled turn also takes no console request (`m1-debug-console` D5): one taken late is expired,
//! and a console frame is never written once its send deadline has passed.
//! Reboot: everything here is rebuilt from the stored configuration; the link resyncs from the
//! controller without assuming that charging stopped.

use core::cell::Cell;
use core::sync::atomic::Ordering;

use api::console::{effect_name, outcome_name};
use api::controller::ControllerView;
use api::energy::GuAnswer;
use api::installer::apply_to_charger;
use api::queue::{SLOTS as SLOT_COUNT, Ticket};
use api::state::{PUBLISH_PERIOD_MS, ScheduleView, SheddingView, Snapshot, SolarView, VehicleView};
use config::ConfigManager;
use embassy_futures::select::{Either3, select3};
use embassy_time::Instant;
use esp_hal::{Async, uart::UartTx};
use evse_core::charger::{Charger, HOLD_MAX_MS, StartHint};
use evse_core::screen;
use log::{info, warn};
use rapi::link::{ConsoleEffect, ConsoleOutcome, ConsoleRefused, ConsoleResult};
use static_cell::StaticCell;

use crate::handover_note;
use crate::rapi_link::{RxPipe, write_frame};
use crate::shared::{
    APPLIER, CONSOLE_DONE, CONSOLE_REQ, CORE1_ALIVE, CORE1_WAKE, DOORBELL, ENERGY_READ, EVENTS,
    EnergyStep, GRID_SETTINGS, MQTT_READINGS, PUBLISH_REQ, REPLY_WAKE, SCREEN, SLOTS,
    SNAPSHOT_TO_CONFIG, STATUS_READING, STATUS_REQ, STATUS_WATCH_MS, SUBMIT_WAKE, StatusReading,
    UserExtra, WAKE_OPTIONS, WALL_CLOCK, publish_rfid, publish_state, store_grid_settings,
    store_schedule, take_rfid, take_schedule,
};

static CHARGER: StaticCell<Charger> = StaticCell::new();

/// Bytes handed to the charger per input call.
const RX_CHUNK: usize = 64;

/// Zero-wait turns in a row after which a turn waits `ZERO_WAIT_PAUSE_MS` (bytes and core-0 wakes
/// still end that wait at once). A due deadline is consumed by the next turn's tick, so a healthy
/// link makes runs of one or two; 8 is far above that and cuts a spin to 8 turns between waits.
const ZERO_WAIT_CAP: u32 = 8;
const ZERO_WAIT_PAUSE_MS: u64 = 1;

fn now_ms() -> u64 {
    Instant::now().as_millis()
}

/// Boot, on core 0 before core 1 starts (design D2): the `Charger` and the installer `Applier`
/// from one `ConfigManager` state, so the applier's idea of the running maximum is the charger's.
/// Call once (a second call panics in `StaticCell::init`, a boot-time invariant).
///
/// `hint`: what the previous run or the reset cause left (`handover_note::judge`), given with the
/// time of this creation on this task's clock (change `m2-pause-across-restart`, design D6;
/// `m5-manual-start` D11), after the restores, which it needs.
///
/// Never inlined: the `Charger` is built on the stack, see `config_task::load`.
#[inline(never)]
pub fn build(config: &ConfigManager, hint: Option<StartHint>) -> &'static mut Charger {
    let mut charger_config = config.charger_config();
    let [a, b, c] = crate::storage::device_id();
    charger_config.schedule_seed = u32::from_be_bytes([0, a, b, c]);
    let charger = CHARGER.init(Charger::new(charger_config, config.boot_settings()));
    // In place, on the static: a builder would move the `Charger` through this frame
    // (`m2-session-limits` D9).
    charger.restore_session(&config.boot_session(), config.boot_session_limit());
    // Before the wake options: the option must find the start already there (`m5-manual-start`).
    charger.restore_start(config.boot_start_given());
    // The very first controller reading may be a switch-off interrupted by a restart.
    charger.set_wake_options(config.system().wake);
    // Before the first turn, so before any frame (`m4-rfid` D4): the charger and the cell from one
    // policy, with one set of revisions. An absent record is free access, an unreadable one requires
    // a badge that nobody has.
    let rfid = config.rfid_policy();
    charger.restore_rfid(rfid);
    publish_rfid(rfid, 0);
    if let Some(hint) = hint {
        charger.set_start_hint(hint, now_ms());
    }
    let applier = api::installer::Applier::new(
        config.accepted_installer_max_ma(),
        config.installer_phases(),
    );
    APPLIER.lock(|a| *a.borrow_mut() = applier);
    // Before the first turn (`m2-load-shedding` D1, D8, `m2-solar-divert` D7): no turn runs with
    // shedding silently off, with a stored mode Solar and no solar settings, or without the sources
    // of the readings (a later MQTT or vehicle store sets them, `mqtt::completed`).
    store_grid_settings(config);
    // Likewise the schedule: a unit restored in mode Scheduled waits for its slots from the first
    // decision, never for a schedule that is not there yet.
    store_schedule(config);
    follow_schedule(charger);
    MQTT_READINGS.mqtt_stored(config.mqtt(), config.vehicle());
    MQTT_READINGS.vehicle_stored(config.vehicle());
    charger
}

/// The emulator image only: under esp-emu 1.5.0 on the classic ESP32 a task waiting only on an
/// Embassy timer is never woken (design Context), so the turn's deadline is polled instead.
#[cfg(feature = "emu-poll-rx")]
async fn until(deadline_ms: u64) {
    while now_ms() < deadline_ms {
        crate::cores::emu_poll_yield().await;
    }
}

#[cfg(not(feature = "emu-poll-rx"))]
async fn until(deadline_ms: u64) {
    embassy_time::Timer::at(Instant::from_millis(deadline_ms)).await;
}

struct Turn {
    charger: &'static mut Charger,
    tx: UartTx<'static, Async>,
    next_publish_ms: u64,
    /// The time the last `handle_tick` was given.
    ticked_ms: u64,
    /// The sources of the readings the charger took last (`observe_readings`).
    configured: u16,
    /// Until when every turn writes `STATUS_READING` (a foreign switch's final check, `m1-ota`
    /// D5).
    status_watch_until_ms: u64,
    /// The last `STATUS_REQ` number served.
    status_served: u32,
    /// A served request not answered yet: its number and `Link::status_sends` when it was served.
    status_pending: Option<(u32, u64)>,
    /// The last request number answered by a `$GS` sent after it (`StatusReading::answered`).
    status_answered: u32,
    #[cfg(feature = "test-hooks")]
    last_tx_ms: Option<u64>,
}

impl Turn {
    /// Design D4 step 5: write every frame the charger wants now, each at once, outside any lock.
    /// A console frame is written only while its send deadline holds ([`Self::console_frame`]).
    /// Then the console outcome this produced or an earlier input call left (`m1-debug-console`
    /// D5: every `handle_bytes` and `handle_tick` is followed by this).
    ///
    /// The outcome of an installer command is taken after each frame written and after the last
    /// `poll_transmit` ([`Self::installer_from_link`]): the link can end one there, or in the input
    /// call that came before.
    ///
    /// The hand-over note follows every `poll_transmit`, the last included, and comes before the
    /// frame it gave (`m2-pause-across-restart` D3): a change that ends Nova's pause has cleared
    /// the note before a frame or a snapshot leaves this loop, and before it wakes a handler that
    /// waits for a command. Hence every call that changes the charger is followed by this, and
    /// those wakes come after it. An installer PUT is not covered: see [`Self::doorbell`].
    async fn transmit(&mut self) {
        loop {
            self.follow_wake_options();
            let frame = self.charger.poll_transmit(now_ms());
            handover_note::keep(self.charger);
            let Some(frame) = frame else {
                break;
            };
            if !self.console_frame() {
                continue;
            }
            #[cfg(feature = "test-hooks")]
            self.note_tx();
            if self.charger.link().switch_off_pending() {
                // The $GS reply means the previous frame drained. Exclude flash
                // holds between the last time check and the short FIFO write.
                // A partial frame is lost, never completed after the deadline.
                let bytes = frame.as_bytes();
                let sent = critical_section::with(|_| {
                    self.charger.confirm_switch_off(now_ms())
                        && self.tx.write_ready()
                        && self.tx.write(bytes).is_ok_and(|n| n == bytes.len())
                });
                if sent {
                    crate::rapi_link::log_raw("TX", bytes);
                } else {
                    warn!("rapi: switch-off missed its transmit window");
                }
            } else {
                write_frame(&mut self.tx, frame.as_bytes()).await;
            }
            self.installer_from_link();
        }
        self.installer_from_link();
        self.console_outcome();
    }

    /// The installer command that core 0 asked, if any, to the link (`m3-cable-current-detection`
    /// D9), before the first frame of the turn. The holds are read just before and nothing awaits
    /// in between; `Slots` checks everything again in one step with the submission.
    fn installer_to_link(&mut self) {
        self.before_input();
        #[cfg(feature = "test-hooks")]
        let started = Instant::now();
        SLOTS.installer_to_link(self.charger, now_ms());
        #[cfg(feature = "test-hooks")]
        note_us(&crate::shared::control_stats::WORST_SLOTS_RUN_US, started);
    }

    /// If the link has ended the installer command: the values read back are published, then the
    /// waiting handler may take the outcome.
    fn installer_from_link(&mut self) {
        SLOTS.installer_from_link(self.charger, publish_controller);
    }

    /// For the frame `poll_transmit` just returned, right before its UART write (`m1-debug-console`
    /// D5, D6, D7): the re-apply tag of a link frame, and for a console frame the send deadline
    /// checked again, then its notice and `sent seq` lines. Past the deadline the frame is not
    /// written: `console_not_sent` ends it `expired` with its sequence id unused, and this returns
    /// false. From this check to the first byte handed to the UART there is no `.await` and no
    /// lock, only three log lines (`write_frame` logs the TX line first), an interrupt, or core 0
    /// holding this core for one flash operation (`hold.rs`). The logs do not block on hardware
    /// images (a pipe); on the `emu` image they go synchronously to UART0, about 10–15 ms for the
    /// three lines. So a frame checked just before the deadline is written after it by at most
    /// that gap plus its own ≤ 3.5 ms on the wire (residual R9's bound assumes non-blocking logs);
    /// the 504 the network side may answer comes ≥ 3000 ms after the deadline either way.
    fn console_frame(&mut self) -> bool {
        if let Some(id) = self.charger.console_reapplied() {
            info!(target: "console", "#{} re-applied by Nova", id);
        }
        let Some(sending) = self.charger.link().console_sending() else {
            return true;
        };
        let now = now_ms();
        if now >= sending.send_by_ms {
            self.charger.console_not_sent(now);
            return false;
        }
        if sending.effect != ConsoleEffect::None {
            info!(target: "console", "#{} note: {}", sending.id, effect_name(sending.effect));
        }
        info!(target: "console", "#{} sent seq {:02X}", sending.id, sending.seq.get());
        true
    }

    /// The console outcome to core 0, once (`CONSOLE_DONE`, latest wins), and its log line.
    fn console_outcome(&mut self) {
        if let Some(outcome) = self.charger.take_console_outcome() {
            console_done(outcome);
        }
    }

    /// The console step (`m1-debug-console` D5), after the commands of step 3, so this turn's
    /// tick has already expired a pending console command past its deadline and its outcome is
    /// signalled first: one request from core 0, handed to the charger, which expires it when
    /// `now ≥ send_by_ms` and else judges it against the link's freshest state. Copies only.
    async fn console(&mut self) {
        let Ok(request) = CONSOLE_REQ.try_receive() else {
            return;
        };
        self.before_input();
        if let Err(outcome) = self.charger.console_submit(now_ms(), request) {
            console_done(outcome);
        }
        self.transmit().await;
    }

    #[cfg(feature = "test-hooks")]
    fn note_tx(&mut self) {
        let now = now_ms();
        if let Some(last) = self.last_tx_ms.replace(now) {
            let gap = u32::try_from(now.saturating_sub(last)).unwrap_or(u32::MAX);
            crate::shared::control_stats::WORST_RAPI_GAP_MS.fetch_max(gap, Ordering::Relaxed);
        }
    }

    /// Test hooks: the frame that was in flight before `handle_bytes` is no longer (its reply came).
    #[cfg(feature = "test-hooks")]
    fn note_reply(&self, sent_at_ms: Option<u64>) {
        if let Some(sent) = sent_at_ms
            && self.charger.link().in_flight_sent_at_ms() != sent_at_ms
        {
            crate::hooks::note_rapi_round_trip(now_ms().saturating_sub(sent));
        }
    }

    /// Pick up changes before commands and transmissions, including after a UART await.
    fn follow_wake_options(&mut self) {
        if let Some(options) = WAKE_OPTIONS.lock(Cell::take) {
            self.charger.set_wake_options(options);
        }
    }

    /// What the charger is given before every input call, in this order and with no `.await` up to
    /// that call:
    /// - the wake options (`m3-disable-while-paused` D9);
    /// - a front-button resume is held while a factory reset holds the latch (design D4, task 3.2);
    /// - the update hold as it stands (below);
    /// - the access by badge (`m4-rfid` D7), whose tap is judged by the latch and the hold.
    ///
    /// The `transmit` that follows the input call writes what a tap asked for.
    fn before_input(&mut self) {
        self.follow_wake_options();
        self.charger.hold_local_resume(SLOTS.is_latched());
        self.hold_update();
        observe_rfid(self.charger);
    }

    /// The firmware update hold, level-triggered like the latch above (change
    /// `m2-ota-not-while-charging`, design D2, A6): core 0's upload number, read from the table
    /// just now, so no message can be lost and a raise is seen by the very next input call. A hold
    /// that outlived its bound is logged once.
    fn hold_update(&mut self) {
        let upload = SLOTS.update_hold();
        if self.charger.hold_for_update(now_ms(), upload) {
            warn!(
                "control: update hold of upload {upload} outlived its bound of {} s, the gate reopens",
                HOLD_MAX_MS / 1000
            );
        }
    }

    /// Steps 1-2: the latch read immediately before the bytes are fed, then the wall clock and
    /// the tick (the latch is read again before it: the UART writes in between can take ms).
    async fn feed(&mut self, rx: &[u8]) {
        if !rx.is_empty() {
            self.before_input();
            #[cfg(feature = "test-hooks")]
            let in_flight = self.charger.link().in_flight_sent_at_ms();
            self.charger.handle_bytes(now_ms(), rx);
            #[cfg(feature = "test-hooks")]
            self.note_reply(in_flight);
            self.transmit().await;
        }
        if let Some((mono_ms, unix_s)) = WALL_CLOCK.try_take() {
            // An input call too (design D2), also when no bytes came.
            self.before_input();
            let now = now_ms();
            // Core 0 may have stamped the sample after this core read its time: never negative.
            let unix_now = unix_s.saturating_add(now.saturating_sub(mono_ms) / 1000);
            self.charger.set_wall_clock(now, unix_now);
            info!("control: wall clock set, unix {} s", unix_now);
            self.transmit().await;
        }
        self.tick().await;
    }

    /// The charger's turn at the present time, the levels read just before.
    async fn tick(&mut self) {
        self.before_input();
        self.ticked_ms = now_ms();
        self.charger.handle_tick(self.ticked_ms);
        self.transmit().await;
    }

    /// Step 3: run the queued commands, then publish before waking any handler, so no client sees
    /// an answer before the configuration task can see the state it produced (design D5 restart).
    async fn commands(&mut self) {
        let mut woken: [Option<Ticket>; SLOT_COUNT] = [None; SLOT_COUNT];
        while let Some(queued) = crate::command_queue::take() {
            if follow_schedule(self.charger) {
                // A new schedule: its minute is worked out by a turn of the charger here, never by
                // the command inside the critical section of `SLOTS.run` (up to 504 edges).
                self.tick().await;
            }
            // Before the time is read for the command, the queue entry already taken: a change
            // stored before the command was sent is in force for it.
            self.before_input();
            let now = now_ms();
            let charger = &mut *self.charger;
            #[cfg(feature = "test-hooks")]
            let started = Instant::now();
            SLOTS.run(&queued, now, |c| charger.command(now, c));
            #[cfg(feature = "test-hooks")]
            note_us(&crate::shared::control_stats::WORST_SLOTS_RUN_US, started);
            #[cfg(feature = "test-hooks")]
            stamp(&crate::shared::control_stats::RUN_AT_US, queued.ticket);
            // Run, expired or refused under the latch: the handler takes `finish()` either way. A
            // slot's later ticket is the newer request (FIFO), so the last one seen is the one woken.
            if let Some(w) = woken.get_mut(queued.ticket.slot()) {
                *w = Some(queued.ticket);
            }
            self.transmit().await;
        }
        if woken.iter().all(Option::is_none) {
            return;
        }
        self.publish(now_ms());
        for (signal, ticket) in REPLY_WAKE.iter().zip(woken) {
            if let Some(ticket) = ticket {
                #[cfg(feature = "test-hooks")]
                stamp(&crate::shared::control_stats::SIGNAL_AT_US, ticket);
                signal.signal(ticket);
            }
        }
    }

    /// Step 4: the installer doorbell, applied (or dropped) under the applier lock.
    ///
    /// `SUBMIT_WAKE` after `transmit` wakes only the `installer_submit` task. The PUT's handler
    /// polls `Applier::poll_put` every 10 ms, so it can answer as soon as the applier lock is
    /// released, before `transmit` has updated the hand-over note. Harmless: no PUT ends an offer
    /// (`m2-pause-across-restart` D3).
    async fn doorbell(&mut self) {
        let Ok(doorbell) = DOORBELL.try_receive() else {
            return;
        };
        self.before_input();
        let now = now_ms();
        let charger = &mut *self.charger;
        #[cfg(feature = "test-hooks")]
        let started = Instant::now();
        APPLIER.lock(|a| {
            a.borrow_mut()
                .run(doorbell, &SLOTS, |s| apply_to_charger(charger, now, s))
        });
        #[cfg(feature = "test-hooks")]
        note_us(&crate::shared::control_stats::WORST_APPLIER_RUN_US, started);
        self.transmit().await;
        SUBMIT_WAKE.signal(());
    }

    /// Step 4b (`m2-phases-energy-meter` D8): core 0's `$GU` request to the link, its frame sent
    /// at once when the link picks it; then the link's answer, if any, to core 0. The answer is
    /// stamped here, after the bytes of this turn were fed: never earlier than its reply, so a
    /// status reading must come after it to count for an import (D7).
    async fn energy_read(&mut self) {
        if let Some(mut read) = ENERGY_READ.lock(|s| s.get())
            && matches!(read.step, EnergyStep::Asked)
        {
            let now = now_ms();
            read.step = match self.charger.request_energy_read(now) {
                Ok(()) => EnergyStep::Pending,
                Err(e) => EnergyStep::Done(GuAnswer {
                    result: Err(e),
                    answered_at_ms: now,
                }),
            };
            // Core 0 never moves an `Asked` read: this write replaces nothing newer.
            ENERGY_READ.lock(|s| s.set(Some(read)));
            self.transmit().await;
        }
        if let Some(result) = self.charger.take_energy_read() {
            let answer = GuAnswer {
                result,
                answered_at_ms: now_ms(),
            };
            ENERGY_READ.lock(|s| {
                if let Some(mut read) = s.get()
                    && matches!(read.step, EnergyStep::Pending)
                {
                    read.step = EnergyStep::Done(answer);
                    s.set(Some(read));
                }
            });
            if result.is_ok() {
                // An import needs a status reading observed after the stamp (D7); this `$GS`
                // leaves after it, behind any control frame, instead of the next poll.
                self.charger.request_status_soon(answer.answered_at_ms);
                self.transmit().await;
            }
        }
    }

    /// Step 6: events to core 0 (dropped when the channel is full) and to the console.
    fn events(&mut self) {
        while let Some(event) = self.charger.poll_event() {
            info!("charger: event {} {:?}", event.seq, event.kind);
            let _ = EVENTS.try_send(event);
        }
    }

    /// Step 2b (`m1-ota` D5): a `$GS` now when core 0 asks for one, its frame sent at once.
    async fn status_request(&mut self) {
        let wanted = STATUS_REQ.load(Ordering::Acquire);
        if wanted != self.status_served {
            self.status_served = wanted;
            self.status_pending = Some((wanted, self.charger.link().status_sends()));
            let now = now_ms();
            self.charger.request_status_now(now);
            self.status_watch_until_ms = now.saturating_add(STATUS_WATCH_MS);
            self.transmit().await;
        }
    }

    /// The link's state reading for core 0's foreign-image checks.
    fn note_status(&mut self) {
        let link = self.charger.link();
        let snapshot = link.snapshot();
        if let Some((request, sends)) = self.status_pending
            && snapshot.status_reply_to.is_some_and(|n| n > sends)
        {
            self.status_answered = request;
            self.status_pending = None;
        }
        let max_age_ms = u64::from(link.config().polls.status_ms)
            .saturating_mul(u64::from(evse_core::charger::READING_POLL_PERIODS));
        let reading = StatusReading {
            state: snapshot.state,
            vflags: snapshot.vflags,
            status_sent_at_ms: snapshot.status_sent_at_ms,
            health: link.health(),
            max_age_ms,
            answered: self.status_answered,
            heard: snapshot.heard,
        };
        STATUS_READING.lock(|r| r.set(Some(reading)));
    }

    fn publish(&mut self, now: u64) {
        self.note_status();
        // The controller's `$GV` strings and health for `GET /info` (`m1-web-ui` A5,
        // `m3-controller-health` D3): no RAPI traffic of its own.
        crate::controller_info::publish(
            self.charger
                .link()
                .snapshot()
                .version
                .as_ref()
                .map(|v| &v.value),
            self.charger.controller_health(),
        );
        publish_controller(self.charger);
        // Every command applied so far is in this snapshot (both on this core, in this order); the
        // restart waits until the count is published (`restart.rs`).
        let runs = SLOTS.runs();
        let shedding = SheddingView::read(self.charger);
        let solar = SolarView::read(self.charger);
        let user = UserExtra {
            session_limit: self.charger.session_limit(),
            start_given: self.charger.start_given(),
            settings_asked: self.charger.settings_asked(),
        };
        let schedule = ScheduleView::read(self.charger);
        let vehicle = VehicleView::read(self.charger, self.configured, now);
        let access = self.charger.rfid_access(now);
        publish_state(
            Snapshot::read(self.charger, now),
            shedding,
            solar,
            user,
            schedule,
            vehicle,
            access,
        );
        SLOTS.published(runs);
        SNAPSHOT_TO_CONFIG.signal(());
        self.next_publish_ms = now.saturating_add(PUBLISH_PERIOD_MS);
    }
}

/// The cell of the access by badge into the charger (`m4-rfid` D7), never from inside the critical
/// section of `SLOTS.run`. A plain function, as `follow_schedule`. The log names no badge.
#[inline(never)]
fn observe_rfid(charger: &mut Charger) {
    let input = take_rfid();
    if let Some(effect) = charger.observe_rfid(now_ms(), &input) {
        info!("control: badge tap: {:?}", effect);
    }
}

/// The controller's own settings to core 0. A plain function, so that the view stays on the stack
/// and never joins the `control_task` future.
#[inline(never)]
fn publish_controller(charger: &Charger) {
    crate::controller_info::publish_view(ControllerView::of(charger));
}

/// Logs the outcome of a console command (`console: #<id> <outcome>`, design D7) and hands it to
/// the waiting handler on core 0.
fn console_done(outcome: ConsoleOutcome) {
    match &outcome.result {
        // The reason word of the answer, as the network side writes its own refusals.
        ConsoleResult::Refused(refused) => {
            let reason = crate::console_path::reason(&api::error::ApiError::from(*refused));
            match refused {
                ConsoleRefused::TooSoon { retry_after_s } => info!(
                    target: "console",
                    "#{} refused {} retry_after_s {}", outcome.id, reason, retry_after_s
                ),
                _ => info!(target: "console", "#{} refused {}", outcome.id, reason),
            }
        }
        result => info!(target: "console", "#{} {}", outcome.id, outcome_name(result)),
    }
    CONSOLE_DONE.signal(outcome);
}

/// Task 5.4: the clock (microseconds, low 32 bits) at this point, for the slot of `ticket`.
#[cfg(feature = "test-hooks")]
fn stamp(stamps: &[core::sync::atomic::AtomicU32], ticket: api::queue::Ticket) {
    if let Some(at) = stamps.get(ticket.slot()) {
        at.store(Instant::now().as_micros() as u32, Ordering::Relaxed);
    }
}

#[cfg(feature = "test-hooks")]
fn note_us(worst: &core::sync::atomic::AtomicU32, started: Instant) {
    let us = u32::try_from(started.elapsed().as_micros()).unwrap_or(u32::MAX);
    worst.fetch_max(us, Ordering::Relaxed);
}

/// Step 9, test images only. A stall and a hang are awaits, never spins: in the single-core layout
/// the control thread runs above the Wi-Fi task and a spin would stop core 0 and the radio with it
/// (design D16); `uart_rx` on the same executor keeps draining the UART.
#[cfg(feature = "test-hooks")]
async fn hook_step() {
    use crate::hooks::Control;
    match crate::hooks::control_request() {
        None => {}
        Some(Control::Stall(ms)) => {
            warn!("control: stalling {} ms (test hook)", ms);
            until(now_ms().saturating_add(ms)).await;
            info!("control: stall over");
        }
        Some(Control::Hang) => {
            warn!("control: test hook, hanging");
            core::future::pending::<()>().await;
        }
        Some(Control::Panic) => panic!("test hook: panic on the control turn"),
    }
}

/// The schedule level into the charger (`m2-schedule-boost` D8); `true` if it was stored since the
/// last call. A plain function, so that the copy of the schedule stays on the stack and never joins
/// the `control_task` future.
#[inline(never)]
fn follow_schedule(charger: &mut Charger) -> bool {
    let (schedule, stored) = take_schedule();
    if let Some(schedule) = schedule {
        charger.set_schedule(schedule);
    }
    stored
}

/// The schedule, the shedding and solar settings, the grid readings and the values of the car for
/// this turn (`m2-grid-voltage` D2, `m2-load-shedding` D1, D8, `m3-vehicle-data` D1), the settings
/// first: the readings are judged with them. A plain function so that the snapshot, about 210 B, stays
/// on the stack and never joins the `control_task` future (it has no await). Returns the sources
/// that are set, of the same snapshot as the readings.
///
/// The meter's readings go with `meter_rev`, which a store of the vehicle topics leaves alone:
/// what shedding and solar charging learned stays (`m3-vehicle-data` I8).
#[inline(never)]
fn observe_readings(charger: &mut Charger) -> u16 {
    follow_schedule(charger);
    let (shedding, solar) = GRID_SETTINGS.lock(|s| s.get());
    charger.set_shedding(shedding);
    charger.set_solar(solar);
    let snapshot = MQTT_READINGS.snapshot();
    charger.observe_grid(
        snapshot.meter_rev,
        snapshot.configured,
        &snapshot.readings,
        snapshot.overrun_delay_s,
    );
    charger.observe_vehicle(snapshot.rev, snapshot.range_unit, &snapshot.readings);
    snapshot.configured
}

/// The screen wanted on the controller's display (`m4-controller-display` D7), before every
/// `poll_transmit` and `next_deadline_ms` of the turn: a level, nothing before the first one, and
/// the controller's own text once the `led` task has stopped making it. A plain function, so that
/// the copy stays on the stack.
#[inline(never)]
fn follow_screen(charger: &mut Charger) {
    let made = SCREEN.lock(Cell::get);
    if let Some(screen) = screen::in_force(made, now_ms()) {
        charger.set_screen(screen);
    }
}

/// `control` (core 1): one turn per wake, in the order of design D4.
#[embassy_executor::task]
pub async fn control_task(
    charger: &'static mut Charger,
    tx: UartTx<'static, Async>,
    rx: &'static RxPipe,
) -> ! {
    info!(
        "control: running on core {}",
        esp_hal::system::Cpu::current() as u32
    );
    let mut turn = Turn {
        charger,
        tx,
        next_publish_ms: 0,
        ticked_ms: 0,
        configured: 0,
        status_watch_until_ms: 0,
        status_served: 0,
        status_pending: None,
        status_answered: 0,
        #[cfg(feature = "test-hooks")]
        last_tx_ms: None,
    };
    // A due deadline already seen by one zero-wait turn (see step 10).
    let mut zero_wait: Option<u64> = None;
    let mut warned_stuck: Option<u64> = None;
    // Zero-wait turns in a row, and whether the cap below was ever logged.
    let mut zero_wait_run = 0u32;
    let mut warned_spin = false;
    let mut rx_buf = [0u8; RX_CHUNK];
    // Bytes the wait below already took from the pipe.
    let mut rx_len = 0usize;
    loop {
        // 0. The schedule, the shedding and solar settings, the grid and vehicle readings, before every
        // input call (`m2-grid-voltage` D2): one snapshot, called every turn (also with no reading
        // and on a rev change), so the link's `$SV` value and the load shedding cap are never
        // older than this turn.
        turn.configured = observe_readings(turn.charger);
        follow_screen(turn.charger);
        turn.installer_to_link();
        // 1-2. Inputs.
        if rx_len == 0 {
            rx_len = rx.try_read(&mut rx_buf).unwrap_or(0);
        }
        turn.feed(rx_buf.get(..rx_len).unwrap_or(&[])).await;
        rx_len = 0;
        turn.status_request().await;
        if now_ms() <= turn.status_watch_until_ms {
            turn.note_status();
        }
        // 3-5, with the console step after the commands (`m1-debug-console` D5).
        turn.commands().await;
        turn.console().await;
        turn.doorbell().await;
        turn.energy_read().await;
        // 6.
        turn.events();
        // 7. Swapped first, so a request is consumed by this publish even when it is also due.
        let requested = PUBLISH_REQ.swap(false, Ordering::AcqRel);
        let now = now_ms();
        if requested || now >= turn.next_publish_ms {
            turn.publish(now);
        }
        // 8. A completed turn (the watchdog feed and the flash owner rely on it, design D7, D9).
        CORE1_ALIVE.fetch_add(1, Ordering::Release);
        // 9. Test hooks: stall, hang or panic on request (design D13), after the turn is counted.
        #[cfg(feature = "test-hooks")]
        hook_step().await;

        // 10. Wait for bytes, a deadline or a core-0 wake. A deadline already due loops after a
        // yield, so `uart_rx` (same executor) is never starved. One that a whole turn's tick did
        // not consume (seen twice, the tick at or after it) is a link fault: it is left to the
        // publish period instead of spinning the core.
        let link_deadline = turn.charger.next_deadline_ms();
        #[cfg(feature = "test-hooks")]
        let link_deadline = crate::hooks::inject_deadline(link_deadline, now_ms());
        let stuck = link_deadline.filter(|&d| zero_wait == Some(d) && d <= turn.ticked_ms);
        if let Some(d) = stuck
            && warned_stuck.replace(d) != Some(d)
        {
            warn!("control: link deadline {} ms not consumed by the tick", d);
        }
        #[cfg(feature = "test-hooks")]
        if stuck.is_some() {
            crate::hooks::STUCK_TURNS.fetch_add(1, Ordering::Relaxed);
        }
        let mut deadline = link_deadline
            .filter(|_| stuck.is_none())
            .map_or(turn.next_publish_ms, |d| d.min(turn.next_publish_ms));
        let now = now_ms();
        if deadline <= now {
            zero_wait = link_deadline;
            if zero_wait_run < ZERO_WAIT_CAP {
                zero_wait_run += 1;
                embassy_futures::yield_now().await;
                continue;
            }
            // A due deadline that the detector above does not catch (one that moves with the
            // clock) would otherwise spin this turn for ever, which in the single-core layout
            // starves core 0 (design D16). Bytes and core-0 wakes still end this wait at once.
            #[cfg(feature = "test-hooks")]
            crate::hooks::ZERO_WAIT_CAPS.fetch_add(1, Ordering::Relaxed);
            if !warned_spin {
                warned_spin = true;
                warn!(
                    "control: {} zero-wait turns in a row, waiting {} ms",
                    ZERO_WAIT_CAP, ZERO_WAIT_PAUSE_MS
                );
            }
            deadline = now.saturating_add(ZERO_WAIT_PAUSE_MS);
        } else {
            zero_wait = stuck;
        }
        zero_wait_run = 0;
        if let Either3::First(n) =
            select3(rx.read(&mut rx_buf), until(deadline), CORE1_WAKE.wait()).await
        {
            rx_len = n;
        }
    }
}
