//! The values of the car that Nova reads over MQTT (change `m3-vehicle-data`, design D2, D3): when
//! each is available, and which one reaches a session limit. A comfort: nothing here raises a
//! current, opens a gate or starts a charge.
//!
//! Owner: the [`Charger`](super::Charger), single task, in RAM only. Two inputs: the readings of a
//! control turn ([`Vehicle::observe`]), then what the controller shows in that turn
//! ([`Vehicle::follow`]). The first runs before this turn's clock is read, so it judges no age: it
//! only compares receive times with the times of earlier turns.
use super::types::{LimitValue, VehicleStatus, VehicleValue, VEHICLE_MAX_AGE_S};
use crate::measurement::{Quantity, RangeUnit, RawReading, Received};

const MAX_AGE_MS: u64 = VEHICLE_MAX_AGE_S as u64 * 1000;
const FIRST: usize = Quantity::VehicleSoc.index();

/// The greatest plausible value, in thousandths; 0 is the lowest.
const fn max_milli(quantity: Quantity) -> i32 {
    match quantity {
        Quantity::VehicleRange => 2_000_000,
        Quantity::VehicleChargeTimeLeft => 604_800_000,
        // Percentages.
        _ => 100_000,
    }
}

/// The number of a message, in thousandths, if it is one and in range.
fn number(quantity: Quantity, reading: &RawReading) -> Option<i32> {
    let value = reading.value_milli().ok()?;
    (0..=max_milli(quantity)).contains(&value).then_some(value)
}

/// What a session limit may use of one value, in thousandths (design D3).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Track {
    /// The last number received, live or retained. While `live` is empty this is the value "known
    /// without it", whose repeat reaches nothing.
    last: Option<i32>,
    /// The last live number received later than the plug-in, from the first that was no repeat on.
    live: Option<i32>,
}

impl Track {
    /// Taking the same reading again changes nothing: the hand-off keeps the latest one, and each
    /// turn sees it.
    fn take(&mut self, value: i32, received: Received, plugged_in_at_ms: Option<u64>) {
        let live = match received {
            Received::Live { at_ms } => plugged_in_at_ms.is_some_and(|at| at_ms > at),
            Received::Retained { .. } => false,
        };
        if live && (self.live.is_some() || self.last != Some(value)) {
            self.live = Some(value);
        }
        self.last = Some(value);
    }
}

/// See the module documentation.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Vehicle {
    rev: u32,
    unit: RangeUnit,
    /// The latest message of each topic, in [`Quantity::VEHICLE`] order.
    readings: [Option<RawReading>; Quantity::VEHICLE.len()],
    soc: Track,
    range: Track,
    /// The control turn where presence became known present; `None` without a vehicle.
    plugged_in_at_ms: Option<u64>,
    /// The control turn where the charge started; `None` while none runs.
    charging_since_ms: Option<u64>,
}

impl Vehicle {
    /// The readings of one snapshot. A new `rev` drops all that was received before it.
    pub(super) fn observe(
        &mut self,
        rev: u32,
        unit: RangeUnit,
        readings: &[Option<RawReading>; Quantity::COUNT],
    ) {
        if (rev, unit) != (self.rev, self.unit) {
            *self = Vehicle {
                rev,
                unit,
                plugged_in_at_ms: self.plugged_in_at_ms,
                charging_since_ms: self.charging_since_ms,
                ..Vehicle::default()
            };
        }
        for (kept, quantity) in self.readings.iter_mut().zip(Quantity::VEHICLE) {
            *kept = readings[quantity.index()];
        }
        for (track, quantity) in [
            (&mut self.soc, Quantity::VehicleSoc),
            (&mut self.range, Quantity::VehicleRange),
        ] {
            let Some(reading) = readings[quantity.index()] else {
                continue;
            };
            // Anything but a number in range leaves both: it reaches and cancels nothing.
            if let Some(value) = number(quantity, &reading) {
                track.take(value, reading.received(), self.plugged_in_at_ms);
            }
        }
    }

    /// What the controller shows in the turn at `now_ms`. A message received in that very
    /// millisecond counts as before the plug-in, or before the start.
    pub(super) fn follow(&mut self, now_ms: u64, present: bool, charging: bool) {
        if !present {
            self.plugged_in_at_ms = None;
            self.soc.live = None;
            self.range.live = None;
        } else if self.plugged_in_at_ms.is_none() {
            self.plugged_in_at_ms = Some(now_ms);
        }
        if !charging {
            self.charging_since_ms = None;
        } else if self.charging_since_ms.is_none() {
            self.charging_since_ms = Some(now_ms);
        }
    }

    /// The car is at the target of `limit`, or beyond, by a live value of this plug-in. Never for a
    /// limit that counts, nor for a range in the other unit.
    pub(super) fn got_to(&self, limit: LimitValue) -> bool {
        let Some((quantity, target)) = self.needed(limit) else {
            return false;
        };
        let track = match quantity {
            Quantity::VehicleSoc => &self.soc,
            _ => &self.range,
        };
        track
            .live
            .is_some_and(|live| i64::from(live) >= i64::from(target) * 1000)
    }

    /// `limit` has what it needs to be set: the value of the car in its unit, for those that wait
    /// for one.
    pub(super) fn allows(&self, limit: LimitValue, now_ms: u64) -> bool {
        match limit {
            LimitValue::DurationS(_) | LimitValue::EnergyWh(_) => true,
            LimitValue::SocPct(_) | LimitValue::RangeKm(_) | LimitValue::RangeMi(_) => self
                .needed(limit)
                .is_some_and(|(quantity, _)| self.available(quantity, now_ms).is_some()),
        }
    }

    /// The value that `limit` waits for, and its target; `None` if none is read in its unit.
    fn needed(&self, limit: LimitValue) -> Option<(Quantity, u32)> {
        match (limit, self.unit) {
            (LimitValue::SocPct(target), _) => Some((Quantity::VehicleSoc, target)),
            (LimitValue::RangeKm(target), RangeUnit::Km)
            | (LimitValue::RangeMi(target), RangeUnit::Mi) => {
                Some((Quantity::VehicleRange, target))
            }
            _ => None,
        }
    }

    /// The latest message of a topic if it is a number in range, not too old: thousandths, and how
    /// it was received.
    fn available(&self, quantity: Quantity, now_ms: u64) -> Option<(i32, Received)> {
        let reading = self.readings[quantity.index() - FIRST]?;
        let received = reading.received();
        let (Received::Live { at_ms } | Received::Retained { at_ms }) = received;
        let value = number(quantity, &reading)?;
        (now_ms.saturating_sub(at_ms) <= MAX_AGE_MS).then_some((value, received))
    }

    fn whole(&self, quantity: Quantity, now_ms: u64) -> Option<VehicleValue> {
        let (value, received) = self.available(quantity, now_ms)?;
        Some(VehicleValue {
            value: value.unsigned_abs() / 1000,
            received_at_ms: match received {
                Received::Live { at_ms } => Some(at_ms),
                Received::Retained { .. } => None,
            },
        })
    }

    /// The end of the charge that the car told since it started; `None` once it is past.
    fn charge_ends_at_ms(&self, now_ms: u64) -> Option<u64> {
        let since_ms = self.charging_since_ms?;
        let (left_ms, received) = self.available(Quantity::VehicleChargeTimeLeft, now_ms)?;
        match received {
            Received::Live { at_ms } if at_ms > since_ms => {
                Some(at_ms.saturating_add(u64::from(left_ms.unsigned_abs())))
                    .filter(|end| *end > now_ms)
            }
            _ => None,
        }
    }

    pub(super) fn status(&self, now_ms: u64) -> VehicleStatus {
        VehicleStatus {
            range_unit: self.unit,
            soc_pct: self.whole(Quantity::VehicleSoc, now_ms),
            range: self.whole(Quantity::VehicleRange, now_ms),
            charge_ends_at_ms: self.charge_ends_at_ms(now_ms),
            charge_limit_pct: self.whole(Quantity::VehicleChargeLimit, now_ms),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::measurement::PayloadError;

    const SOC: Quantity = Quantity::VehicleSoc;
    const LEFT: Quantity = Quantity::VehicleChargeTimeLeft;
    const EIGHTY: LimitValue = LimitValue::SocPct(80);
    const DAY_MS: u64 = 86_400_000;

    fn observe(vehicle: &mut Vehicle, quantity: Quantity, reading: RawReading) {
        let mut readings = [None; Quantity::COUNT];
        readings[quantity.index()] = Some(reading);
        vehicle.observe(1, RangeUnit::Km, &readings);
    }

    fn live(vehicle: &mut Vehicle, quantity: Quantity, value: i32, at_ms: u64) {
        let reading = RawReading::for_test(Ok(value * 1000), false, at_ms);
        observe(vehicle, quantity, reading);
    }

    fn plugged_in(at_ms: u64) -> Vehicle {
        let mut vehicle = Vehicle::default();
        vehicle.follow(at_ms, true, false);
        vehicle
    }

    #[test]
    fn the_state_is_136_bytes_at_most() {
        assert!(core::mem::size_of::<Vehicle>() <= 136);
    }

    #[test]
    fn available_for_a_day_to_the_millisecond() {
        for retained in [false, true] {
            let mut vehicle = Vehicle::default();
            let reading = RawReading::for_test(Ok(62_000), retained, 1_000);
            observe(&mut vehicle, SOC, reading);
            assert!(vehicle.allows(EIGHTY, 1_000 + DAY_MS));
            assert!(!vehicle.allows(EIGHTY, 1_001 + DAY_MS));
            assert_eq!(vehicle.status(1_000 + DAY_MS + 1_000).soc_pct, None);
            // Decoded after the clock of this turn was read.
            assert!(vehicle.allows(EIGHTY, 0));
        }
    }

    #[test]
    fn ages_and_ends_saturate_near_the_end_of_the_clock() {
        let mut vehicle = Vehicle::default();
        vehicle.follow(u64::MAX - 10_000, true, true);
        live(&mut vehicle, SOC, 90, u64::MAX - 5_000);
        assert!(vehicle.got_to(EIGHTY));
        let status = vehicle.status(u64::MAX);
        assert_eq!(status.soc_pct.unwrap().age_s(u64::MAX), Some(5));
        assert_eq!(status.soc_pct.unwrap().age_s(0), Some(0));
        live(&mut vehicle, LEFT, 604_800, u64::MAX - 5_000);
        let status = vehicle.status(u64::MAX - 4_000);
        assert_eq!(status.charge_ends_at_ms, Some(u64::MAX));
        assert_eq!(status.charge_time_left_s(u64::MAX - 4_000), Some(4));
        assert_eq!(vehicle.status(u64::MAX).charge_ends_at_ms, None);
        assert!(!vehicle.allows(EIGHTY, u64::MAX), "the cell is empty now");
    }

    #[test]
    fn an_age_told_late_stays_within_a_day() {
        let value = VehicleValue {
            value: 62,
            received_at_ms: Some(0),
        };
        assert_eq!(value.age_s(u64::MAX), Some(VEHICLE_MAX_AGE_S));
    }

    /// Before, at and after the turn of the plug-in, whether the message is seen in that turn or in
    /// the next one.
    #[test]
    fn only_a_message_later_than_the_plug_in_reaches_a_limit() {
        for (at_ms, counts) in [(999, false), (1_000, false), (1_001, true)] {
            let mut vehicle = plugged_in(1_000);
            live(&mut vehicle, SOC, 90, at_ms);
            assert_eq!(vehicle.got_to(EIGHTY), counts, "at {at_ms}");
        }
        let mut vehicle = Vehicle::default();
        live(&mut vehicle, SOC, 90, 1_000);
        vehicle.follow(1_000, true, false);
        // The hand-off keeps it: every turn sees it again.
        live(&mut vehicle, SOC, 90, 1_000);
        assert!(!vehicle.got_to(EIGHTY));
        live(&mut vehicle, SOC, 90, 2_000);
        assert!(!vehicle.got_to(EIGHTY), "a repeat");
        live(&mut vehicle, SOC, 85, 3_000);
        assert!(vehicle.got_to(EIGHTY));
    }

    #[test]
    fn a_plug_in_forgets_the_live_value_and_keeps_it_as_known() {
        let mut vehicle = plugged_in(1_000);
        live(&mut vehicle, SOC, 90, 2_000);
        assert!(vehicle.got_to(EIGHTY));
        vehicle.follow(3_000, false, false);
        assert!(!vehicle.got_to(EIGHTY));
        vehicle.follow(4_000, true, false);
        live(&mut vehicle, SOC, 90, 5_000);
        assert!(!vehicle.got_to(EIGHTY));
    }

    #[test]
    fn nothing_but_a_live_number_in_range_moves_the_live_value() {
        let mut vehicle = plugged_in(0);
        live(&mut vehicle, SOC, 90, 1);
        for reading in [
            RawReading::for_test(Ok(10_000), true, 2),
            RawReading::for_test(Err(PayloadError::NotANumber), false, 3),
            RawReading::for_test(Ok(100_001), false, 4),
            RawReading::for_test(Ok(-1), false, 5),
        ] {
            observe(&mut vehicle, SOC, reading);
            assert!(vehicle.got_to(EIGHTY), "{reading:?}");
        }
        live(&mut vehicle, SOC, 10, 6);
        assert!(!vehicle.got_to(EIGHTY));
    }

    #[test]
    fn a_store_forgets_all_but_the_plug_in() {
        let mut vehicle = plugged_in(1_000);
        live(&mut vehicle, SOC, 90, 2_000);
        vehicle.observe(2, RangeUnit::Km, &[None; Quantity::COUNT]);
        assert!(!vehicle.got_to(EIGHTY) && !vehicle.allows(EIGHTY, 2_000));
        let mut readings = [None; Quantity::COUNT];
        readings[SOC.index()] = Some(RawReading::for_test(Ok(90_000), false, 1_000));
        vehicle.observe(2, RangeUnit::Km, &readings);
        assert!(!vehicle.got_to(EIGHTY), "not later than the plug-in");
    }

    #[test]
    fn the_time_left_needs_a_live_message_of_this_charge() {
        let mut vehicle = plugged_in(0);
        live(&mut vehicle, LEFT, 3_600, 1_000);
        assert_eq!(vehicle.status(1_000).charge_ends_at_ms, None);
        vehicle.follow(1_000, true, true);
        assert_eq!(vehicle.status(2_000).charge_ends_at_ms, None, "too early");
        observe(
            &mut vehicle,
            LEFT,
            RawReading::for_test(Ok(3_600_000), true, 1_500),
        );
        assert_eq!(vehicle.status(2_000).charge_ends_at_ms, None, "retained");
        live(&mut vehicle, LEFT, 3_600, 2_000);
        let status = vehicle.status(2_000);
        assert_eq!(status.charge_time_left_s(122_000), Some(3_480));
        assert_eq!(status.charge_time_left_s(122_001), Some(3_479));
        assert_eq!(status.charge_time_left_s(3_601_001), None);
        assert_eq!(vehicle.status(3_602_000).charge_ends_at_ms, None);
        vehicle.follow(3_000, true, false);
        vehicle.follow(4_000, true, true);
        assert_eq!(
            vehicle.status(4_000).charge_ends_at_ms,
            None,
            "paused since"
        );
    }
}
