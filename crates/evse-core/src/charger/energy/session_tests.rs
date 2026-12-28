//! The session so far against core 0's meter, on the same readings (change `m2-session-limits`,
//! INV6).
extern crate std;
use super::super::STATE_SLEEPING;
use super::*;
use crate::energy::Meter;
use proptest::prelude::*;

/// A line or an event as the charger sees it, or an event of core 0.
#[derive(Clone, Copy, Debug)]
enum Step {
    /// `$GS`: state and vflags.
    Status(u8, u16),
    /// This current for so many `$GG`, one a second, the state read again every 5 s.
    Current(i32, u16),
    Quiet(u64),
    LinkCut,
    /// Up again after a resync.
    LinkUp,
    /// Core 0 takes the published counters.
    Publish,
    /// Nova restarts from the meter as core 0 has it.
    Restart,
}

fn step() -> impl Strategy<Value = Step> {
    let status = prop_oneof![
        4 => Just((0x03, 0x0140)),
        1 => Just((0x02, 0x0100)),
        3 => Just((0x01, 0)),
        2 => Just((STATE_SLEEPING, 0x0100)),
        2 => Just((STATE_SLEEPING, 0)),
        1 => Just((STATE_SLEEPING, VFLAG_BOOT_LOCK)),
        1 => Just((0x00, VFLAG_BOOT_LOCK)),
    ];
    prop_oneof![
        8 => status.prop_map(|(state, vflags)| Step::Status(state, vflags)),
        6 => (prop_oneof![9 => 6_000i32..32_000, 1 => Just(-1)], 1u16..900)
            .prop_map(|(ma, n)| Step::Current(ma, n)),
        2 => (1u64..20_000).prop_map(Step::Quiet),
        1 => Just(Step::LinkCut),
        2 => Just(Step::LinkUp),
        6 => Just(Step::Publish),
        2 => Just(Step::Restart),
    ]
}

const NOTHING: Session = Session {
    energy_wh: 0,
    charge_s: 0,
};

struct Both {
    tracker: EnergyTracker,
    meter: Meter,
    snapshot: Snapshot,
    health: Health,
    now_ms: u64,
    phases: u8,
    plug_ins: u32,
    /// What core 1 had counted when core 0 began a session at a first presence, which it does at
    /// its next look: a publish period at most.
    ahead: Session,
}

impl Both {
    fn boot(saved: Saved, phases: u8) -> Both {
        let mut both = Both {
            tracker: EnergyTracker::restored(&saved),
            meter: Meter::restore(saved),
            snapshot: Snapshot {
                sync_generation: 1,
                ..Snapshot::default()
            },
            health: Health::Up,
            now_ms: 1_000,
            phases,
            plug_ins: 0,
            ahead: NOTHING,
        };
        both.observe();
        both
    }

    fn observe(&mut self) {
        let _ = self.tracker.observe(&Turn {
            snapshot: &self.snapshot,
            health: self.health,
            now_ms: self.now_ms,
            state_max_age_ms: 15_000,
            voltage_mv: 230_000,
            phases: self.phases,
        });
    }

    fn observed<T>(&self, value: T) -> Option<Observed<T>> {
        Some(Observed {
            value,
            observed_at_ms: self.now_ms,
        })
    }

    fn read_status(&mut self, state: u8, vflags: u16) {
        if self.health == Health::Up {
            self.snapshot.state = self.observed(state);
            self.snapshot.vflags = self.observed(vflags);
        }
        self.observe();
    }

    fn read_current(&mut self, current_ma: i32) {
        if self.health == Health::Up {
            self.snapshot.meter = self.observed(rapi::typed::Meter {
                current_ma,
                voltage_mv: 230_000,
            });
        }
        self.observe();
    }

    fn take(&mut self, step: Step) -> Result<(), TestCaseError> {
        self.now_ms += 100;
        match step {
            Step::Status(state, vflags) => self.read_status(state, vflags),
            Step::Current(ma, seconds) => {
                for n in 0..seconds {
                    self.now_ms += 1_000;
                    self.read_current(ma);
                    let status = (self.snapshot.state, self.snapshot.vflags);
                    if let (0, (Some(state), Some(vflags))) = (n % 5, status) {
                        self.read_status(state.value, vflags.value);
                    }
                }
            }
            Step::Quiet(ms) => {
                self.now_ms += ms;
                self.observe();
            }
            Step::LinkCut => {
                self.health = Health::Down;
                self.observe();
            }
            Step::LinkUp => {
                if self.health != Health::Up {
                    self.snapshot.sync_generation += 1;
                }
                self.health = Health::Up;
                self.observe();
            }
            Step::Publish => self.publish()?,
            Step::Restart => {
                self.publish()?;
                let saved = self.meter.save_record().expect("nothing staged");
                *self = Both::boot(saved, self.phases);
            }
        }
        Ok(())
    }

    fn publish(&mut self) -> Result<(), TestCaseError> {
        let counters = self.tracker.counters();
        let was_open = self.meter.session_open();
        let _ = self.meter.observe(self.now_ms, &counters, None);
        let session = self.tracker.session();
        prop_assert_eq!(session.is_some(), self.meter.session_open());
        if counters.plug_ins != self.plug_ins {
            self.plug_ins = counters.plug_ins;
            self.ahead = NOTHING;
        } else if !was_open {
            self.ahead = session.unwrap_or(NOTHING);
        }
        let Some(session) = session else {
            return Ok(());
        };
        let wh = i64::from(session.energy_wh)
            - i64::from(self.ahead.energy_wh)
            - self.meter.session_wh() as i64;
        let s = i64::from(session.charge_s)
            - i64::from(self.ahead.charge_s)
            - i64::from(self.meter.session_charge_time_s());
        prop_assert!(wh.abs() <= 1 && s.abs() <= 1, "{} Wh, {} s apart", wh, s);
        Ok(())
    }
}

proptest! {
    #![proptest_config(ProptestConfig { failure_persistence: None, ..ProptestConfig::default() })]

    /// INV6.
    #[test]
    fn the_session_so_far_is_the_one_of_the_meter(
        phases in prop_oneof![Just(1u8), Just(3)],
        steps in proptest::collection::vec(step(), 1..60),
    ) {
        let mut both = Both::boot(Saved::FRESH, phases);
        for step in steps {
            both.take(step)?;
        }
        both.now_ms += 1;
        both.publish()?;
    }
}

#[test]
fn an_open_saved_session_goes_on_until_the_vehicle_leaves() {
    let saved = Saved {
        session_mwh: 6_000_900,
        session_time_s: 1_800,
        session_open: true,
        ..Saved::FRESH
    };
    let session = |energy_wh, charge_s| {
        Some(Session {
            energy_wh,
            charge_s,
        })
    };
    let mut both = Both::boot(saved, 1);
    assert_eq!(both.tracker.session(), session(6_000, 1_800));
    both.take(Step::Status(0x03, 0x0140)).unwrap();
    // 900 s at 3680 W: the first reading counts nothing.
    both.take(Step::Current(16_000, 901)).unwrap();
    assert_eq!(both.tracker.session(), session(6_920, 2_700));
    both.take(Step::Status(0x01, 0)).unwrap();
    assert_eq!(both.tracker.session(), session(6_920, 2_700), "one reading");
    both.take(Step::Status(0x01, 0)).unwrap();
    assert_eq!(both.tracker.session(), None);
    both.take(Step::Status(0x02, 0x0100)).unwrap();
    assert_eq!(both.tracker.session(), session(0, 0));
}

#[test]
fn a_closed_saved_session_is_over_and_a_damaged_one_cannot_wrap() {
    let closed = Saved {
        session_mwh: u64::MAX,
        session_time_s: u32::MAX,
        ..Saved::FRESH
    };
    assert_eq!(EnergyTracker::restored(&closed).session(), None);
    let open = Saved {
        session_open: true,
        ..closed
    };
    let mut both = Both::boot(open, 3);
    let before = both.tracker.session().unwrap();
    both.take(Step::Status(0x03, 0x0140)).unwrap();
    both.take(Step::Current(32_000, 600)).unwrap();
    assert!(both.tracker.session().unwrap().energy_wh > before.energy_wh);
}
