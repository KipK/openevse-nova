//! `m4-rfid` tasks 3.3 and 3.4 (specs `local-api`, `api-auth`, `mqtt`), L1: the real router,
//! session check, `config` manager and renderers around one [`Enrollment`], as the glue runs them.
use api::error::ApiError;
use api::rfid::{self, AccessView, Enrollment, Presented, SCAN_MS};
use api::route::{Call, InstallerCall};
use api::state::{RfidView, StateContext, UNKNOWN_BADGE_MS};
use config::{ConfigManager, Op, OpResult, RecordKey, Step};
use evse_core::charger::{Command, RfidAccess};
use evse_core::screen::BadgeAddition;

use crate::charger_support::{normal, ChargerHarness};
use crate::contract::assert_declared;
use crate::installer::Rig;
use crate::link_support::FakeController;
use crate::samples::{error_exchange, exchange, request, route, sample, Exchange};
use crate::state::{context, get_state};

const PATH: &str = "/api/v1/installer/rfid";
const REMOVE: &str = "/api/v1/installer/rfid/remove";
const SCAN: &str = "/api/v1/installer/rfid/scan";
const CANCEL: &str = "/api/v1/installer/rfid/cancel";
const SCHEMA: &str = "InstallerRfid";
/// A number whose bytes and digits appear nowhere else.
const NUMBER: [u8; 7] = [0xde, 0xad, 0xbe, 0xef, 0xfa, 0xce, 0x7b];
const OTHER: [u8; 4] = [0xc4, 0xfe, 0x55, 0x9d];

/// A claimed unit, the addition, the reader's health and the clock.
struct Page {
    rig: Rig,
    scan: Enrollment,
    reader_ready: bool,
    now_ms: u64,
}

fn page() -> Page {
    Page {
        rig: crate::installer_mqtt::rig(),
        scan: Enrollment::new(),
        reader_ready: true,
        now_ms: 0,
    }
}

impl Page {
    fn view(&self) -> AccessView<'_> {
        AccessView {
            settings: self.rig.config.rfid(),
            record_ok: self.rig.config.rfid_policy().record_ok,
            reader_ready: self.reader_ready,
            scan: self.scan.status(self.now_ms),
        }
    }

    /// The writer: each operation due, its completions handed on as the glue does. Returns what
    /// the page's own request gets.
    fn write(&mut self, ok: bool) -> Option<Result<(), ApiError>> {
        let now = self.rig.now();
        let mut answer = None;
        while let Some(step) = self.rig.config.poll_write(now) {
            let completion = match step {
                Step::Run(Op::Write { key, bytes }) => {
                    if ok {
                        self.rig.flash.insert(key as u8, bytes.to_vec());
                    }
                    self.rig.config.done(now, key, OpResult::unlatched(ok))
                }
                Step::Report(completion) => Some(completion),
                other => panic!("no such write here: {other:?}"),
            };
            if let Some(completion) = completion {
                if !self.scan.completed(&completion, self.now_ms) {
                    answer = rfid::stored_result(&completion).or(answer);
                }
            }
        }
        answer
    }

    /// One request as the glue answers it: router, session, then the handler.
    fn call(&mut self, method: &str, path: &str, body: &str) -> Exchange {
        let ex = self
            .try_call(method, path, body)
            .unwrap_or_else(error_exchange);
        assert_declared(method, path, &ex);
        ex
    }

    fn try_call(&mut self, method: &str, path: &str, body: &str) -> Result<Exchange, ApiError> {
        let (ready, now) = (self.reader_ready, self.now_ms);
        let mut scan = core::mem::take(&mut self.scan);
        let staged = self
            .rig
            .installer_call(method, path, body, |rig, call, authorized| {
                let Call::Installer(call, _) = call else {
                    panic!("not an installer route")
                };
                let (config, slots) = (&mut rig.config, rig.slots);
                match call {
                    InstallerCall::GetRfid(g) => {
                        g.open(authorized)?;
                        scan.tick(now, ready);
                        Ok(false)
                    }
                    InstallerCall::PutRfid(g) => {
                        let u = g.open(authorized)?;
                        rfid::set_flags(config, slots, u.required, u.remote_start, ready)?;
                        Ok(true)
                    }
                    InstallerCall::RemoveBadge(g) => {
                        let badge = g.open(authorized)?;
                        rfid::remove(config, slots, &badge.name)?;
                        Ok(true)
                    }
                    InstallerCall::ScanBadge(g) => {
                        let badge = g.open(authorized)?;
                        scan.start(config, slots, &badge.name, ready, now)?;
                        Ok(false)
                    }
                    InstallerCall::CancelScan(g) => {
                        g.open(authorized)?;
                        scan.cancel(now);
                        Ok(false)
                    }
                    other => panic!("not an RFID route: {other:?}"),
                }
            });
        self.scan = scan;
        let result = if staged? {
            self.write(true).expect("one verdict")
        } else {
            Ok(())
        };
        Ok(exchange(|b| rfid::render_put(result, &self.view(), b)))
    }

    fn get(&mut self) -> Exchange {
        let ex = self.call("GET", PATH, "");
        assert_eq!(ex.status, 200, "{}", ex.body);
        ex
    }

    fn present(&mut self, number: &[u8]) -> Presented {
        let slots = self.rig.slots;
        self.scan
            .presented(&mut self.rig.config, slots, number, self.now_ms)
    }

    fn scan_for(&mut self, name: &str) -> Exchange {
        self.call("POST", SCAN, &format!(r#"{{"name":"{name}"}}"#))
    }

    fn add(&mut self, name: &str, number: &[u8]) {
        assert_eq!(self.scan_for(name).status, 200);
        assert_eq!(self.present(number), Presented::Store);
        assert_eq!(self.write(true), None, "not a page's answer");
    }

    fn remove(&mut self, name: &str) -> Exchange {
        self.call("POST", REMOVE, &format!(r#"{{"name":"{name}"}}"#))
    }

    fn flags(&mut self, required: bool, remote_start: bool) -> Exchange {
        let body = format!(r#"{{"required":{required},"remote_start":{remote_start}}}"#);
        self.call("PUT", PATH, &body)
    }
}

fn assert_error(ex: &Exchange, status: u16, code: &str) {
    let want = format!(r#"{{"error":{{"code":"{code}"}}}}"#);
    assert_eq!((ex.status, ex.body.as_str()), (status, want.as_str()));
}

fn assert_scan(ex: &Exchange, waiting: bool, left_s: &str, result: &str) {
    let want = format!(r#""scan":{{"waiting":{waiting},"left_s":{left_s},"result":{result}}}"#);
    assert!(ex.body.contains(&want), "{want}: {}", ex.body);
}

/// The number in no form that a document or a `Debug` could give it.
fn assert_private(text: &str) {
    for part in ["deadbeef", "DEADBEEF", "222,173", "222, 173", "0xde"] {
        assert!(!text.contains(part), "{part} in {text}");
    }
}

#[test]
fn scenario_add_one() {
    let mut p = page();
    let ex = p.scan_for("Anna");
    sample(SCHEMA, "waiting", &ex);
    assert_scan(&ex, true, "60", "null");
    p.now_ms = 20_000;
    assert_scan(&p.get(), true, "40", "null");
    assert_eq!(p.present(&NUMBER), Presented::Store);
    // Being stored: still shown as waiting, and another presentation is consumed.
    assert_eq!(p.present(&OTHER), Presented::Taken);
    p.write(true);
    let ex = p.get();
    sample(SCHEMA, "added", &ex);
    assert_eq!(
        ex.body,
        r#"{"required":false,"remote_start":false,"reader_ok":true,"record_ok":true,"scan":{"waiting":false,"left_s":null,"result":"added"},"badges":["Anna"]}"#
    );
    assert_eq!(p.rig.config.rfid().slot_of(&NUMBER), Some(0));
    assert_private(&ex.body);
    assert_private(&format!("{:?}", p.scan));
    assert_private(&format!("{:?}", p.rig.config.rfid()));
    assert_eq!(p.present(&NUMBER), Presented::NotScanning);
}

#[test]
fn scenario_competing_wait() {
    let mut p = page();
    p.add("Anna", &NUMBER);
    assert_eq!(p.scan_for("Ben").status, 200);
    p.now_ms = 5_000;
    // A second page, then a used name.
    assert_error(&p.scan_for("Chloe"), 409, "scan_running");
    assert_scan(&p.get(), true, "55", "null");
    p.call("POST", CANCEL, "{}");
    assert_error(&p.scan_for("Anna"), 409, "name_taken");
    assert_eq!(p.write(true), None);
    assert!(p.get().body.ends_with(r#""badges":["Anna"]}"#));
}

#[test]
fn scenario_store_that_fails() {
    let mut p = page();
    p.scan_for("Anna");
    assert_eq!(p.present(&NUMBER), Presented::Store);
    // Success is shown on the stored completion only.
    assert_scan(&p.get(), true, "60", "null");
    p.write(false);
    let ex = p.get();
    assert_scan(&ex, false, "null", r#""failed""#);
    assert!(ex.body.ends_with(r#""badges":[]}"#), "{}", ex.body);
}

#[test]
fn nobody_comes() {
    let mut p = page();
    p.scan_for("Anna");
    p.now_ms = SCAN_MS - 1;
    assert_scan(&p.get(), true, "1", "null");
    p.now_ms = SCAN_MS;
    assert_scan(&p.get(), false, "null", r#""expired""#);
    // At 60 s the badge is an ordinary tap, and another addition can start.
    assert_eq!(p.present(&NUMBER), Presented::NotScanning);
    assert_eq!(p.scan_for("Anna").status, 200);
    p.now_ms += SCAN_MS;
    assert_eq!(p.present(&NUMBER), Presented::NotScanning, "not ticked");
    assert_eq!(p.scan_for("Anna").status, 200);
}

#[test]
fn a_known_badge_ends_the_wait_and_taps_nothing() {
    let mut p = page();
    p.add("Anna", &NUMBER);
    p.scan_for("Ben");
    assert_eq!(p.present(&NUMBER), Presented::Taken);
    assert_scan(&p.get(), false, "null", r#""already_known""#);
}

#[test]
fn a_random_number_fails_and_a_stored_one_of_seven_bytes_does_not() {
    let mut p = page();
    p.scan_for("Phone");
    assert_eq!(p.present(&[0x08, 1, 2, 3]), Presented::Taken);
    assert_scan(&p.get(), false, "null", r#""failed""#);
    assert!(p.rig.config.rfid().badges().next().is_none());
    p.add("Card", &[0x08, 1, 2, 3, 4, 5, 6]);
}

#[test]
fn cancel_and_reader_failure_store_nothing() {
    let mut p = page();
    p.scan_for("Anna");
    let ex = p.call("POST", CANCEL, "{}");
    sample(SCHEMA, "cancelled", &ex);
    assert_scan(&ex, false, "null", r#""cancelled""#);
    // Without a wait it changes nothing.
    p.scan_for("Anna");
    p.present(&NUMBER);
    p.call("POST", CANCEL, "{}");
    p.write(true);
    assert_scan(&p.get(), false, "null", r#""added""#);
    p.scan_for("Ben");
    p.scan.tick(1, false);
    assert_scan(&p.get(), false, "null", r#""failed""#);
    assert_eq!(p.present(&OTHER), Presented::NotScanning);
}

/// Spec `controller-display` "The addition of a badge is followed at the charger": what the display
/// is told, for 5 s after the end.
#[test]
fn the_display_follows_the_addition() {
    use BadgeAddition::{Added, AlreadyStored, NotAdded, Waiting};
    let mut p = page();
    assert_eq!(p.scan.shown(0), None);
    p.now_ms = 1_000;
    p.scan_for("Anna");
    assert_eq!(p.scan.shown(1_000), Some(Waiting));
    // Added once it is stored, not before.
    p.present(&NUMBER);
    assert_eq!(p.scan.shown(3_000), Some(Waiting));
    p.now_ms = 3_000;
    p.write(true);
    assert_eq!(p.scan.shown(3_000 + UNKNOWN_BADGE_MS - 1), Some(Added));
    assert_eq!(p.scan.shown(3_000 + UNKNOWN_BADGE_MS), None);
    // A new wait takes the place of the last result.
    p.scan_for("Ben");
    assert_eq!(p.scan.shown(3_000), Some(Waiting));
    p.present(&NUMBER);
    assert_eq!(p.scan.shown(3_000), Some(AlreadyStored));
    // A store that fails, a phone, a reader that fails, nobody.
    p.scan_for("Ben");
    p.present(&OTHER);
    p.write(false);
    assert_eq!(p.scan.shown(3_000), Some(NotAdded));
    p.scan_for("Ben");
    p.present(&[0x08, 1, 2, 3]);
    assert_eq!(p.scan.shown(3_000), Some(NotAdded));
    p.scan_for("Ben");
    p.scan.tick(4_000, false);
    assert_eq!(p.scan.shown(4_000), Some(NotAdded));
    p.scan_for("Ben");
    let end = 3_000 + SCAN_MS;
    p.scan.tick(end, true);
    assert_eq!(p.scan.shown(end), Some(NotAdded));
    assert_eq!(p.scan.shown(end + UNKNOWN_BADGE_MS), None);
    // Added, then tried at once: the display answers the tap.
    p.now_ms = 100_000;
    p.add("Ben", &OTHER);
    assert_eq!(p.scan.shown(100_000), Some(Added));
    assert_eq!(p.present(&OTHER), Presented::NotScanning);
    assert_eq!(p.scan.shown(100_000), None);
    assert_scan(&p.get(), false, "null", r#""added""#);
    // Cancelled from a page: nothing to say at the charger.
    p.scan_for("Chloe");
    p.call("POST", CANCEL, "{}");
    assert_eq!(p.scan.shown(p.now_ms), None);
}

/// The writer is busy with another page's change when the badge comes: reported, not lost.
#[test]
fn a_change_in_flight_keeps_its_own_answer() {
    let mut p = page();
    p.add("Anna", &NUMBER);
    p.scan_for("Ben");
    let slots = p.rig.slots;
    rfid::set_flags(&mut p.rig.config, slots, true, false, true).expect("staged");
    assert_eq!(p.present(&OTHER), Presented::Taken);
    assert_scan(&p.get(), false, "null", r#""failed""#);
    assert_eq!(p.write(true), Some(Ok(())), "the page's answer");
    // The reverse: while a badge is stored, a page's change is refused and gets no verdict.
    p.scan_for("Ben");
    assert_eq!(p.present(&OTHER), Presented::Store);
    assert_error(&p.remove("Anna"), 503, "busy");
    assert_error(&p.flags(false, false), 503, "busy");
    assert_eq!(p.write(true), None);
    assert_scan(&p.get(), false, "null", r#""added""#);
}

#[test]
fn invalid_names_are_400() {
    let mut p = page();
    for name in ["", "   ", "a\\nb", "a name of twenty-one!"] {
        assert_error(&p.scan_for(name), 400, "invalid_body");
    }
    // 20 bytes, of two-byte characters too.
    assert_eq!(p.scan_for("éééééééééé").status, 200);
}

#[test]
fn a_full_list_is_409_and_its_names_fit_the_reply() {
    let mut p = page();
    for n in 0..16u8 {
        // `"` doubles in JSON.
        let name = format!("{}{n:02}", "\"".repeat(18));
        p.add_raw(&name, [0xa0, n, 2, 3, 4, 5, 6, 7, 8, 9]);
    }
    assert_error(&p.scan_for("One more"), 409, "list_full");
    let ex = p.get();
    sample(SCHEMA, "full", &ex);
    assert!(
        ex.body.len() > 600 && ex.body.len() < 900,
        "{}",
        ex.body.len()
    );
}

impl Page {
    /// An addition with a name that is not written into a JSON body.
    fn add_raw(&mut self, name: &str, number: [u8; 10]) {
        let slots = self.rig.slots;
        self.scan
            .start(&self.rig.config, slots, name, true, self.now_ms)
            .expect("started");
        assert_eq!(self.present(&number), Presented::Store);
        self.write(true);
    }
}

#[test]
fn scenario_missing_prerequisites() {
    let mut p = page();
    assert_error(&p.flags(true, false), 409, "badge_required");
    p.add("Anna", &NUMBER);
    p.reader_ready = false;
    assert_error(&p.flags(true, false), 409, "reader_unavailable");
    assert_error(&p.scan_for("Ben"), 409, "reader_unavailable");
    p.reader_ready = true;
    assert_eq!(p.flags(true, true).status, 200);
    assert_error(&p.remove("Anna"), 409, "badge_required");
    assert_error(&p.remove("Nobody"), 404, "not_found");
    let ex = p.get();
    assert!(
        ex.body
            .starts_with(r#"{"required":true,"remote_start":true,"#),
        "{}",
        ex.body
    );
}

#[test]
fn scenario_recovery() {
    let mut p = page();
    p.add("Anna", &NUMBER);
    p.flags(true, true);
    p.reader_ready = false;
    // A failed reader holds nothing closed: each option can still be turned off.
    assert_eq!(p.flags(true, false).status, 200);
    let ex = p.flags(false, false);
    sample(SCHEMA, "recovered", &ex);
    assert!(ex
        .body
        .starts_with(r#"{"required":false,"remote_start":false,"reader_ok":false,"#));
    assert!(ex.body.ends_with(r#""badges":["Anna"]}"#), "{}", ex.body);
}

#[test]
fn a_damaged_record_leads_to_the_explicit_reset() {
    let mut p = page();
    p.add("Anna", &NUMBER);
    let key = RecordKey::Rfid as u8;
    p.rig.flash.get_mut(&key).expect("stored")[0] ^= 0xff;
    let items: Vec<_> = p
        .rig
        .flash
        .iter()
        .map(|(k, bytes)| (record_key(*k), bytes.as_slice()))
        .collect();
    let mut config = ConfigManager::load(&items, [1, 2, 3]);
    config.image_confirmed();
    p.rig.config = config;
    p.reader_ready = false;
    assert!(p.get().body.contains(r#""record_ok":false"#));
    assert_error(&p.flags(true, false), 409, "settings_unreadable");
    assert_error(&p.remove("Anna"), 409, "settings_unreadable");
    assert_error(&p.scan_for("Ben"), 409, "settings_unreadable");
    let ex = p.flags(false, false);
    assert_eq!(ex.status, 200, "{}", ex.body);
    assert!(ex.body.contains(r#""record_ok":true"#));
    assert!(ex.body.ends_with(r#""badges":[]}"#), "{}", ex.body);
}

fn record_key(id: u8) -> RecordKey {
    config::RESET_ORDER
        .into_iter()
        .find(|key| *key as u8 == id)
        .expect("a record")
}

#[test]
fn an_unconfirmed_image_refuses_every_store() {
    let mut p = page();
    let mut config = ConfigManager::load(
        &[(
            RecordKey::Credentials,
            &p.rig.flash[&(RecordKey::Credentials as u8)],
        )],
        [1, 2, 3],
    );
    core::mem::swap(&mut p.rig.config, &mut config);
    assert_error(&p.flags(false, false), 409, "image_not_confirmed");
    assert_error(&p.remove("Anna"), 409, "image_not_confirmed");
    assert_error(&p.scan_for("Anna"), 409, "image_not_confirmed");
    assert_eq!(p.write(true), None);
}

#[test]
fn changes_are_refused_while_the_reset_latch_is_taken() {
    let mut p = page();
    p.add("Anna", &NUMBER);
    p.scan_for("Ben");
    let reset = p.rig.slots.submit_exclusive(Command::Pause, p.now_ms);
    let reset = reset.expect("latched");
    assert_eq!(p.present(&OTHER), Presented::Taken);
    assert_scan(&p.get(), false, "null", r#""failed""#);
    assert_error(&p.flags(false, false), 503, "busy");
    assert_error(&p.remove("Anna"), 503, "busy");
    assert_error(&p.scan_for("Ben"), 503, "busy");
    assert_eq!(p.write(true), None);
    drop(reset);
    assert_eq!(p.flags(false, false).status, 200);
}

#[test]
fn scenario_access_stays_private() {
    let mut p = page();
    p.add("Anna", &NUMBER);
    p.rig = p.rig.with_every_page_open();
    p.rig.config.image_confirmed();
    for (method, path, body) in [
        ("GET", PATH, ""),
        ("PUT", PATH, r#"{"required":false,"remote_start":false}"#),
        ("POST", REMOVE, r#"{"name":"Anna"}"#),
        ("POST", SCAN, r#"{"name":"Ben"}"#),
        ("POST", CANCEL, "{}"),
    ] {
        let ex = p.call(method, path, body);
        assert_error(&ex, 401, "unauthorized");
    }
    assert_eq!(p.write(true), None);
    assert!(!p.scan.status(0).waiting);
    assert_eq!(p.rig.config.rfid().badges().count(), 1);
}

// ---- "Public access status" ----------------------------------------------------------------

fn rfid_view(access: RfidAccess, unknown_badge_at_ms: Option<u64>) -> StateContext {
    StateContext {
        rfid: RfidView {
            access,
            remote_start: true,
            unknown_badge_at_ms,
        },
        ..context()
    }
}

#[test]
fn the_state_shows_the_access_and_no_identity() {
    let h = ChargerHarness::new(
        evse_core::charger::ChargerConfig::new(0),
        normal(6000),
        FakeController::idle_v9(),
    );
    for (access, name) in [
        (RfidAccess::Free, "off"),
        (RfidAccess::Waiting, "waiting"),
        (RfidAccess::Granted, "granted"),
        (RfidAccess::ReaderError, "reader_error"),
        (RfidAccess::SettingsError, "settings_error"),
    ] {
        let ex = get_state(&h, 0, &rfid_view(access, None), name);
        let want = format!(r#""rfid":"{name}","remote_start":true,"#);
        assert!(ex.body.contains(&want), "{want}: {}", ex.body);
    }
}

#[test]
fn scenario_unknown_badge() {
    let h = ChargerHarness::started(FakeController::idle_v9(), 16_000);
    let at = h.now;
    let shown = |now_ms, access| {
        let body = get_state(&h, now_ms, &rfid_view(access, Some(at)), "unknown_badge").body;
        body.split(r#""rfid":""#)
            .nth(1)
            .and_then(|rest| rest.split('"').next())
            .map(String::from)
            .expect("an rfid member")
    };
    assert_eq!(shown(at, RfidAccess::Waiting), "unknown_badge");
    assert_eq!(
        shown(at + UNKNOWN_BADGE_MS - 1, RfidAccess::Waiting),
        "unknown_badge"
    );
    assert_eq!(shown(at + UNKNOWN_BADGE_MS, RfidAccess::Waiting), "waiting");
    // It replaces `waiting` only.
    for access in [RfidAccess::Granted, RfidAccess::ReaderError] {
        assert_ne!(shown(at, access), "unknown_badge");
    }
}

/// A unit that needs a badge, a car connected and past the minimum off time.
fn protected_unit(remote_start: bool) -> ChargerHarness {
    let mut car = FakeController::charging_v9();
    car.ev_flag = true;
    let mut h = ChargerHarness::started(car, 16_000);
    h.set_access(true, remote_start);
    h.advance(40_000);
    h
}

#[test]
fn scenario_anonymous_resume() {
    let mut h = protected_unit(false);
    let call = route(&request("POST", "/api/v1/commands/resume", "{}")).expect("routed");
    let Call::Command(command) = call else {
        panic!("not a command")
    };
    assert_eq!(command, Command::Resume);
    let refused = h.command(command).expect_err("refused");
    let ex = error_exchange(refused.into());
    assert_eq!(ex.status, 409);
    assert_eq!(
        ex.body,
        r#"{"error":{"code":"gate_closed","gates":["rfid"]}}"#
    );
    let ctx = rfid_view(h.access(), None);
    let state = get_state(&h, h.now, &ctx, "rfid_gate");
    assert!(
        state
            .body
            .contains(r#""closed_gates":["rfid"],"rfid":"waiting""#),
        "{}",
        state.body
    );
}

#[test]
fn scenario_explicit_opt_in() {
    let mut h = protected_unit(true);
    h.command(Command::Resume).expect("accepted");
    let state = get_state(&h, h.now, &rfid_view(h.access(), None), "remote_granted");
    assert!(state.body.contains(r#""rfid":"granted""#), "{}", state.body);
}
