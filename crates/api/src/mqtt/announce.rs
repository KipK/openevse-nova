//! When the announcements of [`super::discovery`] are published (change `m3-mqtt-discovery`, design
//! D5, D6).
//!
//! A **pass** writes every entity under each of its platforms: its announcement under the one that
//! holds it, an empty message under the other and for an entity that does not apply. It starts once
//! the optional subscriptions are answered, on a live `online` on `homeassistant/status`, and when
//! the options or the installer maximum change; at most one in [`PASS_INTERVAL_MS`]. A session that
//! ends loses its pass, and the next one starts a whole one.
//!
//! Order of the caller, in a session:
//! 1. [`Pass::new`] with the two options of the settings the session runs on;
//! 2. [`Pass::subscriptions_answered`] once no optional subscription is left to ask or waiting
//!    (also when there was none);
//! 3. [`Pass::home_assistant_status`] for each message on `homeassistant/status`;
//! 4. each loop turn, [`Pass::repeat_due`]: `true` publishes the state again
//!    ([`super::publish::Scheduler::repeat`]);
//! 5. each observation for the state topics takes [`Pass::current_limit_max_ma`];
//! 6. when the task may publish, [`Pass::next_step`], then [`Pass::write`] as the payload of that
//!    step, **retained**, on [`Step::topic`].
//!
//! [`Announced`] outlives the sessions.

use core::fmt::{self, Write};

use super::discovery::{
    config_topic, write_config, Choices, Component, ConfigTopic, Device, EntityRow, ENTITIES,
};
use super::publish::{Cond, Observation};

/// Least time between the starts of two passes.
pub const PASS_INTERVAL_MS: u64 = 10_000;
/// The state is published again at the end of a pass and once more this long after: Home Assistant
/// subscribes to a value only once it has processed the entity, and values are not retained.
pub const SECOND_REPEAT_MS: u64 = 10_000;

/// Two steps per row, one for each platform it may have.
const END: u8 = (2 * ENTITIES.len()) as u8;
const IDLE: u8 = u8::MAX;

/// What a pass leaves to the next sessions. Owner: the MQTT task, for its whole life.
#[derive(Clone, Copy, Debug, Default)]
pub struct Announced {
    /// The wrapping time in ms of the start of the last pass, never 0; 0 before the first.
    started_ms: u32,
    /// Announcements may be on the broker: turning the option off then removes them (D6). In RAM
    /// only.
    owed: bool,
}

impl Announced {
    pub const fn new() -> Self {
        Announced {
            started_ms: 0,
            owed: false,
        }
    }

    /// The stored option "Home Assistant", whenever it is read: before a session, too, since what
    /// an earlier run announced must go when it is turned off.
    pub fn stored(&mut self, home_assistant: bool) {
        self.owed |= home_assistant;
    }
}

// The one is in static RAM, the other in the session future: both budgets are tight (design D8).
const _: () = assert!(core::mem::size_of::<Announced>() == 8);
const _: () = assert!(core::mem::size_of::<Pass>() <= 32);

/// One publish of a pass.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Step {
    row: u8,
    pub component: Component,
    /// `false`: the empty message, which removes.
    pub message: bool,
}

impl Step {
    pub fn row(self) -> &'static EntityRow {
        &ENTITIES[usize::from(self.row)]
    }

    pub fn topic(self, mac: [u8; 6]) -> ConfigTopic {
        config_topic(self.row(), self.component, mac)
    }
}

/// What the table of a pass is made from: a change starts another.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Inputs {
    choices: Choices,
    solar: bool,
    shedding: bool,
    schedule: bool,
}

impl Inputs {
    fn of(o: &Observation) -> Inputs {
        let solar = o.applies(Cond::Solar);
        let schedule = o.applies(Cond::Schedule);
        Inputs {
            choices: Choices {
                installer_max_ma: o.installer_max_ma(),
                // As the web page: the option on, or the mode in force.
                solar: solar || o.mode() == "solar",
                scheduled: schedule || o.mode() == "scheduled",
            },
            solar,
            shedding: o.applies(Cond::Shedding),
            schedule,
        }
    }

    fn applies(self, cond: Cond) -> bool {
        match cond {
            Cond::Always => true,
            Cond::Solar => self.solar,
            Cond::Shedding => self.shedding,
            Cond::Schedule => self.schedule,
            Cond::SolarOrShedding => self.solar || self.shedding,
        }
    }
}

/// The passes of one session.
#[derive(Debug)]
pub struct Pass {
    /// The option "Home Assistant"; off, a pass only removes.
    announce: bool,
    commands: bool,
    ready: bool,
    requested: bool,
    /// The last step given was one of a pass, as far as [`Pass::next_step`] knows.
    step_went_last: bool,
    /// The next step of the running pass, [`END`] after its last one, or [`IDLE`].
    next: u8,
    /// Of the running or last pass; `None` before the first.
    inputs: Option<Inputs>,
    /// The maximum of the current limit last announced; `u32::MAX` while no number holds it.
    max_ma: u32,
    /// Repetitions of the state still owed, the next one at `repeat_ms`.
    repeats: u8,
    repeat_ms: u32,
}

impl Pass {
    pub const fn new(home_assistant: bool, accept_commands: bool) -> Self {
        Pass {
            announce: home_assistant,
            commands: accept_commands,
            ready: false,
            requested: false,
            step_went_last: false,
            next: IDLE,
            inputs: None,
            // Until the first pass, the broker may hold a number with any maximum (INV7).
            max_ma: if home_assistant && accept_commands {
                0
            } else {
                u32::MAX
            },
            repeats: 0,
            repeat_ms: 0,
        }
    }

    pub fn subscriptions_answered(&mut self) {
        self.ready = true;
    }

    /// A message on `homeassistant/status`: a live `online` asks for a pass. A retained one is
    /// from before the subscription.
    pub fn home_assistant_status(&mut self, payload: &[u8], retained: bool) {
        self.requested |= !retained && payload == b"online";
    }

    /// For [`Observation::current_limit_max_ma`] (INV7).
    pub fn current_limit_max_ma(&self) -> Option<u32> {
        (self.max_ma != u32::MAX).then_some(self.max_ma)
    }

    /// A pass runs and has a step left.
    pub fn under_way(&self) -> bool {
        self.next < END
    }

    /// The step to publish now, starting a pass when one is due.
    ///
    /// Asked once for each message the task may publish, after `status` and a refusal. `other_due`:
    /// a value is due, and is published if this gives nothing. Then a step never follows another
    /// one: a pass takes one message in two at most, and the values keep coming.
    pub fn next_step(
        &mut self,
        announced: &mut Announced,
        now_ms: u64,
        o: &Observation,
        other_due: bool,
    ) -> Option<Step> {
        let now = now_ms as u32;
        if self.next == END {
            // Asked again, so the last message went out.
            self.next = IDLE;
            announced.owed &= self.announce;
            self.repeats = 2;
            self.repeat_ms = now;
        }
        if self.next == IDLE {
            let inputs = Inputs::of(o);
            let wanted = self.requested || self.inputs != Some(inputs);
            let spaced = announced.started_ms == 0
                || u64::from(now.wrapping_sub(announced.started_ms)) >= PASS_INTERVAL_MS;
            if !(self.ready && wanted && spaced && (self.announce || announced.owed)) {
                return None;
            }
            self.requested = false;
            self.step_went_last = false;
            self.inputs = Some(inputs);
            announced.started_ms = now.max(1);
            self.next = 0;
        }
        if self.step_went_last && other_due {
            self.step_went_last = false;
            return None;
        }
        let inputs = self.inputs?;
        while self.next < END {
            let (index, second) = (self.next / 2, self.next % 2 == 1);
            self.next += 1;
            let row = &ENTITIES[usize::from(index)];
            let read = row.read_component();
            let component = if second {
                row.write_component().filter(|w| Some(*w) != read)
            } else {
                read
            };
            let Some(component) = component else {
                continue;
            };
            let holds = row.component_for(self.commands, inputs.choices.installer_max_ma);
            self.step_went_last = true;
            return Some(Step {
                row: index,
                component,
                message: self.announce && holds == Some(component) && inputs.applies(row.cond),
            });
        }
        None
    }

    /// The payload of `step`, nothing for one that removes. An error is one of `w`: the message is
    /// to be skipped.
    pub fn write(&mut self, step: Step, device: &Device<'_>, w: &mut dyn Write) -> fmt::Result {
        if !step.message {
            return Ok(());
        }
        let row = step.row();
        let choices = self.inputs.unwrap_or_default().choices;
        write_config(row, step.component, device, choices, w)?;
        // Only once it is written: a message that is skipped changes no range.
        if row.is_current_limit() {
            self.max_ma = match step.component {
                Component::Number => choices.installer_max_ma,
                _ => u32::MAX,
            };
        }
        Ok(())
    }

    /// Whether the state is to be published again now.
    pub fn repeat_due(&mut self, now_ms: u64) -> bool {
        let now = now_ms as u32;
        if self.repeats == 0 || (now.wrapping_sub(self.repeat_ms) as i32) < 0 {
            return false;
        }
        self.repeats -= 1;
        self.repeat_ms = now.wrapping_add(SECOND_REPEAT_MS as u32);
        true
    }
}
