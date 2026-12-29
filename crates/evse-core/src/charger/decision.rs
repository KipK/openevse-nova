//! Who decides whether the car charges (change `m2-schedule-boost`, design D1, D7): the table
//! [`decide`], the schedule read at the present minute, and Boost.
//!
//! Owner: the [`Charger`](super::Charger), single task. Nothing here is stored nor counts edges: the
//! same time, schedule and session give the same answer after any past (INV6). Times are passed in.
use core::num::NonZeroU64;

use super::energy::Session;
use super::types::{BoostView, Mode, Rejected, ScheduleStatus, BOOST_MAX_S, BOOST_MIN_S};
use crate::schedule::{in_force_and_next_change, local_time, Schedule};

/// Who decides in a control turn. The caps and the other gates apply whoever it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Decision {
    /// As in mode Normal: neither a solar cap nor the schedule gate. Mode Off too, which has its
    /// own gate.
    Full,
    /// The short charge at plug-in (`m3-disable-while-paused` D7), in place of `Sun` or `Wait`: as
    /// `Full`, with its own ceiling on the target.
    Short,
    /// The solar cap.
    Sun,
    /// The schedule gate is closed.
    Wait,
}

/// What mode Scheduled knows of the present instant.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Scheduled {
    /// The schedule is on, with a slot and a zone.
    pub on: bool,
    /// In force: `false` during the random delay of a start, and while the time is unknown.
    pub in_slot: bool,
    pub goal_reached: bool,
    /// The sun may decide outside the slots: the option, with solar charging enabled.
    pub sun: bool,
}

/// The table of design D1.
pub(super) fn decide(mode: Mode, boost: bool, schedule: Scheduled) -> Decision {
    match mode {
        Mode::Off | Mode::Normal => Decision::Full,
        _ if boost => Decision::Full,
        Mode::Solar => Decision::Sun,
        // Both a mode Scheduled and a schedule turned off were accepted at once (D8): nothing
        // charges, the sun included.
        Mode::Scheduled if !schedule.on => Decision::Wait,
        Mode::Scheduled if schedule.in_slot && !schedule.goal_reached => Decision::Full,
        Mode::Scheduled if schedule.sun => Decision::Sun,
        Mode::Scheduled => Decision::Wait,
    }
}

/// What the slots say of one minute.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Minute {
    /// Minutes since 1970, UTC.
    unix_min: u32,
    in_slot: bool,
    now_minute: u16,
    next_minute: Option<u32>,
}

/// The schedule as core 0 gives it, and the slots at the present minute.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Slotted {
    schedule: Schedule,
    /// Worked out once a minute, the change ahead less often: [`in_force_and_next_change`] judges
    /// hundreds of instants. Offsets, edges and delays are whole minutes, so the answer holds for
    /// all of it. `None`: schedule off, or no time.
    minute: Option<Minute>,
    /// Times the change ahead was worked out.
    #[cfg(test)]
    walks: u32,
}

impl Slotted {
    pub(super) fn set(&mut self, schedule: Schedule) {
        if self.schedule != schedule {
            self.schedule = schedule;
            self.minute = None;
        }
    }

    /// On, with what the slots need.
    pub(super) fn on(&self) -> bool {
        let s = &self.schedule;
        s.enabled && s.zone.is_some() && !s.slots.as_slice().is_empty()
    }

    /// Reads the slots at `unix_s`, `None` while the time is unknown.
    pub(super) fn follow(&mut self, unix_s: Option<u64>, seed: u32) {
        let zone = self.schedule.zone.filter(|_| self.on());
        let (Some(unix_s), Some(zone)) = (unix_s, zone) else {
            self.minute = None;
            return;
        };
        let unix_min = u32::try_from(unix_s / 60).unwrap_or(u32::MAX);
        if self.minute.is_some_and(|m| m.unix_min == unix_min) {
            return;
        }
        let now_minute = local_time(unix_s, &zone).week_minute();
        // The next minute of the same week, without a clock change and with the change still
        // ahead: it is the same one, and so is what is in force.
        let kept = self.minute.filter(|m| {
            m.unix_min.saturating_add(1) == unix_min
                && m.now_minute + 1 == now_minute
                && m.next_minute
                    .is_some_and(|next| next > u32::from(now_minute))
        });
        let (in_slot, next_minute) = match kept {
            Some(m) => (m.in_slot, m.next_minute),
            None => {
                #[cfg(test)]
                {
                    self.walks += 1;
                }
                // Once for both answers: at an edge, one search more than without a window.
                in_force_and_next_change(
                    unix_s,
                    &zone,
                    &self.schedule.slots,
                    self.schedule.random_start_min,
                    seed,
                )
            }
        };
        self.minute = Some(Minute {
            unix_min,
            in_slot,
            now_minute,
            next_minute,
        });
    }

    /// Compared at each turn, never latched: a higher goal or the next car starts again.
    fn goal_reached(&self, session: Option<Session>) -> bool {
        let goal_wh = self.schedule.goal_wh.filter(|_| self.on());
        goal_wh.is_some_and(|goal| session.is_some_and(|s| s.energy_wh >= goal))
    }

    /// The facts for [`decide`], as of the last [`Slotted::follow`].
    pub(super) fn now(&self, session: Option<Session>, solar_enabled: bool) -> Scheduled {
        Scheduled {
            on: self.on(),
            in_slot: self.minute.is_some_and(|m| m.in_slot),
            goal_reached: self.goal_reached(session),
            sun: self.schedule.sun_outside && solar_enabled,
        }
    }

    pub(super) fn status(&self, session: Option<Session>) -> ScheduleStatus {
        ScheduleStatus {
            in_slot: self.minute.map(|m| m.in_slot),
            goal_reached: self.goal_reached(session),
            now_minute: self.minute.map(|m| m.now_minute),
            next_minute: self.minute.and_then(|m| m.next_minute),
        }
    }
}

/// A Boost that runs (design D7): when it ends on the charger's clock, `u64::MAX` for one that only
/// the departure of the vehicle ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Boost(NonZeroU64);

impl Boost {
    pub(super) fn check(duration_s: Option<u32>) -> Result<(), Rejected> {
        match duration_s {
            None | Some(BOOST_MIN_S..=BOOST_MAX_S) => Ok(()),
            Some(_) => Err(Rejected::DurationOutOfRange {
                min_s: BOOST_MIN_S,
                max_s: BOOST_MAX_S,
            }),
        }
    }

    /// A checked duration, from now.
    pub(super) fn starting(now_ms: u64, duration_s: Option<u32>) -> Boost {
        let until_ms = duration_s.map_or(u64::MAX, |s| super::after(now_ms, u64::from(s) * 1000));
        Boost(NonZeroU64::new(until_ms).unwrap_or(NonZeroU64::MAX))
    }

    pub(super) fn runs(self, now_ms: u64) -> bool {
        now_ms < self.0.get()
    }

    pub(super) fn view(self) -> BoostView {
        BoostView {
            until_ms: Some(self.0.get()).filter(|until| *until != u64::MAX),
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use crate::schedule::{Change, Slot, Slots, Summer, Zone, ZoneName};

    /// The table of design D1, row by row, for every value of the facts.
    #[test]
    fn who_decides() {
        let mut met = [0; 4];
        for bits in 0u8..32 {
            let bit = |n: u8| bits >> n & 1 == 1;
            let boost = bit(0);
            let s = Scheduled {
                on: bit(1),
                in_slot: bit(2),
                goal_reached: bit(3),
                sun: bit(4),
            };
            assert_eq!(decide(Mode::Normal, boost, s), Decision::Full);
            assert_eq!(decide(Mode::Off, boost, s), Decision::Full);
            let solar = if boost { Decision::Full } else { Decision::Sun };
            assert_eq!(decide(Mode::Solar, boost, s), solar);
            let scheduled = match (boost, s.on, s.in_slot, s.goal_reached, s.sun) {
                (true, ..) | (_, true, true, false, _) => Decision::Full,
                (_, true, _, _, true) => Decision::Sun,
                _ => Decision::Wait,
            };
            assert_eq!(decide(Mode::Scheduled, boost, s), scheduled, "{s:?}");
            met[scheduled as usize] += 1;
        }
        // Never `Short`: that one is the charger's.
        assert_eq!(met, [18, 0, 3, 11]);
    }

    fn slotted() -> Slotted {
        let slot = Slot {
            days: 0x7f,
            start_minute: 60,
            end_minute: 120,
        };
        let mut slotted = Slotted::default();
        slotted.set(Schedule {
            enabled: true,
            slots: Slots::new(&[slot]).unwrap(),
            sun_outside: false,
            goal_wh: Some(10_000),
            random_start_min: 0,
            zone: Some(Zone {
                name: ZoneName::new("UTC").unwrap(),
                offset_min: 0,
                summer: None,
            }),
        });
        slotted
    }

    impl Slotted {
        /// The minute of Monday at which the slot of 01:00 is in force.
        fn opens_after(&self, monday: u64, seed: u32) -> u32 {
            let mut anew = *self;
            (60..120)
                .find(|m| {
                    anew.minute = None;
                    anew.follow(Some(monday + u64::from(*m) * 60), seed);
                    anew.minute.is_some_and(|m| m.in_slot)
                })
                .expect("in force")
        }
    }

    #[test]
    fn a_changed_schedule_forgets_the_minute() {
        // A Monday, 01:00:05.
        let monday = 1_798_419_605;
        let mut s = slotted();
        s.follow(Some(monday), 0);
        let status = s.status(None);
        assert_eq!(
            (status.in_slot, status.now_minute, status.next_minute),
            (Some(true), Some(60), Some(120))
        );
        let mut later = s.schedule;
        later.slots = Slots::new(&[Slot {
            days: 0x7f,
            start_minute: 61,
            end_minute: 120,
        }])
        .unwrap();
        s.set(later);
        s.follow(Some(monday), 0);
        let status = s.status(None);
        assert_eq!(
            (status.in_slot, status.next_minute),
            (Some(false), Some(61))
        );
        // The time is lost: no answer is kept.
        s.follow(None, 0);
        assert_eq!(s.status(None).in_slot, None);
    }

    /// Followed minute by minute over both clock changes of Paris, as worked out anew.
    #[test]
    fn the_edge_ahead_is_the_one_of_the_minute() {
        let change = |month, minute| Change {
            month,
            week: 5,
            weekday: 7,
            minute,
        };
        let slot = |days, start_minute, end_minute| Slot {
            days,
            start_minute,
            end_minute,
        };
        let mut s = slotted();
        s.schedule.zone = Some(Zone {
            name: ZoneName::new("Europe/Paris").unwrap(),
            offset_min: 60,
            summer: Some(Summer {
                offset_min: 120,
                start: change(3, 120),
                end: change(10, 180),
            }),
        });
        // Sunday 02:10 to 02:50 is inside the missing hour, then inside the repeated one.
        let slots = [slot(0x40, 130, 170), slot(0x15, 1_320, 360)];
        s.schedule.slots = Slots::new(&slots).unwrap();
        // Monday 22 March and Monday 25 October 2027, UTC.
        for (window, seed) in [(0, 0), (45, 7), (60, 0x12_3456)] {
            s.schedule.random_start_min = window;
            for monday in [1_805_673_600, 1_824_422_400] {
                s.minute = None;
                for minute in 0..15 * 1_440 {
                    let unix_s = monday + minute * 60;
                    let mut anew = Slotted { minute: None, ..s };
                    s.follow(Some(unix_s), seed);
                    anew.follow(Some(unix_s), seed);
                    assert_eq!(s.minute, anew.minute, "{window} {unix_s}");
                }
            }
        }
    }

    /// Design D6: nothing is worked out while the change ahead is still ahead, delay or not.
    #[test]
    fn no_walk_while_the_next_change_is_ahead() {
        for window in [0, 30] {
            let mut s = slotted();
            s.schedule.random_start_min = window;
            // A Monday, 00:00:00; the slot is 01:00 to 02:00.
            let monday = 1_798_416_000;
            let mut walked_at = std::vec::Vec::new();
            for second in 0..3 * 3_600 {
                let walks = s.walks;
                s.follow(Some(monday + second), 0);
                if s.walks != walks {
                    walked_at.push(second / 60);
                }
            }
            // The first turn, the start with its delay (not the planned one) and the end.
            let opens = u64::from(s.opens_after(monday, 0));
            assert_eq!(walked_at, [0, opens, 120], "{window}");
            assert_eq!(opens > 60, window > 0);
        }
    }

    #[test]
    fn an_unusable_schedule_says_nothing() {
        let off = |change: fn(&mut Schedule)| {
            let mut s = slotted();
            change(&mut s.schedule);
            s.follow(Some(1_798_419_605), 0);
            let session = Some(Session {
                energy_wh: 20_000,
                charge_s: 0,
            });
            assert_eq!(s.status(session), ScheduleStatus::default());
            assert_eq!(
                decide(Mode::Scheduled, false, s.now(session, true)),
                Decision::Wait
            );
        };
        off(|s| s.enabled = false);
        off(|s| s.zone = None);
        off(|s| s.slots = Slots::default());
    }

    #[test]
    fn a_boost_ends_at_its_time_or_never() {
        let timed = Boost::starting(5_000, Some(900));
        assert_eq!(timed.view().until_ms, Some(905_000));
        assert!(timed.runs(904_999) && !timed.runs(905_000));
        let until_unplug = Boost::starting(5_000, None);
        assert_eq!(until_unplug.view().until_ms, None);
        assert!(until_unplug.runs(u64::MAX - 1));
        assert_eq!(size_of::<Option<Boost>>(), 8);
    }
}
