//! The verifier of the input token (change `m3-http-inputs`, tasks 1.2 and 1.4, spec `config` "Token
//! changes are stored before they count", design D2 and D3). L1.
//!
//! Oracles: the record is built by the independent builder of `common`; the manager is driven over a
//! `BTreeMap` flash. Power cuts and damage of the flash itself: `nvs-map`, `input_token.rs`.
mod common;

use common::rig::{damaged, load, unit, Flash, Rig};
use common::*;
use config::{
    decode_credentials, decode_input_token, encode, Completion, ConfigManager, DecodeError,
    InputVerifier, Op, OpResult, PinStatus, Record, RecordKey, RecordStatus, StageError, Step,
    SystemConfig, ROLLBACK_KINDS,
};
use proptest::prelude::*;

const TOKEN: u8 = 10;

fn verifier(fill: u8) -> InputVerifier {
    InputVerifier { digest: [fill; 32] }
}

fn token_bytes(fill: u8) -> Vec<u8> {
    stored(TOKEN, &[fill; 32])
}

fn installed() -> Flash {
    unit(&installer_bytes(32_000))
}

fn with_token(fill: u8) -> Flash {
    let mut flash = installed();
    flash.insert(TOKEN, token_bytes(fill));
    flash
}

/// The fill of the verifier that reports are checked against.
fn accepted(m: &ConfigManager) -> Option<u8> {
    m.input_verifier().map(|v| {
        assert_eq!(v.digest, [v.digest[0]; 32]);
        v.digest[0]
    })
}

/// How a store ends.
#[derive(Clone, Copy, Debug, PartialEq)]
enum End {
    Stored,
    Failed,
    /// The map gave up on reading it back: written or not, reported as done, and read-only since.
    TurnedReadOnly {
        written: bool,
    },
}

/// Performs `op` as the `config` task does.
fn perform(r: &mut Rig, op: &Op, end: End) {
    if matches!(end, End::Stored | End::TurnedReadOnly { written: true }) {
        match op {
            Op::Write { key, bytes } => r.flash.insert(*key as u8, bytes.to_vec()),
            Op::Erase { key } => r.flash.remove(&(*key as u8)),
        };
    }
    r.ops.push(op.key());
    let done = r.m.done(
        r.now,
        op.key(),
        OpResult {
            ok: end != End::Failed,
            turned_read_only: matches!(end, End::TurnedReadOnly { .. }),
        },
    );
    r.completions.extend(done);
}

/// The next step, which must be one of the token; its completion.
fn run(r: &mut Rig, end: End) -> Completion {
    r.completions.clear();
    match r.m.poll_write(r.now) {
        Some(Step::Run(op)) => {
            assert_eq!(op.key(), RecordKey::InputToken);
            perform(r, &op, end);
        }
        Some(Step::Report(c)) => r.completions.push(c),
        other => panic!("no step of the token: {other:?}"),
    }
    let [completion] = r.completions[..] else {
        panic!("one completion, not {:?}", r.completions);
    };
    completion
}

// ---- 1.2 the record ----

#[test]
fn the_record_holds_the_digest_alone() {
    let golden = golden("input_token_80.bin");
    let digest = decode_input_token(&golden).expect("readable").digest;
    assert_eq!(payload_of(&golden), digest);
    assert_eq!(golden, stored(TOKEN, &digest));
    let written = encode(&Record::InputToken(InputVerifier { digest })).expect("fits");
    assert_eq!(written[..], golden[..]);
    assert_eq!(golden.len(), 38);
}

#[test]
fn a_malformed_record_is_unreadable() {
    let good = token_bytes(1);
    let read = |bytes: &[u8]| decode_input_token(bytes).err();
    for bit in 0..good.len() * 8 {
        let mut bad = good.clone();
        bad[bit / 8] ^= 1 << (bit % 8);
        assert!(read(&bad).is_some(), "bit {bit}");
    }
    assert_eq!(read(&stored(TOKEN, &[1; 31])), Some(DecodeError::Payload));
    assert_eq!(read(&stored(TOKEN, &[1; 33])), Some(DecodeError::Payload));
    assert_eq!(read(&stored(9, &[1; 32])), Some(DecodeError::WrongKey));
    assert_eq!(
        read(&envelope(TOKEN, 0x81, &[1; 32])),
        Some(DecodeError::NewerVersion(0x81))
    );
}

#[test]
fn diagnostics_show_no_verifier() {
    let mut r = Rig::marked(with_token(171));
    r.m.stage_input_token(verifier(171)).expect("allowed");
    let shown = [
        format!("{:?}", r.m),
        format!("{:?}", r.start()),
        format!("{:?}", r.m),
        format!("{:?}", verifier(171)),
        format!("{:?}", Record::InputToken(verifier(171))),
    ];
    for text in shown {
        assert!(!text.contains("171") && !text.to_lowercase().contains("abab"));
    }
}

// ---- 1.4 issue, replacement and revocation ----

#[test]
fn a_new_token_works_once_stored_and_after_a_restart() {
    let mut r = Rig::marked(installed());
    assert_eq!(accepted(&r.m), None);
    assert!(!r.m.input_token_configured());
    r.m.stage_input_token(verifier(1)).expect("allowed");
    assert_eq!(r.m.next_deadline_ms(), Some(0));
    assert_eq!(accepted(&r.m), None, "not stored yet");
    assert_eq!(run(&mut r, End::Stored), Completion::InputTokenStored);
    assert_eq!(accepted(&r.m), Some(1));
    assert!(r.m.input_token_configured());
    assert_eq!(r.flash[&TOKEN], token_bytes(1));

    r.m.stage_input_token(verifier(2)).expect("allowed");
    let op = r.start();
    assert_eq!(
        accepted(&r.m),
        Some(1),
        "the old one until the new is stored"
    );
    perform(&mut r, &op, End::Stored);
    assert_eq!(accepted(&r.m), Some(2));
    let after = load(&r.flash);
    assert_eq!(accepted(&after), Some(2));
    assert!(after.input_token_configured());
}

#[test]
fn scenario_failed_replacement() {
    let mut r = Rig::marked(with_token(1));
    r.m.stage_input_token(verifier(2)).expect("allowed");
    assert_eq!(run(&mut r, End::Failed), Completion::InputTokenRefused);
    assert_eq!(accepted(&r.m), Some(1));
    assert!(r.m.input_token_configured());
    assert_eq!(accepted(&load(&r.flash)), Some(1));
    assert!(r.m.poll_write(r.now).is_none(), "never tried again alone");
}

#[test]
fn a_revoked_token_is_refused_before_and_after_the_store() {
    let mut r = Rig::marked(with_token(1));
    r.m.stage_input_token_revocation().expect("allowed");
    assert_eq!(accepted(&r.m), None);
    assert!(r.m.input_token_configured(), "still on flash");
    assert_eq!(run(&mut r, End::Stored), Completion::InputTokenStored);
    assert_eq!(accepted(&r.m), None);
    assert!(!r.m.input_token_configured());
    assert!(!r.flash.contains_key(&TOKEN));
}

#[test]
fn scenario_revocation_that_cannot_be_stored() {
    let mut r = Rig::marked(with_token(1));
    r.m.stage_input_token_revocation().expect("allowed");
    assert_eq!(run(&mut r, End::Failed), Completion::InputTokenRefused);
    assert_eq!(accepted(&r.m), None);
    assert!(r.m.input_token_configured());
    // Again, as an installer does: nothing brings it back but a restart.
    r.m.stage_input_token_revocation().expect("allowed");
    assert_eq!(run(&mut r, End::Failed), Completion::InputTokenRefused);
    r.m.stage_input_token(verifier(2)).expect("allowed");
    assert_eq!(run(&mut r, End::Failed), Completion::InputTokenRefused);
    assert_eq!(accepted(&r.m), None);
    assert!(r.m.input_token_configured());
    assert_eq!(accepted(&load(&r.flash)), Some(1), "what the status told");
}

#[test]
fn scenario_store_that_cannot_be_read_back() {
    for written in [false, true] {
        let end = End::TurnedReadOnly { written };
        let mut r = Rig::marked(with_token(1));
        r.m.stage_input_token(verifier(2)).expect("allowed");
        assert_eq!(run(&mut r, end), Completion::InputTokenRefused);
        assert_eq!(accepted(&r.m), None);
        assert!(r.m.input_token_configured());
        let next = if written { 2 } else { 1 };
        assert_eq!(accepted(&load(&r.flash)), Some(next));

        let mut r = Rig::marked(with_token(1));
        r.m.stage_input_token_revocation().expect("allowed");
        assert_eq!(run(&mut r, end), Completion::InputTokenRefused);
        assert_eq!(accepted(&r.m), None);
        assert!(r.m.input_token_configured());

        // The first token of a unit: it may work after the restart, so the status says so.
        let mut r = Rig::marked(installed());
        r.m.stage_input_token(verifier(2)).expect("allowed");
        assert_eq!(run(&mut r, end), Completion::InputTokenRefused);
        assert_eq!(accepted(&r.m), None);
        assert!(r.m.input_token_configured());
        assert_eq!(accepted(&load(&r.flash)), written.then_some(2));
    }
    // The store of another record says nothing of the token.
    let mut r = Rig::marked(with_token(1));
    r.m.stage_system(SystemConfig::fail_safe([1, 2, 3]))
        .expect("valid");
    let op = r.start();
    perform(&mut r, &op, End::TurnedReadOnly { written: true });
    assert_eq!(accepted(&r.m), Some(1));
    assert_eq!(r.completions, [Completion::SystemStored]);
    // But it may have brought a revoked one back: a revocation is asked of the storage, which
    // refuses it, and never answered as done at once.
    let mut r = Rig::marked(with_token(1));
    r.m.stage_input_token_revocation().expect("allowed");
    assert_eq!(run(&mut r, End::Stored), Completion::InputTokenStored);
    r.m.stage_system(SystemConfig::fail_safe([1, 2, 3]))
        .expect("valid");
    let op = r.start();
    perform(&mut r, &op, End::TurnedReadOnly { written: true });
    r.ops.clear();
    r.m.stage_input_token_revocation().expect("allowed");
    assert_eq!(run(&mut r, End::Failed), Completion::InputTokenRefused);
    assert_eq!(r.ops, [RecordKey::InputToken], "asked of the storage");
    assert_eq!(accepted(&r.m), None);
}

#[test]
fn a_revocation_without_a_record_writes_nothing() {
    let mut r = Rig::marked(installed());
    for _ in 0..2 {
        r.m.stage_input_token_revocation().expect("allowed");
        assert_eq!(run(&mut r, End::Stored), Completion::InputTokenStored);
        assert!(!r.m.input_token_configured());
    }
    // Nor after one that was stored.
    let mut r = Rig::marked(with_token(1));
    r.m.stage_input_token_revocation().expect("allowed");
    run(&mut r, End::Stored);
    r.m.stage_input_token_revocation().expect("allowed");
    run(&mut r, End::Stored);
    assert_eq!(r.ops, [RecordKey::InputToken], "one erase");
}

/// A failed first store may have left something: the revocation that follows erases it.
#[test]
fn a_revocation_after_a_failed_store_erases() {
    let mut r = Rig::marked(installed());
    r.m.stage_input_token(verifier(1)).expect("allowed");
    run(&mut r, End::Failed);
    assert!(!r.m.input_token_configured());
    r.ops.clear();
    r.m.stage_input_token_revocation().expect("allowed");
    assert_eq!(run(&mut r, End::Stored), Completion::InputTokenStored);
    assert_eq!(r.ops, [RecordKey::InputToken]);
}

#[test]
fn an_unreadable_verifier_accepts_no_token_and_is_erased_by_a_revocation() {
    // The empty record is what the map gives for a damaged item.
    for record in [damaged(token_bytes(1)), Vec::new()] {
        let mut flash = installed();
        flash.insert(TOKEN, record);
        let mut r = Rig::marked(flash);
        assert_eq!(accepted(&r.m), None);
        assert!(!r.m.input_token_configured());
        assert_eq!(
            r.m.pin_status(),
            PinStatus::Claimed,
            "PIN access is as before"
        );
        r.m.stage_input_token_revocation().expect("allowed");
        assert_eq!(run(&mut r, End::Stored), Completion::InputTokenStored);
        assert!(!r.flash.contains_key(&TOKEN));
        assert_eq!(r.ops, [RecordKey::InputToken]);
        r.m.stage_input_token(verifier(2)).expect("allowed");
        run(&mut r, End::Stored);
        assert_eq!(accepted(&r.m), Some(2));
    }
}

#[test]
fn scenario_update_with_a_damaged_verifier() {
    assert!(!RecordKey::InputToken.gates_image_mark());
    let mut flash = installed();
    flash.insert(TOKEN, damaged(token_bytes(1)));
    let mut r = Rig::boot(flash.clone());
    assert!(matches!(
        r.m.boot_status(RecordKey::InputToken),
        RecordStatus::Unreadable(_)
    ));
    // Every other record that the mark waits for is as without it.
    let without = load(&installed());
    for key in RecordKey::ALL.into_iter().filter(|k| k.gates_image_mark()) {
        assert_eq!(r.m.boot_status(key), without.boot_status(key), "{key:?}");
    }
    assert_eq!(r.m.warnings(), without.warnings());
    r.m.image_confirmed();
    r.flush();
    assert_eq!(accepted(&r.m), None);
    assert!(!r.m.input_token_configured());
    assert_eq!(r.flash, flash, "nothing is written by itself");
}

// ---- 1.4 what refuses a change ----

/// Both changes are refused alike, and nothing is written.
fn assert_not_allowed(m: &mut ConfigManager, why: StageError) {
    assert_eq!(m.input_token_stage_allowed(), Err(why));
    assert_eq!(m.stage_input_token(verifier(9)), Err(why));
    assert_eq!(m.stage_input_token_revocation(), Err(why));
}

/// The other half of the scenario is in `http_inputs.rs`.
#[test]
fn scenario_unconfirmed_image_refuses_token_changes() {
    assert!(!ROLLBACK_KINDS.contains(&RecordKey::InputToken));
    let mut r = Rig::boot(with_token(1));
    assert_not_allowed(&mut r.m, StageError::ImageNotConfirmed);
    assert_eq!(
        accepted(&r.m),
        Some(1),
        "a refused revocation revokes nothing"
    );
    r.flush();
    assert_eq!((&r.ops, &r.flash), (&vec![], &with_token(1)));
    r.m.image_confirmed();
    assert_eq!(r.m.input_token_stage_allowed(), Ok(()));
}

#[test]
fn only_a_claimed_unit_has_an_input_token() {
    // Credentials lost, or that cannot be read: a verifier left on flash accepts nothing.
    let mut lost = with_token(1);
    lost.remove(&4);
    // Without the installer record either, the unit may be claimed again.
    let mut fresh = lost.clone();
    fresh.remove(&2);
    let mut recovery = with_token(1);
    recovery.insert(4, damaged(credentials_bytes(1, 2)));
    for flash in [lost, fresh.clone(), recovery] {
        let mut r = Rig::marked(flash);
        assert_ne!(r.m.pin_status(), PinStatus::Claimed);
        assert_eq!(accepted(&r.m), None);
        assert_not_allowed(&mut r.m, StageError::NotClaimed);
        r.flush();
        assert_eq!(r.ops, []);
    }
    // Accepted residual (design D3): a new claim puts it in force, and the installer sees it and
    // revokes it.
    let mut r = Rig::marked(fresh);
    let pin = decode_credentials(&credentials_bytes(3, 4)).expect("valid");
    r.m.stage_credentials(pin).expect("unclaimed");
    r.flush();
    assert_eq!(r.completions, [Completion::CredentialsStored]);
    for mut r in [Rig::marked(r.flash.clone()), r] {
        assert_eq!(r.m.pin_status(), PinStatus::Claimed);
        assert_eq!(accepted(&r.m), Some(1));
        assert!(r.m.input_token_configured());
        r.m.stage_input_token_revocation().expect("allowed");
        assert_eq!(run(&mut r, End::Stored), Completion::InputTokenStored);
        assert_eq!(accepted(&load(&r.flash)), None);
    }
}

#[test]
fn one_change_at_a_time() {
    let mut r = Rig::marked(with_token(1));
    r.m.stage_input_token(verifier(2)).expect("allowed");
    assert_not_allowed(&mut r.m, StageError::Busy);
    let op = r.start();
    assert_not_allowed(&mut r.m, StageError::Busy);
    assert_eq!(
        accepted(&r.m),
        Some(1),
        "a refused revocation revokes nothing"
    );
    perform(&mut r, &op, End::Stored);
    assert_eq!(accepted(&r.m), Some(2));
    // The store of another record is no reason to refuse.
    r.m.stage_system(SystemConfig::fail_safe([1, 2, 3]))
        .expect("valid");
    r.m.stage_input_token_revocation().expect("allowed");
    r.flush();
    assert_eq!(accepted(&r.m), None);
    assert!(!r.flash.contains_key(&TOKEN));
}

// ---- 1.4 the factory reset ----

#[test]
fn a_change_waiting_when_a_reset_starts_is_refused() {
    let mut r = Rig::marked(with_token(1));
    r.m.stage_input_token(verifier(2)).expect("allowed");
    r.m.factory_reset(0);
    assert_not_allowed(&mut r.m, StageError::Resetting);
    r.flush();
    let refused = |c: &&Completion| **c == Completion::InputTokenRefused;
    assert_eq!(r.completions.iter().filter(refused).count(), 1);
    assert!(!r.completions.contains(&Completion::InputTokenStored));
    assert!(r.m.reset_complete() && r.flash.is_empty());
}

#[test]
fn a_store_that_ends_after_a_reset_began_is_not_applied() {
    let mut r = Rig::marked(with_token(1));
    r.m.stage_input_token(verifier(2)).expect("allowed");
    let op = r.start();
    r.m.factory_reset(0);
    perform(&mut r, &op, End::Stored);
    assert_eq!(r.completions, [Completion::InputTokenRefused]);
    assert_eq!(accepted(&r.m), Some(1));
    r.flush();
    assert!(r.m.reset_complete() && r.flash.is_empty());
}

/// Power lost after any step of a reset: a verifier is only accepted by a claimed unit, and none is
/// once its record is erased.
#[test]
fn a_reset_cut_after_any_step_never_leaves_a_token_to_an_unclaimed_unit() {
    let mut r = Rig::marked(with_token(1));
    r.m.factory_reset(0);
    let mut erased = false;
    while !r.m.reset_complete() {
        let op = r.start();
        r.complete(&op);
        erased |= op.key() == RecordKey::InputToken;
        let after = load(&r.flash);
        assert_eq!(accepted(&after), (!erased).then_some(1));
        assert_eq!(after.input_token_configured(), !erased);
        if !erased {
            assert_eq!(after.pin_status(), PinStatus::Claimed);
        }
    }
    assert!(erased);
}

// ---- any sequence ----

#[derive(Clone, Copy, Debug)]
enum Act {
    Issue(End),
    Revoke(End),
    Restart,
}

fn act() -> impl Strategy<Value = Act> {
    let end = || {
        prop_oneof![
            4 => Just(End::Stored),
            2 => Just(End::Failed),
            1 => any::<bool>().prop_map(|written| End::TurnedReadOnly { written }),
        ]
    };
    prop_oneof![
        3 => end().prop_map(Act::Issue),
        3 => end().prop_map(Act::Revoke),
        1 => Just(Act::Restart),
    ]
}

proptest! {
    /// Whatever is stored, refused, lost or restarted (I4): a token that a stored change retired is
    /// never accepted again, one under revocation not before a restart, and the answer "stored" is
    /// what a restart gives.
    #[test]
    fn a_retired_token_is_never_accepted(acts in prop::collection::vec(act(), 1..30)) {
        let mut r = Rig::marked(with_token(1));
        let mut issued = 1;
        // Every token below is retired for good; the ones in `revoked` until the restart.
        let mut oldest = 1;
        let mut revoked = 0;
        // Since when the storage refuses every store.
        let mut read_only = false;
        for a in acts {
            let (Act::Issue(end) | Act::Revoke(end)) = a else {
                r = Rig::marked(r.flash);
                (read_only, revoked) = (false, 0);
                prop_assert!(accepted(&r.m).is_none_or(|t| t >= oldest));
                continue;
            };
            let end = if read_only { End::Failed } else { end };
            let before = accepted(&r.m);
            if let Act::Issue(_) = a {
                issued += 1;
                r.m.stage_input_token(verifier(issued)).expect("allowed");
            } else {
                revoked = issued;
                r.m.stage_input_token_revocation().expect("allowed");
                prop_assert_eq!(accepted(&r.m), None);
            }
            let answer = run(&mut r, end);
            read_only |= matches!(end, End::TurnedReadOnly { .. }) && !r.ops.is_empty();
            let now = accepted(&r.m);
            if answer == Completion::InputTokenStored {
                let expected = matches!(a, Act::Issue(_)).then_some(issued);
                oldest = expected.unwrap_or(issued + 1);
                prop_assert_eq!(now, expected);
                prop_assert_eq!(accepted(&load(&r.flash)), expected);
                prop_assert_eq!(r.m.input_token_configured(), expected.is_some());
            } else {
                // The one before, or none: never the new one.
                prop_assert!(now.is_none() || (now == before && matches!(a, Act::Issue(_))));
            }
            prop_assert!(now.is_none_or(|t| t >= oldest && t > revoked));
            r.ops.clear();
        }
    }
}
