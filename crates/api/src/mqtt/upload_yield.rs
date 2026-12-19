//! The upload yield's two cells (change `m2-mqtt-client`, design D5 "Yield to an upload", safety
//! review 0.7 F1, invariants I9 to I11).
//!
//! - The yield flag is held by one [`Resume`] token: the upload that holds the update latch takes it
//!   once its step-up PIN matched, and its `Drop` clears the flag. The token travels with the
//!   admitted upload into the switch request; a successful switch restarts the unit with it held.
//! - The upload memory count is held by one [`UploadMemory`] guard per work block and per boxed
//!   update: incremented when the guard is made, decremented once in its `Drop`.
//!
//! The MQTT task attempts only while [`YieldGate::active`] is false: the token dropped **and** the
//! count at 0. An upload abandoned during a sector write drops its token while the `config` task
//! still holds the work block, so the count keeps MQTT down until that block is freed (F1).
//!
//! Both cells are atomics, so the gate lives in a `static` read by any task; neither guard is
//! `Clone`, so a count cannot reach 0 early and a flag cannot be cleared by a second owner.

use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};

/// The flag and the count (module doc).
pub struct YieldGate {
    requested: AtomicBool,
    memory: AtomicU32,
}

impl Default for YieldGate {
    fn default() -> Self {
        Self::new()
    }
}

impl YieldGate {
    pub const fn new() -> Self {
        YieldGate {
            requested: AtomicBool::new(false),
            memory: AtomicU32::new(0),
        }
    }

    /// The upload's request (D5 step 3). `None` when a token already exists: the update latch
    /// admits one upload, so a second one can neither yield nor resume (I11).
    pub fn request(&self) -> Option<Resume<'_>> {
        if self.requested.swap(true, Ordering::AcqRel) {
            return None;
        }
        Some(Resume { gate: self })
    }

    /// Counts one piece of upload memory (a work block or a boxed update) while the guard lives.
    pub fn upload_memory(&self) -> UploadMemory<'_> {
        self.memory.fetch_add(1, Ordering::AcqRel);
        UploadMemory { gate: self }
    }

    /// No MQTT session and no attempt: a token lives or upload memory exists (I9).
    pub fn active(&self) -> bool {
        self.requested.load(Ordering::Acquire) || self.memory.load(Ordering::Acquire) != 0
    }

    /// Whether a token lives.
    pub fn requested(&self) -> bool {
        self.requested.load(Ordering::Acquire)
    }

    /// The live upload memory count.
    pub fn memory(&self) -> u32 {
        self.memory.load(Ordering::Acquire)
    }
}

/// The resume token: the yield lasts while it lives (module doc).
#[must_use = "dropping the token ends the yield"]
pub struct Resume<'a> {
    gate: &'a YieldGate,
}

impl Drop for Resume<'_> {
    fn drop(&mut self) {
        self.gate.requested.store(false, Ordering::Release);
    }
}

/// One piece of upload memory, counted while it lives (module doc).
#[must_use = "dropping the guard uncounts the memory"]
pub struct UploadMemory<'a> {
    gate: &'a YieldGate,
}

impl Drop for UploadMemory<'_> {
    fn drop(&mut self) {
        self.gate.memory.fetch_sub(1, Ordering::AcqRel);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use std::vec::Vec;

    /// A new gate is inactive: nothing holds MQTT back. The scenario "Upload with MQTT
    /// disabled" (admitted with no wait) is asserted at L2 by task 6.5.
    #[test]
    fn a_new_gate_is_inactive() {
        let gate = YieldGate::new();
        assert!(!gate.active());
        assert_eq!(gate.memory(), 0);
    }

    #[test]
    fn scenario_upload_refused_resumes_when_the_token_drops() {
        let gate = YieldGate::new();
        let token = gate.request().expect("first request");
        assert!(gate.active());
        drop(token);
        assert!(!gate.active());
    }

    #[test]
    fn scenario_upload_abandoned_waits_for_the_block() {
        // The client went away during a sector write: the token is dropped with the upload's
        // future, the block sits in the `config` task's update until it is forgotten (F1).
        let gate = YieldGate::new();
        let token = gate.request().expect("first request");
        let block = gate.upload_memory();
        let update = gate.upload_memory();
        drop(token);
        assert!(gate.active(), "the block still exists: no attempt (I9)");
        drop(block);
        assert!(gate.active(), "the update still exists");
        drop(update);
        assert!(
            !gate.active(),
            "memory gone and token dropped: resume (I10)"
        );
    }

    #[test]
    fn scenario_second_upload_during_an_upload_neither_yields_nor_resumes() {
        let gate = YieldGate::new();
        let first = gate.request().expect("first request");
        assert!(gate.request().is_none());
        assert!(
            gate.active(),
            "the refused second request did not clear the flag"
        );
        drop(first);
        assert!(!gate.active());
    }

    #[test]
    fn a_token_can_be_taken_again_after_the_yield_ended() {
        let gate = YieldGate::new();
        drop(gate.request().expect("first"));
        assert!(gate.request().is_some());
    }

    #[derive(Clone, Debug)]
    enum Step {
        Request,
        DropToken,
        Take,
        Free(usize),
    }

    fn step() -> impl Strategy<Value = Step> {
        prop_oneof![
            Just(Step::Request),
            Just(Step::DropToken),
            Just(Step::Take),
            any::<usize>().prop_map(Step::Free),
        ]
    }

    proptest! {
        /// I9 and I10 as a model: the gate is active exactly while a token or a guard lives, the
        /// count equals the live guards, and at most one token exists.
        #[test]
        fn gate_follows_the_live_token_and_guards(steps in proptest::collection::vec(step(), 0..64)) {
            let gate = YieldGate::new();
            let mut token: Option<Resume<'_>> = None;
            let mut guards: Vec<UploadMemory<'_>> = Vec::new();
            for s in steps {
                match s {
                    Step::Request => {
                        let got = gate.request();
                        prop_assert_eq!(got.is_some(), token.is_none());
                        if let Some(t) = got {
                            token = Some(t);
                        }
                    }
                    Step::DropToken => token = None,
                    Step::Take => guards.push(gate.upload_memory()),
                    Step::Free(i) => {
                        if !guards.is_empty() {
                            let i = i % guards.len();
                            drop(guards.swap_remove(i));
                        }
                    }
                }
                prop_assert_eq!(gate.memory() as usize, guards.len());
                prop_assert_eq!(gate.requested(), token.is_some());
                prop_assert_eq!(gate.active(), token.is_some() || !guards.is_empty());
            }
        }
    }
}
