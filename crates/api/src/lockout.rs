//! Global PIN-guessing lockout shared by login, PIN change and factory reset (design D11).
//!
//! Failures 1 to 4 are free; the 5th locks for 30 s and every further failure doubles the lock up
//! to 900 s. A success resets the count. While locked, or while a verification runs, a request is
//! refused before any hash is computed. State lives in RAM only: a restart clears it (documented
//! limit in D11). Time is injected as monotonic milliseconds.
//!
//! Every verdict is counted by construction: `Lockout::begin` hands out an [`Attempt`], the only
//! way to check a PIN is a [`Verification`] that owns it, and the final step of the verification
//! is the only code that calls `fail` or `succeed`. An attempt that is dropped or stalls without
//! a verdict holds the slot for [`LEASE_MS`], then the next `begin` takes it over and counts one
//! failure, so a client that disconnects mid-hash cannot dodge the count nor block PIN operations.
//! An attempt whose request is refused before any PIN reaches a verification (a malformed body)
//! is handed back with `Lockout::release`, uncounted.
//!
//! Root of trust: `begin`, `release`, `Verification::new` and `Verification::step` are
//! crate-private. Outside the crate, PIN checks run only through
//! [`crate::installer_auth::InstallerAuth`], which builds every verification against the stored
//! PIN record, so no caller can verify a made-up record and obtain [`PinMatched`].

use crate::pin::PinVerifier;
use config::PinRecord;
use core::fmt;

const FREE_FAILURES: u32 = 4;
const BASE_LOCK_S: u64 = 30;
const MAX_LOCK_S: u64 = 900;
/// How long an attempt may hold the verification slot before it is taken over (design D11).
pub const LEASE_MS: u64 = 10_000;

/// Why a PIN check was refused without hashing. Both map to 429.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// `retry_after_s` is rounded up and at least 1.
    Locked { retry_after_s: u32 },
    /// Another verification is running.
    Busy,
}

/// Permission to run one verification. Not `Clone`; only `Lockout::begin` makes one. The
/// firmware owns exactly one [`Lockout`]: an attempt is not tagged with its origin, so charging
/// it to another instance is a misuse this type does not catch.
#[must_use = "an attempt holds the verification slot until a verdict or the lease ends"]
#[derive(Debug)]
pub struct Attempt {
    generation: u32,
}

impl Attempt {
    /// An attempt that no `Lockout` knows, for tests of code that only needs the witness.
    #[cfg(test)]
    pub(crate) fn detached() -> Self {
        Self {
            generation: u32::MAX,
        }
    }
}

/// Proof that a PIN matched. Only the final step of a [`Verification`] produces one, and the same
/// step resets the lockout. Sessions require it.
#[must_use]
#[derive(Debug)]
pub struct PinMatched(());

impl PinMatched {
    #[cfg(test)]
    pub(crate) fn for_tests() -> Self {
        Self(())
    }
}

/// One PIN check in progress; owns its [`Attempt`].
#[must_use = "dropping a verification leaves the slot held until the lease ends"]
pub struct Verification {
    attempt: Attempt,
    verifier: PinVerifier,
}

impl fmt::Debug for Verification {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Verification(..)")
    }
}

/// Result of one `Verification::step`.
// `Pending` is the common case and the value lives on the caller's stack: no boxing in no_alloc.
#[allow(clippy::large_enum_variant)]
#[must_use]
#[derive(Debug)]
pub enum Step {
    Pending(Verification),
    Matched(PinMatched),
    /// Wrong PIN, or the attempt was taken over after its lease ended (already counted).
    Wrong,
}

impl Verification {
    pub(crate) fn new(attempt: Attempt, record: &PinRecord, pin: &[u8]) -> Self {
        Self {
            attempt,
            verifier: PinVerifier::new(record, pin),
        }
    }

    /// Runs up to `max_iterations`. The final step consumes the attempt: a wrong PIN counts as a
    /// failure at `now_ms`, a right one resets the count and yields [`PinMatched`].
    pub(crate) fn step(mut self, lockout: &mut Lockout, max_iterations: u32, now_ms: u64) -> Step {
        // A taken-over attempt was counted at takeover; it must not keep hashing, or repeated
        // takeovers would stack hashes on core 0.
        if !lockout.owns(&self.attempt) {
            return Step::Wrong;
        }
        match self.verifier.step(max_iterations) {
            None => Step::Pending(self),
            Some(true) if lockout.succeed(&self.attempt) => Step::Matched(PinMatched(())),
            Some(true) => Step::Wrong,
            Some(false) => {
                lockout.fail(&self.attempt, now_ms);
                Step::Wrong
            }
        }
    }

    /// The hash alone, up to `max_iterations`, with no lockout at hand: for a caller that keeps
    /// the lockout behind a lock and must not hold it while hashing (firmware design D3). No
    /// verdict is taken here; [`Verification::settle`] takes it. True once the hash is done.
    pub(crate) fn hash(&mut self, max_iterations: u32) -> bool {
        self.verifier.step(max_iterations).is_some()
    }

    /// [`Verification::step`] without hashing: the verdict of a hash that [`Verification::hash`]
    /// finished, else `Pending` while the attempt is still the live one (a taken-over attempt is
    /// `Wrong`, so it stops hashing at its next step, as with `step`).
    pub(crate) fn settle(self, lockout: &mut Lockout, now_ms: u64) -> Step {
        if self.verifier.is_done() {
            // A finished verifier runs no iteration.
            self.step(lockout, 0, now_ms)
        } else if lockout.owns(&self.attempt) {
            Step::Pending(self)
        } else {
            Step::Wrong
        }
    }
}

#[derive(Debug, Default)]
pub struct Lockout {
    failures: u32,
    locked_until_ms: u64,
    /// Start of the live attempt, if any.
    lease_started_ms: Option<u64>,
    generation: u32,
}

impl Lockout {
    pub const fn new() -> Self {
        Self {
            failures: 0,
            locked_until_ms: 0,
            lease_started_ms: None,
            generation: 0,
        }
    }

    /// Admits one verification, or refuses it. Check order: lock first (the client can act on
    /// `retry_after_s`), then busy. A slot held longer than [`LEASE_MS`] is taken over and
    /// counted as one failure.
    pub(crate) fn begin(&mut self, now_ms: u64) -> Result<Attempt, Refused> {
        if let Some(start) = self.lease_started_ms {
            if now_ms.saturating_sub(start) <= LEASE_MS {
                return Err(Refused::Busy);
            }
            self.lease_started_ms = None;
            self.record_failure(now_ms);
        }
        if now_ms < self.locked_until_ms {
            let remaining_ms = self.locked_until_ms - now_ms;
            let retry_after_s = remaining_ms.div_ceil(1000).clamp(1, MAX_LOCK_S) as u32;
            return Err(Refused::Locked { retry_after_s });
        }
        self.generation = self.generation.wrapping_add(1);
        self.lease_started_ms = Some(now_ms);
        Ok(Attempt {
            generation: self.generation,
        })
    }

    /// Frees the slot of an attempt that never reached a [`Verification`], without counting a
    /// failure: its request was refused before any PIN was checked (a body that is not JSON, or
    /// a PIN over 32 bytes, design D11). An attempt inside a verification cannot get here, since
    /// the verification owns it.
    pub(crate) fn release(&mut self, attempt: Attempt) {
        if self.owns(&attempt) {
            self.lease_started_ms = None;
        }
    }

    #[cfg(test)]
    pub(crate) fn failures(&self) -> u32 {
        self.failures
    }

    /// Whether `attempt` is the live one (not taken over, not finished).
    fn owns(&self, attempt: &Attempt) -> bool {
        self.lease_started_ms.is_some() && self.generation == attempt.generation
    }

    fn succeed(&mut self, attempt: &Attempt) -> bool {
        if !self.owns(attempt) {
            return false;
        }
        self.lease_started_ms = None;
        self.failures = 0;
        self.locked_until_ms = 0;
        true
    }

    fn fail(&mut self, attempt: &Attempt, now_ms: u64) {
        if self.owns(attempt) {
            self.lease_started_ms = None;
            self.record_failure(now_ms);
        }
    }

    /// Counts a failure; from the 5th on it locks. A lock is never shortened.
    fn record_failure(&mut self, now_ms: u64) {
        self.failures = self.failures.saturating_add(1);
        if self.failures > FREE_FAILURES {
            let doublings = (self.failures - FREE_FAILURES - 1).min(5);
            let lock_s = (BASE_LOCK_S << doublings).min(MAX_LOCK_S);
            let until = now_ms.saturating_add(lock_s * 1000);
            self.locked_until_ms = self.locked_until_ms.max(until);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pin::PinHasher;
    use proptest::prelude::*;

    fn wrong(l: &mut Lockout, now: u64) {
        let a = l.begin(now).unwrap();
        l.fail(&a, now);
    }

    fn record(pin: &[u8]) -> PinRecord {
        PinHasher::new(pin, [9; 16], 1000)
            .unwrap()
            .step(u32::MAX)
            .unwrap()
    }

    #[test]
    fn four_wrong_pins_are_free() {
        let mut l = Lockout::new();
        for _ in 0..4 {
            wrong(&mut l, 0);
        }
        assert!(l.begin(0).is_ok());
    }

    #[test]
    fn scenario_fifth_wrong_pin() {
        let mut l = Lockout::new();
        for _ in 0..5 {
            wrong(&mut l, 1000);
        }
        assert_eq!(
            l.begin(1000 + 29_999).unwrap_err(),
            Refused::Locked { retry_after_s: 1 }
        );
        assert_eq!(
            l.begin(1000).unwrap_err(),
            Refused::Locked { retry_after_s: 30 }
        );
        assert!(l.begin(1000 + 30_000).is_ok());
    }

    #[test]
    fn scenario_fifth_wrong_pin_refuses_the_correct_pin_without_hashing() {
        let rec = record(b"482916");
        let mut l = Lockout::new();
        for _ in 0..5 {
            wrong(&mut l, 0);
        }
        // `begin` is the only way to a `Verification`, so a refusal means no hash can start.
        assert!(matches!(l.begin(10), Err(Refused::Locked { .. })));
        let v = Verification::new(l.begin(30_000).unwrap(), &rec, b"482916");
        assert!(matches!(v.step(&mut l, u32::MAX, 30_000), Step::Matched(_)));
    }

    #[test]
    fn scenario_escalation() {
        let mut l = Lockout::new();
        for _ in 0..5 {
            wrong(&mut l, 0);
        }
        wrong(&mut l, 30_000); // just after the 30 s lock ends
        assert_eq!(
            l.begin(30_000).unwrap_err(),
            Refused::Locked { retry_after_s: 60 }
        );
        assert!(l.begin(90_000).is_ok());
    }

    #[test]
    fn lock_is_capped_at_900_s_and_counter_never_overflows() {
        let mut l = Lockout::new();
        let mut now = 0;
        for i in 0..40 {
            wrong(&mut l, now);
            if i < 4 {
                continue;
            }
            let Err(Refused::Locked { retry_after_s }) = l.begin(now) else {
                panic!("expected a lock");
            };
            assert!(retry_after_s <= 900);
            now += u64::from(retry_after_s) * 1000;
        }
        assert_eq!(
            l.begin(now - 900_000).unwrap_err(),
            Refused::Locked { retry_after_s: 900 }
        );
        l.failures = u32::MAX;
        wrong(&mut l, now);
        assert_eq!(l.failures, u32::MAX);
    }

    #[test]
    fn success_resets_the_count() {
        let rec = record(b"482916");
        let mut l = Lockout::new();
        for _ in 0..4 {
            wrong(&mut l, 0);
        }
        let v = Verification::new(l.begin(0).unwrap(), &rec, b"482916");
        assert!(matches!(v.step(&mut l, u32::MAX, 0), Step::Matched(_)));
        for _ in 0..4 {
            wrong(&mut l, 0);
        }
        assert!(l.begin(0).is_ok());
    }

    #[test]
    fn scenario_concurrent_attempts() {
        let mut l = Lockout::new();
        let _first = l.begin(0).unwrap();
        assert_eq!(l.begin(1).unwrap_err(), Refused::Busy);
        assert_eq!(l.begin(LEASE_MS).unwrap_err(), Refused::Busy);
    }

    #[test]
    fn wrong_pin_is_counted_by_the_final_step() {
        let rec = record(b"482916");
        let mut l = Lockout::new();
        for _ in 0..4 {
            let v = Verification::new(l.begin(0).unwrap(), &rec, b"482917");
            assert!(matches!(v.step(&mut l, u32::MAX, 0), Step::Wrong));
        }
        let v = Verification::new(l.begin(0).unwrap(), &rec, b"482917");
        assert!(matches!(v.step(&mut l, u32::MAX, 0), Step::Wrong));
        assert!(matches!(l.begin(1), Err(Refused::Locked { .. })));
    }

    #[test]
    fn a_wrong_pin_whose_client_disconnects_mid_verification_is_still_counted() {
        let rec = record(b"482916");
        let mut l = Lockout::new();
        for _ in 0..4 {
            wrong(&mut l, 0);
        }
        let v = Verification::new(l.begin(0).unwrap(), &rec, b"000000");
        let Step::Pending(v) = v.step(&mut l, 10, 0) else {
            panic!("pending expected");
        };
        drop(v); // the client went away: no verdict is ever reported
        assert_eq!(l.begin(5000).unwrap_err(), Refused::Busy);
        // The takeover counts the 5th failure, so the lock starts now.
        assert_eq!(
            l.begin(LEASE_MS + 1).unwrap_err(),
            Refused::Locked { retry_after_s: 30 }
        );
        assert_eq!(l.failures, 5);
    }

    #[test]
    fn a_dropped_attempt_is_taken_over_after_the_lease_and_counts_one_failure() {
        let mut l = Lockout::new();
        drop(l.begin(0).unwrap());
        assert_eq!(l.begin(LEASE_MS).unwrap_err(), Refused::Busy);
        assert_eq!(l.failures, 0);
        assert!(l.begin(LEASE_MS + 1).is_ok());
        assert_eq!(l.failures, 1);
    }

    #[test]
    fn a_released_attempt_frees_the_slot_without_counting() {
        let mut l = Lockout::new();
        let a = l.begin(0).unwrap();
        l.release(a);
        assert_eq!(l.failures, 0);
        let b = l.begin(1).unwrap();
        // A taken-over attempt cannot free the slot of the attempt that replaced it.
        let stale = Attempt { generation: 0 };
        l.release(stale);
        assert_eq!(l.begin(2).unwrap_err(), Refused::Busy);
        l.release(b);
        assert!(l.begin(3).is_ok());
    }

    #[test]
    fn a_taken_over_attempt_cannot_report_a_verdict_nor_obtain_the_witness() {
        let rec = record(b"482916");
        let mut l = Lockout::new();
        let slow = Verification::new(l.begin(0).unwrap(), &rec, b"482916");
        let _fresh = l.begin(LEASE_MS + 1).unwrap();
        assert!(matches!(
            slow.step(&mut l, u32::MAX, LEASE_MS + 2),
            Step::Wrong
        ));
        assert_eq!(l.failures, 1); // the takeover only; the late match did not reset it
    }

    #[test]
    fn a_taken_over_verification_hashes_nothing_more() {
        use crate::pin::ITERATIONS_RUN;
        let rec = record(b"482916");
        let mut l = Lockout::new();
        let v = Verification::new(l.begin(0).unwrap(), &rec, b"482916");
        let Step::Pending(slow) = v.step(&mut l, 10, 0) else {
            panic!("pending expected");
        };
        let _fresh = l.begin(LEASE_MS + 1).unwrap();
        let before = ITERATIONS_RUN.with(|c| c.get());
        assert!(matches!(slow.step(&mut l, 1000, LEASE_MS + 2), Step::Wrong));
        assert_eq!(ITERATIONS_RUN.with(|c| c.get()), before);
        assert_eq!(l.failures, 1);
    }

    #[derive(Clone, Debug)]
    enum Op {
        Begin,
        Fail,
        Succeed,
        Drop,
        Tick(u64),
    }

    fn op() -> impl Strategy<Value = Op> {
        prop_oneof![
            Just(Op::Begin),
            Just(Op::Fail),
            Just(Op::Succeed),
            Just(Op::Drop),
            (0u64..400_000).prop_map(Op::Tick),
        ]
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(10_000))]

        #[test]
        fn lockout_invariants(ops in proptest::collection::vec(op(), 0..60)) {
            let mut l = Lockout::new();
            let mut now = 0u64;
            let mut held: Option<Attempt> = None;
            for op in ops {
                let before_lock = l.locked_until_ms;
                match op {
                    Op::Tick(ms) => now += ms,
                    Op::Begin => {
                        let live_before = l.lease_started_ms;
                        let locked_before = now < l.locked_until_ms;
                        match l.begin(now) {
                            Ok(a) => {
                                prop_assert!(now >= l.locked_until_ms, "admitted while locked");
                                if let Some(start) = live_before {
                                    prop_assert!(now - start > LEASE_MS, "two live attempts");
                                }
                                prop_assert!(!locked_before);
                                held = Some(a);
                            }
                            Err(Refused::Locked { retry_after_s }) => {
                                prop_assert!((1..=900).contains(&retry_after_s));
                            }
                            Err(Refused::Busy) => prop_assert!(live_before.is_some()),
                        }
                    }
                    Op::Fail => {
                        if let Some(a) = held.take() {
                            l.fail(&a, now);
                            prop_assert!(l.locked_until_ms >= before_lock, "a failure shortened a lock");
                        }
                    }
                    Op::Succeed => {
                        if let Some(a) = held.take() {
                            l.succeed(&a);
                        }
                    }
                    Op::Drop => drop(held.take()),
                }
                prop_assert!(l.locked_until_ms.saturating_sub(now) <= 900_000);
            }
        }
    }
}
