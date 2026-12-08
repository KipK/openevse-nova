//! Global PIN-guessing lockout shared by login, PIN change and factory reset (design D11).
//!
//! Failures 1 to 4 are free; the 5th locks for 30 s and every further failure doubles the lock up
//! to 900 s. A success resets the count. While locked, or while a verification runs, a request is
//! refused before any hash is computed. State lives in RAM only: a restart clears it (documented
//! limit in D11). Time is injected as monotonic milliseconds.

const FREE_FAILURES: u32 = 4;
const BASE_LOCK_S: u64 = 30;
const MAX_LOCK_S: u64 = 900;

/// Why a PIN check was refused without hashing. Both map to 429.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// `retry_after_s` is rounded up and at least 1.
    Locked { retry_after_s: u32 },
    /// Another verification is running.
    Busy,
}

/// Permission to run one verification. Not `Clone`: it is consumed by [`Lockout::succeed`],
/// [`Lockout::fail`] or [`Lockout::abandon`], so a verification always ends one way.
#[derive(Debug)]
pub struct Attempt(());

#[derive(Debug, Default)]
pub struct Lockout {
    failures: u32,
    locked_until_ms: u64,
    in_progress: bool,
}

impl Lockout {
    pub const fn new() -> Self {
        Self {
            failures: 0,
            locked_until_ms: 0,
            in_progress: false,
        }
    }

    /// Admits one verification, or refuses it. Check order: lock first (the client can act on
    /// `retry_after_s`), then busy.
    pub fn begin(&mut self, now_ms: u64) -> Result<Attempt, Refused> {
        if now_ms < self.locked_until_ms {
            let remaining_ms = self.locked_until_ms - now_ms;
            let retry_after_s = remaining_ms.div_ceil(1000).clamp(1, MAX_LOCK_S) as u32;
            return Err(Refused::Locked { retry_after_s });
        }
        if self.in_progress {
            return Err(Refused::Busy);
        }
        self.in_progress = true;
        Ok(Attempt(()))
    }

    /// The PIN was right: the count restarts.
    pub fn succeed(&mut self, _attempt: Attempt) {
        self.in_progress = false;
        self.failures = 0;
        self.locked_until_ms = 0;
    }

    /// The PIN was wrong (or could not be valid): counts, and locks from the 5th failure on.
    pub fn fail(&mut self, _attempt: Attempt, now_ms: u64) {
        self.in_progress = false;
        self.failures = self.failures.saturating_add(1);
        if self.failures > FREE_FAILURES {
            let doublings = (self.failures - FREE_FAILURES - 1).min(5);
            let lock_s = (BASE_LOCK_S << doublings).min(MAX_LOCK_S);
            self.locked_until_ms = now_ms.saturating_add(lock_s * 1000);
        }
    }

    /// The verification ended without a verdict (client gone, storage error): releases the
    /// slot and does not count. Without it a dropped request would block logins forever.
    pub fn abandon(&mut self, _attempt: Attempt) {
        self.in_progress = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wrong(l: &mut Lockout, now: u64) {
        let a = l.begin(now).unwrap();
        l.fail(a, now);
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
        let mut l = Lockout::new();
        for _ in 0..4 {
            wrong(&mut l, 0);
        }
        let a = l.begin(0).unwrap();
        l.succeed(a);
        for _ in 0..4 {
            wrong(&mut l, 0);
        }
        assert!(l.begin(0).is_ok());
    }

    #[test]
    fn scenario_concurrent_attempts() {
        let mut l = Lockout::new();
        let first = l.begin(0).unwrap();
        assert_eq!(l.begin(1).unwrap_err(), Refused::Busy);
        l.abandon(first);
        assert!(l.begin(2).is_ok());
    }

    #[test]
    fn a_correct_pin_while_locked_is_refused_without_a_verification() {
        let mut l = Lockout::new();
        for _ in 0..5 {
            wrong(&mut l, 0);
        }
        assert!(matches!(l.begin(10), Err(Refused::Locked { .. })));
        // The refusal must not have taken the verification slot.
        assert!(l.begin(30_000).is_ok());
    }
}
