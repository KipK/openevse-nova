//! The values of the car, as core 0 hands them over, and what they may do as it must be (change
//! `m3-vehicle-data`, design D2 and D3): from the messages that a control turn saw, the stores, the
//! published presence and the commands, never from what the core keeps.
use evse_core::charger::{Charger, EnergyCounters, LimitValue, VehicleStatus};
use evse_core::measurement::{parse_raw, PayloadError, Quantity, RangeUnit, RawReading};

const DAY_MS: u64 = 86_400_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Message {
    pub quantity: Quantity,
    pub at_ms: u64,
    pub retained: bool,
    /// Thousandths.
    pub value: Result<i32, PayloadError>,
}

impl Message {
    fn reading(&self) -> RawReading {
        if self.retained {
            RawReading::retained(self.value, self.at_ms)
        } else {
            RawReading::live(self.value, self.at_ms)
        }
    }

    /// Its number, if it has one in range.
    pub fn number(&self) -> Option<i32> {
        let most = match self.quantity {
            Quantity::VehicleSoc | Quantity::VehicleChargeLimit => 100,
            Quantity::VehicleRange => 2_000,
            Quantity::VehicleChargeTimeLeft => 604_800,
            q => panic!("not of the car: {q:?}"),
        };
        self.value.ok().filter(|v| (0..=most * 1_000).contains(v))
    }
}

#[derive(Clone, Debug)]
pub struct Vehicle {
    /// What core 0 has: the last message of each topic since the last store.
    rev: u32,
    unit: RangeUnit,
    cells: [Option<Message>; Quantity::COUNT],
    /// What core 1 was given: every message that a turn saw since the last store it knows.
    seen_rev: u32,
    seen_unit: RangeUnit,
    seen: Vec<Message>,
    plugged_in_at_ms: Option<u64>,
    plug_ins: u32,
}

impl Default for Vehicle {
    fn default() -> Self {
        Vehicle {
            rev: 1,
            unit: RangeUnit::Km,
            cells: [None; Quantity::COUNT],
            seen_rev: 0,
            seen_unit: RangeUnit::Km,
            seen: Vec::new(),
            plugged_in_at_ms: None,
            plug_ins: 0,
        }
    }
}

/// The value that a limit waits for, the unit it needs, its target; `None` for one that counts.
fn waits_for(limit: LimitValue) -> Option<(Quantity, Option<RangeUnit>, u32)> {
    match limit {
        LimitValue::DurationS(_) | LimitValue::EnergyWh(_) => None,
        LimitValue::SocPct(pct) => Some((Quantity::VehicleSoc, None, pct)),
        LimitValue::RangeKm(km) => Some((Quantity::VehicleRange, Some(RangeUnit::Km), km)),
        LimitValue::RangeMi(mi) => Some((Quantity::VehicleRange, Some(RangeUnit::Mi), mi)),
    }
}

pub fn is_by_the_car(limit: LimitValue) -> bool {
    waits_for(limit).is_some()
}

impl Vehicle {
    /// A message, taken by the next control turn.
    pub fn message(&mut self, message: Message) {
        self.cells[message.quantity.index()] = Some(message);
    }

    /// The same, from its payload.
    pub fn tells(&mut self, quantity: Quantity, payload: &str, retained: bool, at_ms: u64) {
        self.message(Message {
            quantity,
            at_ms,
            retained,
            value: parse_raw(payload.as_bytes()),
        });
    }

    /// Settings of MQTT, of the measurements or of the vehicle were stored.
    pub fn store(&mut self, unit: RangeUnit) {
        self.rev += 1;
        self.unit = unit;
        self.cells = [None; Quantity::COUNT];
    }

    pub fn unit(&self) -> RangeUnit {
        self.unit
    }

    /// The last message of a topic, given to core 1 or not.
    pub fn latest(&self, quantity: Quantity) -> Option<Message> {
        self.cells[quantity.index()]
    }

    /// Nova starts again: its memory is empty, the settings are the same.
    pub fn restart(&mut self) {
        *self = Vehicle {
            unit: self.unit,
            ..Vehicle::default()
        };
    }

    /// The start of a control turn.
    pub fn hand_over(&mut self, ch: &mut Charger) {
        let readings = self.cells.map(|cell| cell.map(|m| m.reading()));
        ch.observe_vehicle(self.rev, self.unit, &readings);
        if self.seen_rev != self.rev {
            self.seen_rev = self.rev;
            self.seen_unit = self.unit;
            self.seen.clear();
        }
        for message in self.cells.into_iter().flatten() {
            if self.last_seen(message.quantity) != Some(message) {
                self.seen.push(message);
            }
        }
    }

    fn last_seen(&self, quantity: Quantity) -> Option<Message> {
        let mut of_the_topic = self.seen.iter().rev().filter(|m| m.quantity == quantity);
        of_the_topic.next().copied()
    }

    /// After every call into the charger. The plug-in is the turn where presence becomes known
    /// present.
    pub fn follow(&mut self, ch: &Charger, now_ms: u64) {
        let EnergyCounters {
            presence, plug_ins, ..
        } = ch.state(now_ms).energy;
        let again = std::mem::replace(&mut self.plug_ins, plug_ins) != plug_ins;
        if presence != Some(true) {
            self.plugged_in_at_ms = None;
        } else if again || self.plugged_in_at_ms.is_none() {
            self.plugged_in_at_ms = Some(now_ms);
        }
        self.check_status(&ch.vehicle_status(now_ms), now_ms);
    }

    fn check_status(&self, status: &VehicleStatus, now_ms: u64) {
        assert_eq!(status.range_unit, self.seen_unit, "at {now_ms}");
        for (quantity, value) in [
            (Quantity::VehicleSoc, status.soc_pct),
            (Quantity::VehicleRange, status.range),
            (Quantity::VehicleChargeLimit, status.charge_limit_pct),
        ] {
            let expected = self.available(quantity, now_ms).map(|(message, value)| {
                let at_ms = (!message.retained).then_some(message.at_ms);
                (value as u32 / 1_000, at_ms)
            });
            assert_eq!(
                value.map(|v| (v.value, v.received_at_ms)),
                expected,
                "{quantity:?} at {now_ms}"
            );
        }
    }

    /// D2: the last message is a number in range, at most a day old.
    fn available(&self, quantity: Quantity, now_ms: u64) -> Option<(Message, i32)> {
        let message = self.last_seen(quantity)?;
        let value = message.number()?;
        (now_ms.saturating_sub(message.at_ms) <= DAY_MS).then_some((message, value))
    }

    /// D3, the table to the letter: "live", worked out again from every message.
    pub fn live_milli(&self, quantity: Quantity) -> Option<i32> {
        let plug_in_ms = self.plugged_in_at_ms?;
        let (mut known, mut live) = (None, None);
        for message in self.seen.iter().filter(|m| m.quantity == quantity) {
            let Some(value) = message.number() else {
                continue;
            };
            let later = message.at_ms > plug_in_ms;
            if !later {
                known = Some(value);
            } else if message.retained {
                known = if live.is_none() { Some(value) } else { known };
            } else if live.is_some() || known != Some(value) {
                live = Some(value);
            }
        }
        live
    }

    fn reads(&self, unit: Option<RangeUnit>) -> bool {
        unit.is_none_or(|unit| unit == self.seen_unit)
    }

    /// The car got to the target of `limit`. `false` for one that counts.
    pub fn got_to(&self, limit: LimitValue) -> bool {
        waits_for(limit).is_some_and(|(quantity, unit, target)| {
            let live = self.live_milli(quantity);
            self.reads(unit) && live.is_some_and(|live| live as i64 >= i64::from(target) * 1_000)
        })
    }

    /// The value of a limit by the car is available, in its unit.
    pub fn allows(&self, limit: LimitValue, now_ms: u64) -> bool {
        waits_for(limit).is_some_and(|(quantity, unit, _)| {
            self.reads(unit) && self.available(quantity, now_ms).is_some()
        })
    }
}
