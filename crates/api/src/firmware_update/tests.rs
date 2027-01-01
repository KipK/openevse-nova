//! `m1-ota` task 2.4 (admission, `Switched`, DTOs) and task 2.5 (the foreign-image rule), L1.
//! The glue is played by the tests: they build the [`Unit`] the way the firmware reads it.

use std::format;
use std::string::String;
use std::vec::Vec;

use evse_core::charger::{Charger, ChargerConfig, UserSettings};
use proptest::prelude::*;
use rapi::link::{InstallerNotSent, Observed, Snapshot as LinkSnapshot};
use rapi::InstallerCommand;

use super::*;
use crate::guard::HostPolicy;
use crate::installer_auth::tests::{b64, pin_body, Rig};
use crate::installer_auth::PinCheckStep;
use crate::pin::STEP_ITERATIONS;
use crate::queue::InstallerWait;
use crate::state::{state_doc, FirmwareProgress, Snapshot, StateContext};

const POLICY: HostPolicy = HostPolicy {
    hostname: "nova-a1b2c3",
    ipv4: &[],
    extra_host_names: &[],
};
const PIN: &str = "482916";
/// The 4 MB layout's slots (design D1 facts): 1,966,080 B each.
const SLOT_4MB: u32 = 1_966_080;
/// The 16 MB layout's slots: 6,553,600 B each.
const SLOT_16MB: u32 = 6_553_600;

fn ota(size: u32, capacity: u32) -> OtaState {
    OtaState {
        target: Some(Slot {
            offset: 0x1f0000,
            size,
        }),
        flash_capacity: capacity,
        confirmed: true,
    }
}

fn ota_4mb() -> OtaState {
    ota(SLOT_4MB, 4 * 1024 * 1024)
}

/// As in the firmware (`ota`), including two HTTP reply buffers in both reserves.
fn heap_ok() -> Heap {
    Heap {
        free_bytes: 105_000,
        work_block_bytes: 5_544,
        reserve_full_bytes: 57_496,
        reserve_held_bytes: 45_208,
    }
}

/// The unit's shared state, owned by the test as the firmware's statics are.
struct Statics {
    slots: Slots,
    hub: Hub,
    latch: UpdateLatch,
}

impl Statics {
    fn new() -> Self {
        Self {
            slots: Slots::new(),
            hub: Hub::new(),
            latch: UpdateLatch::new(),
        }
    }

    fn unit(&self) -> Unit<'_, '_> {
        Unit {
            ota: Some(ota_4mb()),
            storage_read_only: false,
            interface: Interface::Station,
            heap: heap_ok(),
            charger: None,
            slots: &self.slots,
            hub: &self.hub,
            latch: &self.latch,
        }
    }
}

fn request<'a>(token: Option<&'a [u8]>, pin: Option<&'a [u8]>, length: u64) -> Request<'a> {
    Request {
        method: b"POST",
        path: PATH,
        query: b"",
        host: Some(b"nova-a1b2c3.local"),
        origin: None,
        content_type: Some(b"application/octet-stream"),
        authorization: token,
        installer_pin: pin,
        content_length: ContentLength::Bytes(length),
    }
}

struct Session {
    rig: Rig,
}

/// What the client holds: its session token and the PIN header; requests borrow it.
struct Creds {
    token: Vec<u8>,
    pin: Vec<u8>,
}

impl Creds {
    fn request(&self, length: u64) -> Request<'_> {
        request(Some(&self.token), Some(&self.pin), length)
    }
}

impl Session {
    fn new() -> (Self, Creds) {
        let mut rig = Rig::claimed(PIN);
        let token = rig.login(PIN).unwrap();
        let creds = Creds {
            token,
            pin: b64(PIN.as_bytes()),
        };
        (Self { rig }, creds)
    }

    fn admit<'a>(
        &mut self,
        req: &Request<'_>,
        unit: &Unit<'a, '_>,
    ) -> Result<(UploadCheck, Held<'a>), ApiError> {
        admit(&POLICY, req, unit, &mut self.rig.auth, self.rig.now_ms)
    }

    /// Admission and the PIN check to its end: the upload that may stream.
    fn upload<'a>(
        &mut self,
        req: &Request<'_>,
        unit: &Unit<'a, '_>,
    ) -> Result<Upload<'a>, ApiError> {
        self.upload_with(req, unit, None, 1)
    }

    /// [`Self::upload`] with the snapshot and the upload number the glue gives `Held::matched`.
    fn upload_with<'a>(
        &mut self,
        req: &Request<'_>,
        unit: &Unit<'a, '_>,
        view: Option<&ChargerView<'_>>,
        number: u32,
    ) -> Result<Upload<'a>, ApiError> {
        let (check, held) = self.admit(req, unit)?;
        self.checked(check, held, view, number)
    }

    /// The PIN check of an admitted upload, to its end.
    fn checked<'a>(
        &mut self,
        check: UploadCheck,
        held: Held<'a>,
        view: Option<&ChargerView<'_>>,
        number: u32,
    ) -> Result<Upload<'a>, ApiError> {
        let mut check = match check {
            UploadCheck::Pin(check) => check,
            UploadCheck::Open(proof) => return held.matched(proof, view, number),
        };
        loop {
            match self
                .rig
                .auth
                .step_pin_check(check, STEP_ITERATIONS, self.rig.now_ms)?
            {
                PinCheckStep::Pending(next) => check = next,
                PinCheckStep::Matched(proof) => return held.matched(proof.into(), view, number),
            }
        }
    }

    fn refused(&mut self, req: &Request<'_>, unit: &Unit<'_, '_>) -> ApiError {
        match self.admit(req, unit) {
            Ok(_) => panic!("admitted"),
            Err(e) => e,
        }
    }
}

fn assert_nothing_held(s: &Statics) {
    assert_eq!(s.hub.clients(), 0, "hub slot released");
    assert!(s.latch.take().is_ok(), "update latch released");
}

// ---- 2.4: the admission and refusal scenarios ------------------------------------------------

#[test]
fn scenario_upload_after_the_image_was_marked_valid() {
    let (mut s, c) = Session::new();
    let st = Statics::new();
    let unit = st.unit();
    let upload = s.upload(&c.request(935_312), &unit).expect("accepted");
    assert_eq!(upload.fits(935_312), Ok(935_312));
    assert_eq!(upload.target().size, SLOT_4MB);
    assert!(!upload.foreign_confirmed());
    assert_eq!(st.hub.clients(), 1, "the upload holds a hub slot");
    drop(upload);
    assert_nothing_held(&st);
}

#[test]
fn scenario_upload_without_a_session() {
    let (mut s, c) = Session::new();
    let st = Statics::new();
    let req = request(None, Some(&c.pin), 935_312);
    assert_eq!(s.refused(&req, &st.unit()), ApiError::Unauthorized);
    assert_nothing_held(&st);
}

#[test]
fn scenario_multipart_upload() {
    let (mut s, c) = Session::new();
    let st = Statics::new();
    let mut req = c.request(935_312);
    for ct in [
        b"multipart/form-data; boundary=x".as_slice(),
        b"application/octet-stream; charset=x",
        b"application/json",
    ] {
        req.content_type = Some(ct);
        assert_eq!(s.refused(&req, &st.unit()), ApiError::UnsupportedMediaType);
    }
    req.content_type = None;
    assert_eq!(s.refused(&req, &st.unit()), ApiError::UnsupportedMediaType);
    // Case-insensitive, no parameter.
    req.content_type = Some(b"Application/Octet-Stream");
    assert!(s.admit(&req, &st.unit()).is_ok());
}

#[test]
fn scenario_chunked_upload() {
    let (mut s, c) = Session::new();
    let st = Statics::new();
    let mut req = c.request(0);
    req.content_length = ContentLength::Malformed;
    assert_eq!(s.refused(&req, &st.unit()), ApiError::InvalidBody);
    req.content_length = ContentLength::Absent;
    assert_eq!(s.refused(&req, &st.unit()), ApiError::LengthRequired);
    assert_eq!(ApiError::LengthRequired.status(), 411);
    assert_eq!(ApiError::LengthRequired.code(), "length_required");
}

#[test]
fn scenario_valid_session_without_the_pin_at_admission() {
    let (mut s, c) = Session::new();
    let st = Statics::new();
    let req = request(Some(&c.token), None, 935_312);
    assert_eq!(s.refused(&req, &st.unit()), ApiError::PinRequired);
    assert_eq!(ApiError::PinRequired.code(), "pin_required");
    assert_nothing_held(&st);
}

#[test]
fn scenario_upstream_16mb_build_on_a_4mb_layout() {
    let (mut s, c) = Session::new();
    let st = Statics::new();
    assert_eq!(
        s.refused(&c.request(2_026_720), &st.unit()),
        ApiError::ImageTooLarge {
            max_bytes: 1_966_080
        }
    );
    assert_nothing_held(&st);
}

#[test]
fn scenario_same_image_on_a_16mb_layout() {
    let (mut s, c) = Session::new();
    let st = Statics::new();
    let mut unit = st.unit();
    unit.ota = Some(ota(SLOT_16MB, 16 * 1024 * 1024));
    let upload = s.upload(&c.request(2_026_720), &unit).expect("size passes");
    assert_eq!(upload.fits(2_026_720), Ok(2_026_720));
}

#[test]
fn scenario_upload_before_the_ota_layout_is_known() {
    let (mut s, c) = Session::new();
    let st = Statics::new();
    let mut unit = st.unit();
    unit.ota = None;
    // Whatever the length: the 413 step answers 409 while nothing is published.
    for length in [935_312, 9_000_000] {
        assert_eq!(
            s.refused(&c.request(length), &unit),
            ApiError::OtaUnavailable
        );
    }
    // Before the access checks, as the 413 step is: no session needed to learn it.
    let req = request(None, None, 935_312);
    assert_eq!(s.refused(&req, &unit), ApiError::OtaUnavailable);
    assert_nothing_held(&st);
}

#[test]
fn ota_unavailable_for_a_table_that_is_not_an_ota_layout_or_ends_past_the_flash() {
    let (mut s, c) = Session::new();
    let st = Statics::new();
    let mut unit = st.unit();
    unit.ota = Some(OtaState {
        target: None,
        ..ota_4mb()
    });
    assert_eq!(
        s.refused(&c.request(935_312), &unit),
        ApiError::OtaUnavailable
    );
    // The slot ends past the capacity: 0x1f0000 + 1,966,080 > 2 MiB.
    unit.ota = Some(ota(SLOT_4MB, 2 * 1024 * 1024));
    assert_eq!(
        s.refused(&c.request(935_312), &unit),
        ApiError::OtaUnavailable
    );
    // Exactly at the end of the flash is usable.
    unit.ota = Some(ota(SLOT_4MB, 0x1f0000 + SLOT_4MB));
    assert!(s.admit(&c.request(935_312), &unit).is_ok());
}

#[test]
fn scenario_read_only_storage() {
    let (mut s, c) = Session::new();
    let st = Statics::new();
    let mut unit = st.unit();
    unit.storage_read_only = true;
    assert_eq!(
        s.refused(&c.request(935_312), &unit),
        ApiError::OtaUnavailable
    );
    assert_nothing_held(&st);
    // At the switch too: the storage latched read-only after admission.
    unit.storage_read_only = false;
    let upload = s.upload(&c.request(935_312), &unit).unwrap();
    assert_eq!(
        upload.switch(true, 0).unwrap_err(),
        ApiError::OtaUnavailable
    );
    assert!(!st.slots.is_switched(), "nothing switched");
    assert!(st.latch.take().is_ok(), "released");
}

#[test]
fn scenario_upload_right_after_an_ota_boot() {
    let (mut s, c) = Session::new();
    let st = Statics::new();
    let mut unit = st.unit();
    unit.ota = Some(OtaState {
        confirmed: false,
        ..ota_4mb()
    });
    assert_eq!(
        s.refused(&c.request(935_312), &unit),
        ApiError::ImageNotConfirmed
    );
    assert_nothing_held(&st);
}

#[test]
fn scenario_second_upload_during_an_update() {
    let (mut s, c) = Session::new();
    let st = Statics::new();
    let unit = st.unit();
    let first = s.upload(&c.request(935_312), &unit).unwrap();
    assert_eq!(
        s.refused(&c.request(935_312), &unit),
        ApiError::UpdateInProgress
    );
    // The first update continues, and its slot is the only one taken.
    assert_eq!(st.hub.clients(), 1);
    drop(first);
    assert!(s.upload(&c.request(935_312), &unit).is_ok(), "latch freed");
}

#[test]
fn scenario_upload_with_the_long_lived_slots_full() {
    let (mut s, c) = Session::new();
    let st = Statics::new();
    let unit = st.unit();
    let _a = st.hub.admit(Interface::Station).unwrap();
    let _b = st.hub.admit(Interface::Station).unwrap();
    let _c = st.hub.admit(Interface::Station).unwrap();
    let _d = st.hub.admit(Interface::Station).unwrap();
    assert_eq!(
        s.refused(&c.request(935_312), &unit),
        ApiError::TooManyClients
    );
    assert_eq!(st.hub.clients(), 4, "the other connections are unchanged");
    assert!(st.latch.take().is_ok(), "the latch was released");
}

#[test]
fn an_upload_counts_in_the_hub_totals_and_the_ap_cap() {
    let (mut s, c) = Session::new();
    let st = Statics::new();
    let unit = st.unit();
    let upload = s.upload(&c.request(935_312), &unit).unwrap();
    // 1 upload + 3 clients fill the four slots: a WebSocket client is refused.
    let _a = st.hub.admit(Interface::Station).unwrap();
    let _b = st.hub.admit(Interface::Station).unwrap();
    let _c = st.hub.admit(Interface::Station).unwrap();
    assert_eq!(
        st.hub.admit(Interface::Station).err(),
        Some(ApiError::TooManyClients)
    );
    drop((upload, _a, _b, _c));
    // One AP client leaves no AP room for an upload through the AP, but room through the station.
    let _ap = st.hub.admit(Interface::AccessPoint).unwrap();
    let mut ap_unit = st.unit();
    ap_unit.interface = Interface::AccessPoint;
    assert_eq!(
        s.refused(&c.request(935_312), &ap_unit),
        ApiError::TooManyClients
    );
    assert!(s.upload(&c.request(935_312), &st.unit()).is_ok());
    // An upload through the AP takes the one AP slot: no WebSocket client through it after.
    drop(_ap);
    let up = s.upload(&c.request(935_312), &ap_unit).unwrap();
    assert_eq!(
        st.hub.admit(Interface::AccessPoint).err(),
        Some(ApiError::TooManyClients)
    );
    drop(up);
}

#[test]
fn a_hub_upload_slot_gets_no_events_and_polls_nothing() {
    let st = Statics::new();
    let slot = st.hub.admit_upload(Interface::Station).unwrap();
    st.hub.push_event(evse_core::charger::Event {
        seq: 1,
        at_ms: 0,
        kind: evse_core::charger::EventKind::Link(evse_core::charger::LinkStatus::Up),
    });
    let snapshot = idle_snapshot(0);
    let mut buf = [0u8; crate::ws::FRAME_BUF];
    assert_eq!(
        slot.poll(0, &snapshot, &context(None), info, &mut buf),
        Ok(None)
    );
}

#[test]
fn scenario_heap_too_low_for_an_update() {
    let (mut s, c) = Session::new();
    let st = Statics::new();
    let mut unit = st.unit();
    // free - block = 39,999 < reserve 40,000.
    unit.heap = Heap {
        free_bytes: 46_999,
        work_block_bytes: 7_000,
        reserve_full_bytes: 40_000,
        reserve_held_bytes: 40_000,
    };
    assert_eq!(s.refused(&c.request(935_312), &unit), ApiError::Busy);
    assert_nothing_held(&st);
    // Exactly the reserve left is enough.
    unit.heap.free_bytes = 47_000;
    assert!(s.admit(&c.request(935_312), &unit).is_ok());
}

/// Spec scenario "Image larger than free RAM": the admission of an image several times the free
/// heap (the upstream 16 MB build into a 16 MB slot, about 105 KB free) asks only for the work
/// block and the reserve; the body streams through that block (firmware `http/upload.rs`, L2 heap
/// figures in task 4.1).
#[test]
fn scenario_image_larger_than_free_ram() {
    let (mut s, c) = Session::new();
    let st = Statics::new();
    let mut unit = st.unit();
    unit.ota = Some(ota(SLOT_16MB, 16 * 1024 * 1024));
    let upload = s.upload(&c.request(1_848_192), &unit).unwrap();
    let total_bytes = upload.fits(1_848_192).unwrap();
    assert_eq!(total_bytes, 1_848_192);
    assert!(total_bytes > unit.heap.free_bytes);
}

#[test]
fn the_heap_rule_does_not_overflow() {
    let h = Heap {
        free_bytes: u32::MAX,
        work_block_bytes: u32::MAX,
        reserve_full_bytes: u32::MAX,
        reserve_held_bytes: u32::MAX,
    };
    assert!(!h.allows(true));
    assert!(!h.allows(false));
}

#[test]
fn a_factory_reset_holding_its_latch_makes_an_upload_busy() {
    let (mut s, c) = Session::new();
    let st = Statics::new();
    let unit = st.unit();
    let hold = st
        .slots
        .submit_exclusive(
            evse_core::charger::Command::SetMode(evse_core::charger::Mode::Off),
            0,
        )
        .expect("latched");
    assert_eq!(s.refused(&c.request(935_312), &unit), ApiError::Busy);
    assert_nothing_held(&st);
    drop(hold);
}

/// A command for the controller, from the same session (`m3-controller-installer-tools` D11).
fn ask<'a>(
    s: &mut Session,
    c: &Creds,
    slots: &'a Slots,
    command: InstallerCommand,
) -> Result<InstallerWait<'a>, InstallerNotSent> {
    let now_ms = s.rig.now_ms;
    let granted = s.rig.auth.grant(command, Some(&c.token), now_ms).unwrap();
    slots.installer_free(true, now_ms)?;
    slots.ask_installer(granted, now_ms)
}

#[test]
fn a_command_for_the_controller_that_has_not_ended_makes_an_upload_busy() {
    let (mut s, c) = Session::new();
    let st = Statics::new();
    let unit = st.unit();
    for command in [
        InstallerCommand::RestartController,
        InstallerCommand::SetCableDetection(true),
    ] {
        let wait = ask(&mut s, &c, &st.slots, command).unwrap();
        assert_eq!(s.refused(&c.request(935_312), &unit), ApiError::Busy);
        assert_nothing_held(&st);
        drop(wait);
        assert!(s.upload(&c.request(935_312), &unit).is_ok());
    }
}

/// From the admission, which a foreign image too goes through, to the end of the upload; and after
/// it once the unit has switched.
#[test]
fn an_upload_makes_a_command_for_the_controller_busy() {
    let (mut s, c) = Session::new();
    let st = Statics::new();
    let unit = st.unit();
    let on = InstallerCommand::SetCableDetection(true);
    let busy = |s: &mut Session| {
        let refused = ask(s, &c, &st.slots, on);
        assert_eq!(refused.unwrap_err(), InstallerNotSent::Busy);
    };
    let (check, held) = s.admit(&c.request(935_312), &unit).unwrap();
    assert_eq!(st.slots.update_hold(), 0, "the link is told nothing yet");
    busy(&mut s);
    let upload = s.checked(check, held, None, 1).unwrap();
    busy(&mut s);
    drop(upload);
    drop(ask(&mut s, &c, &st.slots, on).unwrap());
    // The hold alone, as the charger loop reads it.
    let hold = st.slots.raise_hold(7);
    busy(&mut s);
    drop(hold);
    // Abandoned before the end of the PIN check, too.
    drop(s.admit(&c.request(935_312), &unit).unwrap());
    drop(ask(&mut s, &c, &st.slots, on).unwrap());
}

#[test]
fn a_command_for_the_controller_is_busy_from_the_switch_to_the_restart() {
    let (mut s, c) = Session::new();
    let st = Statics::new();
    let unit = st.unit();
    let upload = s.upload(&c.request(935_312), &unit).unwrap();
    let restart = upload.switch(false, 0).unwrap().switched();
    let on = InstallerCommand::SetCableDetection(true);
    let refused = ask(&mut s, &c, &st.slots, on);
    assert_eq!(refused.unwrap_err(), InstallerNotSent::Busy);
    drop(restart);
}

#[test]
fn the_admission_checks_run_in_the_order_of_the_design() {
    // Everything wrong at once; fix one cause at a time, in the documented order.
    let (mut s, c) = Session::new();
    let st = Statics::new();
    let _ws: Vec<_> = (0..crate::ws::MAX_CLIENTS)
        .map(|_| st.hub.admit(Interface::Station).unwrap())
        .collect();
    let hold = st
        .slots
        .submit_exclusive(
            evse_core::charger::Command::SetMode(evse_core::charger::Mode::Off),
            0,
        )
        .unwrap();
    let busy = st.latch.take().unwrap();
    let mut unit = st.unit();
    unit.ota = Some(OtaState {
        confirmed: false,
        ..ota_4mb()
    });
    unit.storage_read_only = true;
    unit.heap.free_bytes = 0;
    let order = [
        ApiError::OtaUnavailable,
        ApiError::Busy,
        ApiError::UpdateInProgress,
        ApiError::ImageNotConfirmed,
        ApiError::TooManyClients,
        ApiError::Busy,
    ];
    let req = request(Some(&c.token), None, 935_312);
    assert_eq!(s.refused(&req, &unit), order[0]);
    unit.storage_read_only = false;
    assert_eq!(s.refused(&req, &unit), order[1]);
    drop(hold);
    assert_eq!(s.refused(&req, &unit), order[2]);
    drop(busy);
    assert_eq!(s.refused(&req, &unit), order[3]);
    unit.ota = Some(ota_4mb());
    assert_eq!(s.refused(&req, &unit), order[4]);
    drop(_ws);
    assert_eq!(s.refused(&req, &unit), order[5]);
    unit.heap = heap_ok();
    // The PIN comes last: all of admission passed, the header is missing.
    assert_eq!(s.refused(&req, &unit), ApiError::PinRequired);
}

#[test]
fn the_early_steps_come_first() {
    let (mut s, _c) = Session::new();
    let st = Statics::new();
    let mut unit = st.unit();
    unit.ota = None;
    let mut req = request(None, None, 9_000_000);
    req.content_type = Some(b"text/plain");
    // 403, then 404, 405, 400/411, then the 409 of the missing state, then 415, then 401.
    req.host = Some(b"evil.example");
    assert_eq!(s.refused(&req, &unit), ApiError::OriginRejected);
    req.host = Some(b"nova-a1b2c3.local");
    req.path = b"/api/v1/installer/firmwares";
    assert_eq!(s.refused(&req, &unit), ApiError::NotFound);
    req.path = PATH;
    req.method = b"PUT";
    assert_eq!(s.refused(&req, &unit), ApiError::MethodNotAllowed);
    req.method = b"POST";
    req.content_length = ContentLength::Malformed;
    assert_eq!(s.refused(&req, &unit), ApiError::InvalidBody);
    req.content_length = ContentLength::Bytes(9_000_000);
    req.query = b"confirm=other";
    assert_eq!(s.refused(&req, &unit), ApiError::InvalidBody);
    req.query = b"";
    assert_eq!(s.refused(&req, &unit), ApiError::OtaUnavailable);
    unit.ota = Some(ota_4mb());
    assert_eq!(
        s.refused(&req, &unit),
        ApiError::ImageTooLarge {
            max_bytes: SLOT_4MB
        }
    );
    req.content_length = ContentLength::Bytes(1000);
    assert_eq!(s.refused(&req, &unit), ApiError::UnsupportedMediaType);
    req.content_type = Some(b"application/octet-stream");
    assert_eq!(s.refused(&req, &unit), ApiError::Unauthorized);
}

#[test]
fn the_query_is_confirm_foreign_image_or_nothing() {
    assert_eq!(parse_query(b""), Ok(false));
    assert_eq!(parse_query(b"confirm=foreign-image"), Ok(true));
    for q in [
        b"confirm=foreign".as_slice(),
        b"confirm=foreign-image&x=1",
        b"x=1&confirm=foreign-image",
        b"confirm=Foreign-Image",
        b"confirm",
        b"?",
    ] {
        assert_eq!(parse_query(q), Err(ApiError::InvalidBody), "{q:?}");
    }
    let (mut s, c) = Session::new();
    let st = Statics::new();
    let mut req = c.request(935_312);
    req.query = CONFIRM_FOREIGN;
    let upload = s.upload(&req, &st.unit()).unwrap();
    assert!(upload.foreign_confirmed());
}

#[test]
fn a_wrong_pin_after_admission_releases_everything_and_counts_one() {
    let (mut s, mut c) = Session::new();
    let st = Statics::new();
    c.pin = b64(b"000000");
    assert_eq!(
        s.upload(&c.request(935_312), &st.unit()).unwrap_err(),
        ApiError::WrongPin
    );
    assert_nothing_held(&st);
}

#[test]
fn a_dropped_admission_releases_the_latch_and_the_hub_slot() {
    let (mut s, c) = Session::new();
    let st = Statics::new();
    let unit = st.unit();
    let (check, held) = s.admit(&c.request(935_312), &unit).unwrap();
    assert_eq!(st.hub.clients(), 1);
    drop((check, held));
    assert_nothing_held(&st);
}

// ---- 2.4: Switched ---------------------------------------------------------------------------

fn reset_flow<'a>(
    s: &mut Session,
    c: &Creds,
    slots: &'a Slots,
) -> Result<crate::reset::ResetFlow<'a>, ApiError> {
    use crate::route::{dispatch, Call, Request as Routed};
    let body = format!(r#"{{"confirm":"factory-reset","current_pin":"{PIN}"}}"#);
    let req = Routed {
        method: b"POST",
        path: b"/api/v1/installer/factory-reset",
        query: &[],
        host: Some(b"nova-a1b2c3.local"),
        origin: None,
        content_type: Some(b"application/json"),
        authorization: Some(&c.token),
        websocket_upgrade: false,
        body: body.as_bytes(),
    };
    let Call::FactoryReset(gated) = dispatch(&POLICY, &req)? else {
        panic!("not the factory-reset route");
    };
    crate::reset::ResetFlow::begin(&mut s.rig.auth, gated, Some(&c.token), s.rig.now_ms, slots)
}

#[test]
fn scenario_factory_reset_after_the_switch() {
    let (mut s, c) = Session::new();
    let st = Statics::new();
    let unit = st.unit();
    let upload = s.upload(&c.request(935_312), &unit).unwrap();
    let restart = upload.switch(false, 0).expect("switching").switched();
    // The restart token is the one a switch mints.
    drop(restart);
    assert!(st.slots.is_switched());
    assert_eq!(
        reset_flow(&mut s, &c, &st.slots).unwrap_err(),
        ApiError::Busy
    );
    // Still no reset when it reaches the exclusive command (taken after the PIN check).
    assert!(st
        .slots
        .submit_exclusive(
            evse_core::charger::Command::SetMode(evse_core::charger::Mode::Off),
            0
        )
        .is_none());
    // A user command still goes through: an Off is stored in this window.
    assert!(st
        .slots
        .submit(
            evse_core::charger::Command::SetMode(evse_core::charger::Mode::Off),
            0
        )
        .is_some());
    // An installer restart stays possible.
    assert!(!crate::reset::restart_waits_for_reset(
        st.slots.latch(),
        true,
        false
    ));
    // Switched is not released by anything but the restart: a new upload is 409.
    assert_eq!(
        s.refused(&c.request(935_312), &unit),
        ApiError::UpdateInProgress
    );
}

/// Safety review 2.8, item 1: a switch call failed and the restore read the inactive `otadata`
/// entry back blank. Nothing switched, so the latch is released: a factory reset and a new upload
/// are allowed again. Until the outcome is known both are refused.
#[test]
fn scenario_switch_write_fails_after_the_otadata_erase_releases_the_latch() {
    let (mut s, c) = Session::new();
    let st = Statics::new();
    let unit = st.unit();
    let upload = s.upload(&c.request(935_312), &unit).unwrap();
    let switching = upload.switch(false, 0).expect("switching");
    // From before the erase to the restore's read-back: both refused.
    assert!(st.slots.is_switched());
    assert_eq!(
        reset_flow(&mut s, &c, &st.slots).unwrap_err(),
        ApiError::Busy
    );
    assert_eq!(
        s.refused(&c.request(935_312), &unit),
        ApiError::UpdateInProgress
    );
    switching.restored();
    assert!(!st.slots.is_switched(), "released");
    assert!(reset_flow(&mut s, &c, &st.slots).is_ok());
}

#[test]
fn a_restored_switch_admits_a_new_upload() {
    let (mut s, c) = Session::new();
    let st = Statics::new();
    let unit = st.unit();
    let upload = s.upload(&c.request(935_312), &unit).unwrap();
    upload.switch(false, 0).unwrap().restored();
    assert!(s.upload(&c.request(935_312), &unit).is_ok());
}

/// The restore failed (`Unrestored`), or the outcome was never reported: the latch stays
/// `Switched` until the restart.
#[test]
fn an_unrestored_or_unreported_switch_stays_switched() {
    let (mut s, c) = Session::new();
    let st = Statics::new();
    let unit = st.unit();
    let upload = s.upload(&c.request(935_312), &unit).unwrap();
    drop(upload.switch(false, 0).unwrap().switched());
    assert!(st.slots.is_switched());
    assert_eq!(
        s.refused(&c.request(935_312), &unit),
        ApiError::UpdateInProgress
    );

    let st = Statics::new();
    let unit = st.unit();
    let upload = s.upload(&c.request(935_312), &unit).unwrap();
    drop(upload.switch(false, 0).unwrap());
    assert!(st.slots.is_switched());
    assert_eq!(
        reset_flow(&mut s, &c, &st.slots).unwrap_err(),
        ApiError::Busy
    );
    assert_eq!(
        s.refused(&c.request(935_312), &unit),
        ApiError::UpdateInProgress
    );
}

#[test]
fn the_switch_is_refused_while_a_factory_reset_holds_its_latch() {
    let (mut s, c) = Session::new();
    let st = Statics::new();
    let unit = st.unit();
    let upload = s.upload(&c.request(935_312), &unit).unwrap();
    let hold = st
        .slots
        .submit_exclusive(
            evse_core::charger::Command::SetMode(evse_core::charger::Mode::Off),
            0,
        )
        .unwrap();
    assert_eq!(upload.switch(false, 0).unwrap_err(), ApiError::Busy);
    assert!(!st.slots.is_switched(), "nothing switched");
    assert!(st.latch.take().is_ok(), "the update latch was released");
    drop(hold);
}

// ---- 2.4: DTOs and the state document --------------------------------------------------------

fn context(firmware_update: Option<FirmwareProgress>) -> StateContext {
    StateContext {
        clock: config::clock::ClockStatus::Unset,
        clock_jumped: false,
        storage_read_only: false,
        last_update_failed: false,
        safety_check_disabled: false,
        pin_status: config::PinStatus::Claimed,
        commissioned: true,
        warnings: config::Warnings::default(),
        firmware_update,
        limits_rev: 0,
        system_rev: 0,
        shedding_rev: 0,
        shedding: crate::state::SheddingView::EMPTY,
        solar_rev: 0,
        solar: crate::state::SolarView::EMPTY,
        session_limit: None,
        schedule_enabled: false,
        schedule_rev: 0,
        schedule: crate::state::ScheduleView::EMPTY,
        vehicle: crate::state::VehicleView::EMPTY,
        energy: Default::default(),
        rfid: crate::state::RfidView::FREE,
    }
}

fn info() -> crate::state::InfoDoc<'static> {
    crate::state::info_doc(
        "0.1.0",
        "test",
        [0; 6],
        crate::state::SettingsView {
            hostname: "nova",
            open_pages: config::Pages::DEFAULT,
            phases: None,
        },
        crate::state::FlashErases::default(),
        None,
        crate::state::NetworkView::default(),
    )
}

fn idle_snapshot(now_ms: u64) -> Snapshot {
    let cfg = ChargerConfig::new(32_000);
    Snapshot::read(&Charger::new(cfg, UserSettings::defaults(&cfg)), now_ms)
}

fn state_json(snapshot: &Snapshot, ctx: &StateContext) -> String {
    let mut buf = [0u8; crate::render::STATE_BUF];
    let n = crate::json::to_slice(&state_doc(snapshot, 0, ctx), &mut buf).unwrap();
    String::from_utf8(buf[..n].to_vec()).unwrap()
}

/// `firmware-update` "Update asked while a language is downloaded": refused before the PIN, and
/// nothing is held; the language goes on.
#[test]
fn scenario_update_asked_while_a_language_is_downloaded() {
    let (mut s, c) = Session::new();
    let st = Statics::new();
    let job = st.slots.begin_language().unwrap();
    let refused = s.admit(&c.request(935_312), &st.unit());
    assert_eq!(refused.map(|_| ()), Err(ApiError::Busy));
    assert_eq!(st.slots.update_hold(), 0);
    assert!(!st.slots.is_updating());
    // The language still runs, and its end frees the way.
    assert_eq!(st.slots.begin_language().map(|_| ()), Err(ApiError::Busy));
    drop(job);
    let upload = s.upload(&c.request(935_312), &st.unit()).unwrap();
    // And the other way round.
    assert_eq!(
        st.slots.begin_language().map(|_| ()),
        Err(ApiError::UpdateInProgress)
    );
    drop(upload);
}

#[test]
fn scenario_second_client_watches_an_update() {
    let (mut s, c) = Session::new();
    let st = Statics::new();
    let upload = s.upload(&c.request(935_312), &st.unit()).unwrap();
    // What the firmware's progress statics give the renderer (`ota::progress`).
    let progress = FirmwareProgress {
        received_bytes: 400_000,
        total_bytes: upload.fits(935_312).unwrap(),
    };
    let json = state_json(&idle_snapshot(0), &context(Some(progress)));
    assert!(
        json.contains(r#""firmware_update":{"received_bytes":400000,"total_bytes":935312}"#),
        "{json}"
    );
}

#[test]
fn scenario_no_update() {
    let json = state_json(&idle_snapshot(0), &context(None));
    assert!(json.contains(r#""firmware_update":null"#), "{json}");
}

/// Design D7 "After a rollback": the image the self-mark fell back to shows the warning (its
/// value comes from `nvs_map::Standing::last_update_failed`, published by the firmware's
/// `Marker`), and a push carries it like any other warning change.
#[test]
fn scenario_old_image_reports_the_failed_update() {
    let failed = StateContext {
        last_update_failed: true,
        ..context(None)
    };
    let json = state_json(&idle_snapshot(0), &failed);
    assert!(
        json.contains(r#""warnings":["last_update_failed"]"#),
        "{json}"
    );
    let json = state_json(&idle_snapshot(0), &context(None));
    assert!(json.contains(r#""warnings":[]"#), "{json}");
    let mut session = crate::ws::Session::new();
    let mut buf = [0u8; crate::ws::FRAME_BUF];
    let snapshot = idle_snapshot(0);
    assert!(session
        .poll(0, &snapshot, &context(None), info, &mut buf)
        .unwrap()
        .is_some());
    assert!(
        session
            .poll(2000, &snapshot, &failed, info, &mut buf)
            .unwrap()
            .is_some(),
        "the warning is a state change"
    );
}

#[test]
fn scenario_websocket_client_during_an_update() {
    // A change of `firmware_update` is a state change for the push, under the 1000 ms limit.
    let snapshot = idle_snapshot(0);
    let mut session = crate::ws::Session::new();
    let mut buf = [0u8; crate::ws::FRAME_BUF];
    let progress = |received_bytes| {
        context(Some(FirmwareProgress {
            received_bytes,
            total_bytes: 935_312,
        }))
    };
    assert!(session
        .poll(0, &snapshot, &progress(0), info, &mut buf)
        .unwrap()
        .is_some());
    // The second message of a connection is the information document.
    let n = session
        .poll(0, &snapshot, &progress(0), info, &mut buf)
        .unwrap()
        .expect("info");
    assert!(buf[..n].starts_with(br#"{"type":"info""#));
    assert_eq!(
        session.poll(500, &snapshot, &progress(100), info, &mut buf),
        Ok(None),
        "rate limited"
    );
    let n = session
        .poll(1000, &snapshot, &progress(200_000), info, &mut buf)
        .unwrap()
        .expect("a state");
    let frame = std::str::from_utf8(&buf[..n]).unwrap();
    assert!(frame.contains(r#""received_bytes":200000"#), "{frame}");
    assert_eq!(
        session.poll(1000, &snapshot, &progress(200_000), info, &mut buf),
        Ok(None)
    );
}

#[test]
fn accepted_202_carries_project_version_and_foreign() {
    let mut buf = [0u8; ACCEPTED_BUF];
    let reply = render_accepted("nova", "0.1.0+abc", false, &mut buf).unwrap();
    assert_eq!(reply.status, 202);
    assert_eq!(
        &buf[..reply.len],
        br#"{"project":"nova","version":"0.1.0+abc","foreign":false}"#
    );
    // The worst case: two 32 B strings of control characters.
    let worst = "\u{1}".repeat(32);
    let reply = render_accepted(&worst, &worst, true, &mut buf).unwrap();
    assert!(reply.len < ACCEPTED_BUF);
}

// ---- 2.4: the Nova-Installer-Pin decode ------------------------------------------------------

#[test]
fn decode_pin_accepts_standard_padded_base64() {
    for pin in [
        b"482916".as_slice(),
        b"4829165",
        b"48291656",
        b" 482916 ",
        &[b'x'; 32],
    ] {
        assert_eq!(decode_pin(&b64(pin)).as_deref(), Some(pin));
    }
    assert!(b64(&[b'x'; 32]).len() <= MAX_PIN_HEADER);
}

#[test]
fn decode_pin_refuses_everything_else() {
    for header in [
        b"".as_slice(),
        b"NDgyOTE2=",  // not a multiple of 4
        b"NDgyOTE",    // missing padding
        b"NDgy OTE2",  // space
        b"NDgyOTE2\n", // newline
        b"ND=yOTE2",   // padding in the middle
        b"NDgyOT==",   // non-zero bits under the padding
        b"NDgyOTF=",   // non-zero bits under the padding
        b"====",       // only padding
        b"N===",       // three paddings
        b"-_-_",       // url-safe alphabet
    ] {
        assert_eq!(
            decode_pin(header),
            None,
            "{}",
            String::from_utf8_lossy(header)
        );
    }
    // 33 decoded bytes (44 characters) do not fit a PIN.
    assert_eq!(decode_pin(&b64(&[b'1'; 33])), None);
    // A header over 44 bytes.
    assert_eq!(decode_pin(&[b'A'; 48]), None);
}

proptest! {
    #[test]
    fn decode_pin_is_total(bytes in proptest::collection::vec(any::<u8>(), 0..80)) {
        let _ = decode_pin(&bytes);
    }

    #[test]
    fn decode_pin_inverts_the_encoding(pin in proptest::collection::vec(any::<u8>(), 1..=32)) {
        let encoded = b64(&pin);
        let decoded = decode_pin(&encoded);
        prop_assert_eq!(decoded.as_deref(), Some(pin.as_slice()));
    }
}

// ---- 2.4 / 2.5: limits.controller_max_ma and the worst case ----------------------------------

#[test]
fn scenario_controller_maximum_read() {
    let mut snapshot = idle_snapshot(0);
    assert!(
        state_json(&snapshot, &context(None)).contains(r#""controller_max_ma":null"#),
        "not read yet"
    );
    snapshot.state.controller_max_ma = Some(evse_core::charger::Value {
        value: 32_000,
        observed_at_ms: 0,
        stale: false,
    });
    snapshot.installer_max_ma = 16_000;
    let json = state_json(&snapshot, &context(None));
    assert!(
        json.contains(r#""installer_max_ma":16000,"controller_max_ma":32000"#),
        "{json}"
    );
}

// ---- 2.5: the foreign-image rule -------------------------------------------------------------

const NOW: u64 = 100_000;
const MAX_AGE_MS: u64 = 15_000;

fn link(state: Option<(u8, u64)>, vflags: Option<(u16, u64)>) -> LinkSnapshot {
    LinkSnapshot {
        state: state.map(|(value, observed_at_ms)| Observed {
            value,
            observed_at_ms,
        }),
        vflags: vflags.map(|(value, observed_at_ms)| Observed {
            value,
            observed_at_ms,
        }),
        // A `$GS` answered at once: sent when the older of the two parts was received.
        status_sent_at_ms: state.zip(vflags).map(|((_, s), (_, v))| s.min(v)),
        ..LinkSnapshot::default()
    }
}

/// The same reading, its `$GS` sent at `sent_at_ms`.
fn sent_at(mut link: LinkSnapshot, sent_at_ms: Option<u64>) -> LinkSnapshot {
    link.status_sent_at_ms = sent_at_ms;
    link
}

fn reading(state: u8, vflags: u16, at_ms: u64) -> LinkSnapshot {
    link(Some((state, at_ms)), Some((vflags, at_ms)))
}

fn check(link: &LinkSnapshot) -> Result<(), ApiError> {
    vehicle_check(link, Health::Up, NOW, MAX_AGE_MS)
}

const EV: u16 = 0x0100;

#[test]
fn foreign_rule_allows_state_a_and_a_sleeping_controller_without_a_vehicle() {
    assert_eq!(check(&reading(0x01, 0, NOW)), Ok(()));
    assert_eq!(check(&reading(0xFE, 0, NOW)), Ok(()));
    assert_eq!(
        check(&reading(0xFE, 0x0002 | 0x4000, NOW)),
        Ok(()),
        "other flags"
    );
    // A reading exactly at the staleness bound is still fresh.
    assert_eq!(check(&reading(0x01, 0, NOW - MAX_AGE_MS)), Ok(()));
}

#[test]
fn foreign_rule_refuses_a_connected_vehicle() {
    for (state, vflags) in [
        (0x02, 0),
        (0x03, 0),
        (0x02, EV),
        (0x03, EV),
        (0xFE, EV),
        (0x01, EV),
        (0x01, EV | 0x4000),
    ] {
        assert_eq!(
            check(&reading(state, vflags, NOW)),
            Err(ApiError::VehicleConnected),
            "state {state:#04x} flags {vflags:#06x}"
        );
    }
}

#[test]
fn foreign_rule_refuses_an_unknown_controller_state() {
    // Boot lock, disabled, every fault state, anything else.
    for state in [0x00, 0xFF, 0x04, 0x05, 0x08, 0x11, 0x12, 0x40, 0xFD] {
        assert_eq!(
            check(&reading(state, 0, NOW)),
            Err(ApiError::ControllerStateUnknown),
            "state {state:#04x}"
        );
    }
    // No reading yet, or only half of it.
    assert_eq!(
        check(&link(None, None)),
        Err(ApiError::ControllerStateUnknown)
    );
    assert_eq!(
        check(&link(Some((0x01, NOW)), None)),
        Err(ApiError::ControllerStateUnknown)
    );
    assert_eq!(
        check(&link(None, Some((0, NOW)))),
        Err(ApiError::ControllerStateUnknown)
    );
}

#[test]
fn foreign_rule_refuses_a_reading_past_the_staleness_bound() {
    let old = NOW - MAX_AGE_MS - 1;
    assert_eq!(
        check(&reading(0x01, 0, old)),
        Err(ApiError::ControllerStateUnknown)
    );
    // The state is fresh but the flags are old (and the other way round).
    assert_eq!(
        check(&link(Some((0xFE, NOW)), Some((0, old)))),
        Err(ApiError::ControllerStateUnknown)
    );
    assert_eq!(
        check(&link(Some((0x01, old)), Some((0, NOW)))),
        Err(ApiError::ControllerStateUnknown)
    );
    // A reading from the future of `now` (a clock that stepped back) is not fresh.
    assert_eq!(
        check(&reading(0x01, 0, NOW + 1)),
        Err(ApiError::ControllerStateUnknown)
    );
}

#[test]
fn scenario_link_down_during_a_foreign_upload() {
    for health in [Health::Down, Health::Syncing, Health::Unsupported] {
        assert_eq!(
            vehicle_check(&reading(0x01, 0, NOW), health, NOW, MAX_AGE_MS),
            Err(ApiError::ControllerStateUnknown),
            "{health:?}"
        );
        assert_eq!(
            final_vehicle_check(&reading(0x01, 0, NOW), health, NOW, NOW - 10, MAX_AGE_MS),
            Err(ApiError::ControllerStateUnknown),
            "{health:?}"
        );
    }
}

#[test]
fn scenario_foreign_image_during_a_charge() {
    assert_eq!(
        check(&reading(0x03, 0, NOW)),
        Err(ApiError::VehicleConnected)
    );
    assert_eq!(ApiError::VehicleConnected.status(), 409);
    assert_eq!(ApiError::VehicleConnected.code(), "vehicle_connected");
}

#[test]
fn scenario_vehicle_connected_but_not_charging() {
    assert_eq!(
        check(&reading(0x02, 0, NOW)),
        Err(ApiError::VehicleConnected)
    );
}

#[test]
fn scenario_sleeping_controller_with_a_vehicle() {
    assert_eq!(
        check(&reading(0xFE, EV, NOW)),
        Err(ApiError::VehicleConnected)
    );
}

#[test]
fn scenario_state_a_with_the_ev_connected_flag_set() {
    assert_eq!(
        check(&reading(0x01, EV, NOW)),
        Err(ApiError::VehicleConnected)
    );
}

#[test]
fn scenario_disabled_controller() {
    assert_eq!(
        check(&reading(0xFF, 0, NOW)),
        Err(ApiError::ControllerStateUnknown)
    );
    assert_eq!(
        ApiError::ControllerStateUnknown.code(),
        "controller_state_unknown"
    );
}

const T_REQ: u64 = 50_000;

fn final_check(link: &LinkSnapshot, now_ms: u64) -> Result<FinalCheck, ApiError> {
    final_vehicle_check(link, Health::Up, now_ms, T_REQ, MAX_AGE_MS)
}

#[test]
fn scenario_final_check_with_only_an_old_reading() {
    // State A read 4000 ms before the request: never used, however fresh it still is.
    let old = reading(0x01, 0, T_REQ - 4000);
    assert_eq!(final_check(&old, T_REQ), Ok(FinalCheck::Waiting));
    assert_eq!(final_check(&old, T_REQ + 999), Ok(FinalCheck::Waiting));
    assert_eq!(
        final_check(&old, T_REQ + 1000),
        Err(ApiError::ControllerStateUnknown),
        "no new reading within 1000 ms"
    );
    assert_eq!(
        final_check(&old, T_REQ + 5000),
        Err(ApiError::ControllerStateUnknown)
    );
    // A reading before the request by one millisecond is still old.
    assert_eq!(
        final_check(&reading(0x01, 0, T_REQ - 1), T_REQ + 10),
        Ok(FinalCheck::Waiting)
    );
    // Nothing at all.
    assert_eq!(
        final_check(&link(None, None), T_REQ + 1000),
        Err(ApiError::ControllerStateUnknown)
    );
    // Only one of the two parts is new.
    assert_eq!(
        final_check(
            &link(Some((0x01, T_REQ + 10)), Some((0, T_REQ - 4000))),
            T_REQ + 20
        ),
        Ok(FinalCheck::Waiting)
    );
}

#[test]
fn scenario_final_check_with_a_fresh_reading() {
    for at in [T_REQ, T_REQ + 300, T_REQ + 1000] {
        assert_eq!(
            final_check(&reading(0x01, 0, at), at),
            Ok(FinalCheck::Clear),
            "received at {at}"
        );
    }
    assert_eq!(
        final_check(&reading(0xFE, 0, T_REQ + 40), T_REQ + 40),
        Ok(FinalCheck::Clear)
    );
    // The same rule on the new reading.
    assert_eq!(
        final_check(&reading(0x02, 0, T_REQ + 40), T_REQ + 40),
        Err(ApiError::VehicleConnected)
    );
    assert_eq!(
        final_check(&reading(0xFE, EV, T_REQ + 40), T_REQ + 40),
        Err(ApiError::VehicleConnected)
    );
    assert_eq!(
        final_check(&reading(0xFF, 0, T_REQ + 40), T_REQ + 40),
        Err(ApiError::ControllerStateUnknown)
    );
    // A reading that arrives after the window does not rescue a check that waited out.
    assert_eq!(
        final_check(&reading(0x01, 0, T_REQ + 1001), T_REQ + 1500),
        Err(ApiError::ControllerStateUnknown)
    );
}

/// Safety review 2.8, item 2: a poll `$GS` in flight when the final check asks for a new one is
/// answered after the request, with a reading the controller took before it. Received after the
/// request, it still does not count: only the reply to the `$GS` sent after the request does.
#[test]
fn scenario_final_check_with_a_reply_to_a_request_sent_before_it() {
    // Sent 5 ms before the request, answered 10 ms after it.
    let early = sent_at(reading(0x01, 0, T_REQ + 10), Some(T_REQ - 5));
    assert_eq!(final_check(&early, T_REQ + 10), Ok(FinalCheck::Waiting));
    assert_eq!(
        final_check(&early, T_REQ + 1000),
        Err(ApiError::ControllerStateUnknown),
        "no $GS sent after the request was answered within 1000 ms"
    );
    // An `$AT` received after the request, with no `$GS` answered since: not enough either.
    let at_only = sent_at(reading(0xFE, 0, T_REQ + 10), None);
    assert_eq!(final_check(&at_only, T_REQ + 20), Ok(FinalCheck::Waiting));
    // The `$GS` sent at the request (once the one in flight was answered) counts.
    let asked = sent_at(reading(0x01, 0, T_REQ + 60), Some(T_REQ + 10));
    assert_eq!(final_check(&asked, T_REQ + 60), Ok(FinalCheck::Clear));
    let asked = sent_at(reading(0x01, 0, T_REQ), Some(T_REQ));
    assert_eq!(final_check(&asked, T_REQ), Ok(FinalCheck::Clear));
    // An `$AT` after that reply is newer than it, and its values are used.
    let then_plugged = sent_at(reading(0x02, 0, T_REQ + 80), Some(T_REQ + 10));
    assert_eq!(
        final_check(&then_plugged, T_REQ + 80),
        Err(ApiError::VehicleConnected)
    );
}

proptest! {
    /// Whatever the readings, a foreign switch is allowed only on state A, or sleeping without
    /// the flag, on a link that is up and fresh readings (design D5).
    #[test]
    fn foreign_rule_allows_only_no_vehicle(
        state in any::<u8>(),
        vflags in any::<u16>(),
        state_at in 0u64..200_000,
        flags_at in 0u64..200_000,
        health in prop_oneof![
            Just(Health::Up), Just(Health::Down), Just(Health::Syncing), Just(Health::Unsupported)
        ],
    ) {
        let l = link(Some((state, state_at)), Some((vflags, flags_at)));
        let verdict = vehicle_check(&l, health, NOW, MAX_AGE_MS);
        if verdict.is_ok() {
            prop_assert_eq!(health, Health::Up);
            prop_assert!(NOW >= state_at && NOW - state_at <= MAX_AGE_MS);
            prop_assert!(NOW >= flags_at && NOW - flags_at <= MAX_AGE_MS);
            prop_assert!((state == 0x01 || state == 0xFE) && vflags & EV == 0);
        }
    }

    /// The final check never uses a reading received before the request, nor the reply to a
    /// `$GS` sent before it.
    #[test]
    fn final_check_never_uses_an_old_reading(
        state in prop_oneof![Just(0x01u8), Just(0xFE), any::<u8>()],
        vflags in any::<u16>(),
        state_at in 0u64..200_000,
        flags_at in 0u64..200_000,
        gs_sent_at in prop::option::of(0u64..200_000),
        now in 50_000u64..200_000,
    ) {
        let l = sent_at(link(Some((state, state_at)), Some((vflags, flags_at))), gs_sent_at);
        if final_check(&l, now) == Ok(FinalCheck::Clear) {
            prop_assert!(gs_sent_at.is_some_and(|t| t >= T_REQ));
            prop_assert!(state_at >= T_REQ && flags_at >= T_REQ);
            prop_assert!(state_at <= T_REQ + 1000 && flags_at <= T_REQ + 1000);
        }
    }
}

// ---- m3-settings-by-subject 3.1: the upload on an open and on a protected page ----------------

/// A unit whose password is [`PIN`], with only the Firmware page open.
fn open_firmware_page() -> Session {
    let mut rig = Rig::claimed(PIN);
    rig.choose_open_pages(Pages::FIRMWARE, PIN);
    Session { rig }
}

fn foreign(mut req: Request<'_>) -> Request<'_> {
    req.query = CONFIRM_FOREIGN;
    req
}

/// D7: neither header is read, so nothing in them refuses, and no wrong password is counted.
#[test]
fn an_open_firmware_page_takes_any_image_without_the_password() {
    let mut s = open_firmware_page();
    let st = Statics::new();
    let wrong_pin = b64(b"000000");
    let long = [b'a'; 81];
    for token in [None, Some(&b"Bearer expired"[..]), Some(&long)] {
        for pin in [None, Some(&wrong_pin[..]), Some(b"no base64")] {
            for req in [
                request(token, pin, 935_312),
                foreign(request(token, pin, 935_312)),
            ] {
                let upload = s.upload(&req, &st.unit()).expect("accepted");
                assert_eq!(upload.foreign_confirmed(), !req.query.is_empty());
                drop(upload);
                assert_nothing_held(&st);
            }
        }
    }
    assert_eq!(s.rig.auth.lockout_failures(), 0);
}

/// Every other open page, and the default, leave the upload as it was.
#[test]
fn a_protected_firmware_page_asks_for_the_session_and_the_password() {
    let (mut s, c) = Session::new();
    let others = Pages::NAMED
        .into_iter()
        .filter(|(name, _)| *name != "firmware");
    let others = others.fold(Pages::NONE, |all, (_, page)| all.with(page));
    s.rig.choose_open_pages(others, PIN);
    let st = Statics::new();
    for (token, pin, refusal) in [
        (None, None, Some(ApiError::Unauthorized)),
        (None, Some(&c.pin), Some(ApiError::Unauthorized)),
        (Some(&c.token), None, Some(ApiError::PinRequired)),
        (Some(&c.token), Some(&c.pin), None),
    ] {
        let req = request(token.map(Vec::as_slice), pin.map(Vec::as_slice), 935_312);
        for req in [req, foreign(req)] {
            assert_eq!(s.upload(&req, &st.unit()).err(), refusal, "{req:?}");
            assert_nothing_held(&st);
        }
    }
}

#[test]
fn an_upload_on_a_unit_without_a_known_password_is_409() {
    for (rig, refusal, code) in [
        (Rig::fresh(), ApiError::PinNotSet, "pin_not_set"),
        (
            Rig::lost_credentials(),
            ApiError::RecoveryRequired,
            "recovery_required",
        ),
    ] {
        let mut s = Session { rig };
        let st = Statics::new();
        for req in [
            request(None, None, 935_312),
            foreign(request(None, None, 935_312)),
        ] {
            assert_eq!(s.refused(&req, &st.unit()), refusal);
        }
        assert_eq!((refusal.status(), refusal.code()), (409, code));
        assert_nothing_held(&st);
    }
}

/// A lockout, a login that hashes and a change of the password hold up the protected pages only.
#[test]
fn an_open_firmware_page_does_not_wait_for_a_password_check() {
    let mut s = open_firmware_page();
    let st = Statics::new();
    for _ in 0..5 {
        assert_eq!(s.rig.login("000000"), Err(ApiError::WrongPin));
    }
    assert!(matches!(
        s.rig.login(PIN),
        Err(ApiError::LockedOut { retry_after_s: 30 })
    ));
    let req = request(None, None, 935_312);
    assert!(s.upload(&req, &st.unit()).is_ok());
    assert_eq!(s.rig.auth.lockout_failures(), 5);

    // A login that hashes: no other password check starts.
    let mut s = open_firmware_page();
    let login = s.rig.begin_login(PIN).expect("no check runs");
    assert!(matches!(s.rig.login(PIN), Err(ApiError::LockedOut { .. })));
    assert!(s.upload(&req, &st.unit()).is_ok());
    drop(login);

    // A change of the password that waits for its turn.
    let mut s = open_firmware_page();
    let token = s.rig.login(PIN).unwrap();
    let body = pin_body("739105", Some(PIN));
    s.rig.set_pin(&body, Some(&token)).expect("accepted");
    assert!(matches!(s.rig.login(PIN), Err(ApiError::LockedOut { .. })));
    assert!(s.upload(&req, &st.unit()).is_ok());
}

/// Scenario "Firmware from another site" (I3): each check that `dispatch` makes for the other
/// routes, here too, before the admission.
#[test]
fn an_open_firmware_page_refuses_other_web_sites() {
    let mut s = open_firmware_page();
    let st = Statics::new();
    let own = request(None, None, 935_312);
    for (host, origin) in [
        (None, None),
        (Some(&b"evil.example"[..]), None),
        (own.host, Some(&b"http://evil.example"[..])),
        (own.host, Some(b"null")),
    ] {
        let req = Request {
            host,
            origin,
            ..own
        };
        assert_eq!(s.refused(&req, &st.unit()), ApiError::OriginRejected);
    }
    let method = b"OPTIONS";
    let preflight = Request { method, ..own };
    assert_eq!(
        s.refused(&preflight, &st.unit()),
        ApiError::MethodNotAllowed
    );
    for content_type in [
        None,
        Some(&b"text/plain"[..]),
        Some(b"multipart/form-data; boundary=x"),
        Some(b"application/x-www-form-urlencoded"),
        Some(b"application/json"),
    ] {
        let req = Request {
            content_type,
            ..own
        };
        assert_eq!(s.refused(&req, &st.unit()), ApiError::UnsupportedMediaType);
    }
    assert_nothing_held(&st);
}

/// The checks that protect from a mistake stay: the admission, and the look at the charger once
/// more when the upload starts.
#[test]
fn an_open_firmware_page_keeps_the_checks_of_the_charger() {
    use evse_core::charger::{ChargeStatus, LinkStatus};

    let mut s = open_firmware_page();
    let st = Statics::new();
    let mut charging = idle_snapshot(NOW);
    charging.state.status = ChargeStatus::Charging;
    charging.state.link = LinkStatus::Up;
    let view = |now_ms| ChargerView {
        state: &charging.state,
        read_at_ms: charging.read_at_ms,
        now_ms,
    };
    for req in [
        request(None, None, 935_312),
        foreign(request(None, None, 935_312)),
    ] {
        let mut unit = st.unit();
        let late = s.upload_with(&req, &unit, Some(&view(NOW + 100)), 7);
        assert_eq!(late.unwrap_err(), ApiError::ChargeInProgress);
        unit.charger = Some(view(NOW + 100));
        assert_eq!(s.refused(&req, &unit), ApiError::ChargeInProgress);
        unit.charger = None;
        unit.storage_read_only = true;
        assert_eq!(s.refused(&req, &unit), ApiError::OtaUnavailable);
        assert_eq!(st.slots.update_hold(), 0);
        assert_nothing_held(&st);
    }
}

/// `m2-ota-not-while-charging` groups 2 and 4. A module of its own: its scenario names repeat
/// those of the foreign-image rule above (`m1-ota`), which keep theirs.
mod update_hold {
    use super::*;

    // ---- m2-ota-not-while-charging 2.1: the charge check ------------------------------------------

    use evse_core::charger::{ChargeStatus, LinkStatus, PauseCause, UpdateHold};

    /// A snapshot of an idle charger with `status` and `link` forced, read at `read_at_ms`.
    fn seen(status: ChargeStatus, link: LinkStatus, read_at_ms: u64) -> Snapshot {
        let mut s = idle_snapshot(read_at_ms);
        s.state.status = status;
        s.state.link = link;
        s
    }

    fn view(s: &Snapshot, now_ms: u64) -> ChargerView<'_> {
        ChargerView {
            state: &s.state,
            read_at_ms: s.read_at_ms,
            now_ms,
        }
    }

    const SEEN_AT: u64 = 100_000;

    fn charging_up() -> Snapshot {
        seen(ChargeStatus::Charging, LinkStatus::Up, SEEN_AT)
    }

    fn no_failed_attempt(s: &Session) {
        assert_eq!(
            s.rig.auth.lockout_failures(),
            0,
            "no failed attempt counted"
        );
    }

    #[test]
    fn scenario_upload_during_a_charge() {
        let (mut s, c) = Session::new();
        let st = Statics::new();
        let snap = charging_up();
        let mut unit = st.unit();
        unit.charger = Some(view(&snap, SEEN_AT + 200));
        assert_eq!(
            s.refused(&c.request(935_312), &unit),
            ApiError::ChargeInProgress
        );
        assert_eq!(
            (
                ApiError::ChargeInProgress.status(),
                ApiError::ChargeInProgress.code()
            ),
            (409, "charge_in_progress")
        );
        assert_nothing_held(&st);
        no_failed_attempt(&s);
        assert_eq!(st.slots.update_hold(), 0, "no hold raised");
        assert!(!st.slots.is_latched() && !st.slots.is_switched());
    }

    #[test]
    fn the_charge_check_comes_after_image_not_confirmed_and_before_the_hub_slot() {
        let (mut s, c) = Session::new();
        let st = Statics::new();
        let snap = charging_up();
        let mut unit = st.unit();
        unit.charger = Some(view(&snap, SEEN_AT));
        unit.ota = Some(OtaState {
            confirmed: false,
            ..ota_4mb()
        });
        assert_eq!(
            s.refused(&c.request(935_312), &unit),
            ApiError::ImageNotConfirmed
        );
        // Four long-lived clients: the hub is full, and the charge still answers first.
        unit.ota = Some(ota_4mb());
        let _clients: Vec<_> = (0..4)
            .map(|_| st.hub.admit_upload(Interface::Station).expect("slot"))
            .collect();
        assert_eq!(
            s.refused(&c.request(935_312), &unit),
            ApiError::ChargeInProgress
        );
    }

    #[test]
    fn scenario_charge_starts_during_the_pin_check() {
        let (mut s, c) = Session::new();
        let st = Statics::new();
        let before = seen(ChargeStatus::Connected, LinkStatus::Up, SEEN_AT);
        let mut unit = st.unit();
        unit.charger = Some(view(&before, SEEN_AT));
        // Admitted on state 0x02, the PIN matches ... and the snapshot read right after it shows
        // state 0x03.
        let after = seen(ChargeStatus::Charging, LinkStatus::Up, SEEN_AT + 400);
        let refused = s
            .upload_with(
                &c.request(935_312),
                &unit,
                Some(&view(&after, SEEN_AT + 450)),
                7,
            )
            .unwrap_err();
        assert_eq!(refused, ApiError::ChargeInProgress);
        assert_eq!(st.slots.update_hold(), 0, "the hold is not raised");
        no_failed_attempt(&s);
        assert_nothing_held(&st);
        // The same for an upload that will take no hold: the check still runs.
        let mut req = c.request(935_312);
        req.query = CONFIRM_FOREIGN;
        let refused = s
            .upload_with(&req, &unit, Some(&view(&after, SEEN_AT + 450)), 7)
            .unwrap_err();
        assert_eq!(refused, ApiError::ChargeInProgress);
        no_failed_attempt(&s);
        assert_nothing_held(&st);
    }

    #[test]
    fn scenario_vehicle_connected_but_not_charging() {
        let (mut s, c) = Session::new();
        let st = Statics::new();
        let snap = seen(ChargeStatus::Connected, LinkStatus::Up, SEEN_AT);
        let mut unit = st.unit();
        unit.charger = Some(view(&snap, SEEN_AT));
        let upload = s
            .upload_with(&c.request(935_312), &unit, Some(&view(&snap, SEEN_AT)), 7)
            .expect("accepted");
        assert_eq!(st.slots.update_hold(), 7, "held as an update hold");
        drop(upload);
    }

    #[test]
    fn scenario_charger_paused_by_the_user() {
        let (mut s, c) = Session::new();
        let st = Statics::new();
        let snap = seen(
            ChargeStatus::Paused {
                cause: PauseCause::UserPause,
            },
            LinkStatus::Up,
            SEEN_AT,
        );
        let mut unit = st.unit();
        unit.charger = Some(view(&snap, SEEN_AT));
        let upload = s
            .upload_with(&c.request(935_312), &unit, Some(&view(&snap, SEEN_AT)), 7)
            .expect("accepted");
        assert_eq!(st.slots.update_hold(), 7, "and held with the same snapshot");
        drop(upload);
    }

    #[test]
    fn scenario_link_down_at_admission() {
        let (mut s, c) = Session::new();
        let st = Statics::new();
        for link in [
            LinkStatus::Down,
            LinkStatus::Syncing,
            LinkStatus::Unsupported,
        ] {
            // The status can still read `charging` from a fresh 0x03 while the link resyncs.
            let snap = seen(ChargeStatus::Charging, link, SEEN_AT);
            let mut unit = st.unit();
            unit.charger = Some(view(&snap, SEEN_AT));
            let upload = s
                .upload_with(&c.request(935_312), &unit, Some(&view(&snap, SEEN_AT)), 7)
                .expect("accepted");
            assert_eq!(
                st.slots.update_hold(),
                7,
                "the hold acts once the link is up"
            );
            // Nothing proves it meanwhile: the full reserve applies.
            assert!(!proof(&snap.state, 7));
            drop(upload);
        }
    }

    #[test]
    fn an_old_snapshot_or_none_never_refuses() {
        let (mut s, c) = Session::new();
        let st = Statics::new();
        let snap = charging_up();
        let mut unit = st.unit();
        // Exactly the maximum age still refuses; one millisecond more does not.
        unit.charger = Some(view(&snap, SEEN_AT + SNAPSHOT_MAX_AGE_MS));
        assert_eq!(
            s.refused(&c.request(935_312), &unit),
            ApiError::ChargeInProgress
        );
        unit.charger = Some(view(&snap, SEEN_AT + SNAPSHOT_MAX_AGE_MS + 1));
        drop(
            s.upload(&c.request(935_312), &unit)
                .expect("one ms past the age"),
        );
        unit.charger = None;
        assert!(s.upload(&c.request(935_312), &unit).is_ok());
    }

    proptest! {
        /// Design I2: refused if and only if a snapshot within its maximum age shows `charging` on
        /// an up link, whatever the other statuses.
        #[test]
        fn charge_check_refuses_if_and_only_if_charging_fresh_and_up(
            status in prop_oneof![
                Just(ChargeStatus::Unknown),
                Just(ChargeStatus::Disconnected),
                Just(ChargeStatus::Connected),
                Just(ChargeStatus::Charging),
                Just(ChargeStatus::Paused { cause: PauseCause::UserPause }),
                Just(ChargeStatus::Paused { cause: PauseCause::Gate }),
                Just(ChargeStatus::Disabled),
                Just(ChargeStatus::Fault { state: 4 }),
            ],
            link in prop_oneof![
                Just(LinkStatus::Up),
                Just(LinkStatus::Syncing),
                Just(LinkStatus::Down),
                Just(LinkStatus::Unsupported),
            ],
            age_ms in 0u64..5000,
        ) {
            let snap = seen(status, link, SEEN_AT);
            let verdict = charge_check(Some(&view(&snap, SEEN_AT + age_ms)));
            let expect = status == ChargeStatus::Charging
                && link == LinkStatus::Up
                && age_ms <= SNAPSHOT_MAX_AGE_MS;
            prop_assert_eq!(verdict.is_err(), expect);
        }
    }

    // ---- 2.2: the hold token ----------------------------------------------------------------------

    fn held_upload<'a>(s: &mut Session, c: &Creds, unit: &Unit<'a, '_>, number: u32) -> Upload<'a> {
        s.upload_with(&c.request(935_312), unit, None, number)
            .expect("admitted")
    }

    #[test]
    fn the_hold_is_raised_by_the_upload_and_cleared_with_the_latch() {
        let (mut s, c) = Session::new();
        let st = Statics::new();
        let unit = st.unit();
        assert_eq!(st.slots.update_hold(), 0, "no hold at admission");
        let upload = held_upload(&mut s, &c, &unit, 7);
        assert_eq!(st.slots.update_hold(), 7);
        drop(upload);
        // Both released by the one drop.
        assert_eq!(st.slots.update_hold(), 0);
        assert_nothing_held(&st);
    }

    #[test]
    fn every_refusal_of_admit_leaves_no_hold() {
        let (mut s, c) = Session::new();
        let st = Statics::new();
        let mut unit = st.unit();
        unit.ota = Some(OtaState {
            confirmed: false,
            ..ota_4mb()
        });
        s.refused(&c.request(935_312), &unit);
        unit.ota = Some(ota_4mb());
        unit.heap.free_bytes = 0;
        s.refused(&c.request(935_312), &unit);
        let req = request(None, Some(&c.pin), 935_312);
        s.refused(&req, &st.unit());
        assert_eq!(st.slots.update_hold(), 0);
        assert_nothing_held(&st);
    }

    #[test]
    fn the_switch_refused_for_read_only_storage_clears_the_hold() {
        let (mut s, c) = Session::new();
        let st = Statics::new();
        let unit = st.unit();
        let upload = held_upload(&mut s, &c, &unit, 7);
        assert_eq!(
            upload.switch(true, 9).unwrap_err(),
            ApiError::OtaUnavailable
        );
        assert_eq!(st.slots.update_hold(), 0);
        assert_eq!(st.slots.with_note_view(|v| v.handover_seq), 0);
        assert_nothing_held(&st);
    }

    #[test]
    fn the_switch_refused_while_a_factory_reset_holds_its_latch_clears_the_hold() {
        let (mut s, c) = Session::new();
        let st = Statics::new();
        let unit = st.unit();
        let upload = held_upload(&mut s, &c, &unit, 7);
        let reset = st
            .slots
            .submit_exclusive(
                evse_core::charger::Command::SetMode(evse_core::charger::Mode::Off),
                0,
            )
            .unwrap();
        assert_eq!(upload.switch(false, 9).unwrap_err(), ApiError::Busy);
        assert_eq!(st.slots.update_hold(), 0);
        assert_eq!(st.slots.with_note_view(|v| v.handover_seq), 0);
        drop(reset);
    }

    #[test]
    fn a_switched_upload_keeps_its_hold_and_its_sequence_to_the_restart() {
        let (mut s, c) = Session::new();
        let st = Statics::new();
        let unit = st.unit();
        let upload = held_upload(&mut s, &c, &unit, 7);
        let switching = upload.switch(false, 9).expect("switching");
        // From before the erase: the hold and the sequence are in force.
        assert_eq!(st.slots.update_hold(), 7);
        assert_eq!(st.slots.with_note_view(|v| v.handover_seq), 9);
        drop(switching.switched());
        assert_eq!(st.slots.update_hold(), 7, "kept until the reset");
        assert_eq!(st.slots.with_note_view(|v| v.handover_seq), 9);
        assert!(st.slots.is_switched());
    }

    #[test]
    fn a_switch_dropped_without_an_outcome_keeps_the_hold() {
        let (mut s, c) = Session::new();
        let st = Statics::new();
        let unit = st.unit();
        let upload = held_upload(&mut s, &c, &unit, 7);
        drop(upload.switch(false, 9).unwrap());
        assert_eq!(st.slots.update_hold(), 7, "the safe side, as the latch");
        assert_eq!(st.slots.with_note_view(|v| v.handover_seq), 9);
        assert!(st.slots.is_switched());
    }

    #[test]
    fn a_restored_switch_releases_the_hold_with_the_latch() {
        let (mut s, c) = Session::new();
        let st = Statics::new();
        let unit = st.unit();
        let upload = held_upload(&mut s, &c, &unit, 7);
        upload.switch(false, 9).unwrap().restored();
        assert_eq!(st.slots.update_hold(), 0);
        assert_eq!(st.slots.with_note_view(|v| v.handover_seq), 0);
        assert!(!st.slots.is_switched());
        assert_nothing_held(&st);
    }

    #[test]
    fn scenario_foreign_confirmed_upload_never_creates_a_hold() {
        let (mut s, c) = Session::new();
        let st = Statics::new();
        let unit = st.unit();
        let mut req = c.request(935_312);
        req.query = CONFIRM_FOREIGN;
        let upload = s.upload_with(&req, &unit, None, 7).expect("admitted");
        assert!(upload.foreign_confirmed());
        assert_eq!(st.slots.update_hold(), 0, "no hold");
        // It switches with no hand-over sequence, whatever the otadata sequence.
        let switching = upload.switch(false, 9).unwrap();
        assert_eq!(st.slots.with_note_view(|v| v.handover_seq), 0);
        drop(switching.switched());
        assert_eq!(st.slots.update_hold(), 0);
        assert_eq!(st.slots.with_note_view(|v| v.handover_seq), 0);
        assert!(st.slots.is_switched());
    }

    #[test]
    fn upload_number_zero_is_never_a_hold() {
        let (mut s, c) = Session::new();
        let st = Statics::new();
        let unit = st.unit();
        assert_eq!(
            s.upload_with(&c.request(935_312), &unit, None, 0)
                .unwrap_err(),
            ApiError::Busy
        );
        assert_eq!(st.slots.update_hold(), 0);
        assert_nothing_held(&st);
        assert!(st.slots.raise_hold(0).is_none());
        // The next upload's number works.
        let _upload = s.upload_with(&c.request(935_312), &unit, None, 1).unwrap();
        assert_eq!(st.slots.update_hold(), 1);
    }

    #[test]
    fn a_token_dropped_after_the_cell_was_set_to_another_number_leaves_that_number() {
        let st = Statics::new();
        let old = st.slots.raise_hold(5).expect("token");
        let newer = st.slots.raise_hold(6).expect("token");
        assert_eq!(st.slots.update_hold(), 6);
        drop(old);
        assert_eq!(
            st.slots.update_hold(),
            6,
            "a late drop never clears a newer hold"
        );
        drop(newer);
        assert_eq!(st.slots.update_hold(), 0);
    }

    // ---- 4.1: the held reserve and the proof ------------------------------------------------------

    fn state_echoing(hold: Option<(u32, u64)>, confirmed_at_ms: Option<u64>) -> Snapshot {
        let mut s = idle_snapshot(SEEN_AT);
        s.state.update_hold = hold.map(|(upload, since_ms)| UpdateHold { upload, since_ms });
        s.state.pause_confirmed_at_ms = confirmed_at_ms;
        s
    }

    #[test]
    fn table_proof_of_the_hold() {
        let p = |hold, confirmed, upload| proof(&state_echoing(hold, confirmed).state, upload);
        // This upload's hold, a confirmed pause at or after since_ms: proven.
        assert!(p(Some((7, 1000)), Some(1000), 7));
        assert!(p(Some((7, 1000)), Some(2500), 7));
        // A reading before since_ms (it may predate the `$FS`).
        assert!(!p(Some((7, 1000)), Some(999), 7));
        // Another upload's number, or no echo yet.
        assert!(!p(Some((6, 1000)), Some(2000), 7));
        assert!(!p(None, Some(2000), 7));
        // No confirmed pause: a sleep not explained, an unanswered `$FS`, the link down.
        assert!(!p(Some((7, 1000)), None, 7));
        assert!(!p(None, None, 7));
        // 0 never proves, even if a state echoed 0.
        assert!(!p(Some((0, 0)), Some(0), 0));
    }

    #[test]
    fn the_heap_rule_uses_the_held_or_the_full_reserve() {
        let h = heap_ok();
        assert_eq!(h.reserve_bytes(true), 45_208);
        assert_eq!(h.reserve_bytes(false), 57_496);
        let tight = |free_bytes| Heap { free_bytes, ..h };
        assert!(tight(50_752).allows(true));
        assert!(!tight(50_751).allows(true));
        assert!(!tight(50_752).allows(false));
        assert!(tight(63_040).allows(false));
        assert!(!tight(63_039).allows(false));
    }

    #[test]
    fn scenario_upload_with_the_hold_not_proven() {
        let (mut s, c) = Session::new();
        let st = Statics::new();
        let mut unit = st.unit();
        // The link is down: free heap covers the work block and the held reserve, not the full one.
        unit.heap.free_bytes = 51_000;
        let down = seen(ChargeStatus::Unknown, LinkStatus::Down, SEEN_AT);
        unit.charger = Some(view(&down, SEEN_AT));
        // The early check uses the held figure: admitted, hold raised.
        let upload = held_upload(&mut s, &c, &unit, 7);
        assert_eq!(st.slots.update_hold(), 7);
        // After the proof wait (3000 ms, no echo): the full reserve applies, `Block::take` fails.
        assert!(!proof(&down.state, 7));
        assert!(!unit.heap.allows(proof(&down.state, 7)));
        // 503 `busy`: the upload ends, the hold is released with it, nothing is written.
        drop(upload);
        assert_eq!(st.slots.update_hold(), 0);
        assert_nothing_held(&st);
        // The same heap with a proven hold passes the decisive check.
        let proven = state_echoing(Some((7, 1000)), Some(1500));
        assert!(unit.heap.allows(proof(&proven.state, 7)));
    }
}

/// Change `m6-github-update`: the admission of a download.
mod download {
    use super::*;

    const BODY: &[u8] = br#"{"version":"v1.2.0"}"#;

    fn download<'a>(token: Option<&'a [u8]>, pin: Option<&'a [u8]>) -> Request<'a> {
        Request {
            path: DOWNLOAD_PATH,
            content_type: Some(b"application/json"),
            ..request(token, pin, BODY.len() as u64)
        }
    }

    fn admit_with<'a>(
        s: &mut Session,
        req: &Request<'_>,
        body: &[u8],
        clock_set: bool,
        unit: &Unit<'a, '_>,
    ) -> Result<(Version, UploadCheck, Held<'a>), ApiError> {
        let now_ms = s.rig.now_ms;
        admit_download(&POLICY, req, body, clock_set, unit, &mut s.rig.auth, now_ms)
    }

    fn refused(s: &mut Session, req: &Request<'_>, body: &[u8], unit: &Unit<'_, '_>) -> ApiError {
        admit_with(s, req, body, true, unit).map(drop).unwrap_err()
    }

    /// The refusals of the scenarios that need no more than the request.
    const NOT_A_VERSION: ApiError = ApiError::InvalidField {
        field: "version",
        min: None,
        max: None,
    };

    #[test]
    fn a_download_takes_the_hold_of_an_upload_and_never_a_foreign_image() {
        let (mut s, c) = Session::new();
        let st = Statics::new();
        let unit = st.unit();
        let mut req = download(Some(&c.token), Some(&c.pin));
        req.query = CONFIRM_FOREIGN;
        let (version, check, held) = admit_with(&mut s, &req, BODY, true, &unit).unwrap();
        assert_eq!(Some(version), Version::parse(b"v1.2.0"));
        let upload = s.checked(check, held, None, 7).unwrap();
        assert!(!upload.foreign_confirmed());
        assert_eq!(upload.target().size, SLOT_4MB);
        assert_eq!(st.slots.update_hold(), 7);
        assert!(st.slots.is_updating());
        drop(upload);
        assert_eq!(st.slots.update_hold(), 0);
        assert_nothing_held(&st);
    }

    #[test]
    fn scenario_without_a_session() {
        let (mut s, c) = Session::new();
        let st = Statics::new();
        let req = download(None, Some(&c.pin));
        assert_eq!(
            refused(&mut s, &req, BODY, &st.unit()),
            ApiError::Unauthorized
        );
        assert_nothing_held(&st);
    }

    #[test]
    fn a_download_asks_for_the_pin_again() {
        let (mut s, c) = Session::new();
        let st = Statics::new();
        let unit = st.unit();
        let req = download(Some(&c.token), None);
        assert_eq!(refused(&mut s, &req, BODY, &unit), ApiError::PinRequired);
        let wrong = b64(b"000000");
        let req = download(Some(&c.token), Some(&wrong));
        let (_, check, held) = admit_with(&mut s, &req, BODY, true, &unit).unwrap();
        let checked = s.checked(check, held, None, 1);
        assert_eq!(checked.map(drop), Err(ApiError::WrongPin));
        assert_nothing_held(&st);
    }

    #[test]
    fn an_open_firmware_page_downloads_without_the_password() {
        let mut s = open_firmware_page();
        let st = Statics::new();
        let unit = st.unit();
        let req = download(None, None);
        let no_clock = admit_with(&mut s, &req, BODY, false, &unit);
        assert_eq!(no_clock.map(drop).unwrap_err(), ApiError::ClockNotSet);
        assert_nothing_held(&st);
        let (_, check, _held) = admit_with(&mut s, &req, BODY, true, &unit).unwrap();
        assert!(matches!(check, UploadCheck::Open(_)));
    }

    #[test]
    fn scenario_unknown_member() {
        let (mut s, c) = Session::new();
        let st = Statics::new();
        let req = download(Some(&c.token), Some(&c.pin));
        for body in [
            &br#"{"version":"v1.2.0","url":"https://example.org/a.bin"}"#[..],
            br#"{"url":"https://example.org/a.bin"}"#,
            br#"{"version":120}"#,
            b"{}",
            b"",
        ] {
            assert_eq!(
                refused(&mut s, &req, body, &st.unit()),
                ApiError::InvalidBody
            );
        }
        assert_nothing_held(&st);
    }

    #[test]
    fn scenario_address_in_the_request() {
        let (mut s, c) = Session::new();
        let st = Statics::new();
        let req = download(Some(&c.token), Some(&c.pin));
        for text in ["https://example.org/a.bin", "../v1.2.0", "latest", ""] {
            let body = format!(r#"{{"version":"{text}"}}"#);
            assert_eq!(
                refused(&mut s, &req, body.as_bytes(), &st.unit()),
                NOT_A_VERSION
            );
        }
        assert_nothing_held(&st);
    }

    #[test]
    fn scenario_no_clock() {
        let (mut s, c) = Session::new();
        let st = Statics::new();
        let req = download(Some(&c.token), Some(&c.pin));
        let admitted = admit_with(&mut s, &req, BODY, false, &st.unit());
        assert_eq!(admitted.map(drop).unwrap_err(), ApiError::ClockNotSet);
        assert!(!st.slots.is_updating());
        assert_nothing_held(&st);
        // The check of the password that it had started is given back.
        assert!(admit_with(&mut s, &req, BODY, true, &st.unit()).is_ok());
    }

    /// The figures of design D5: the connection takes 10,240 B more than an upload.
    #[test]
    fn scenario_memory_short() {
        let (mut s, c) = Session::new();
        let st = Statics::new();
        let mut unit = st.unit();
        unit.heap.work_block_bytes += 10_240;
        unit.heap.free_bytes = unit.heap.work_block_bytes + unit.heap.reserve_held_bytes - 1;
        let req = download(Some(&c.token), Some(&c.pin));
        assert_eq!(refused(&mut s, &req, BODY, &unit), ApiError::Busy);
        assert_nothing_held(&st);
        unit.heap.free_bytes += 1;
        assert!(admit_with(&mut s, &req, BODY, true, &unit).is_ok());
    }

    #[test]
    fn scenario_upload_at_the_same_time() {
        let (mut s, c) = Session::new();
        let st = Statics::new();
        let unit = st.unit();
        let req = download(Some(&c.token), Some(&c.pin));
        let (_, check, held) = admit_with(&mut s, &req, BODY, true, &unit).unwrap();
        let running = s.checked(check, held, None, 1).unwrap();
        assert_eq!(
            s.refused(&c.request(935_312), &unit),
            ApiError::UpdateInProgress
        );
        assert_eq!(
            refused(&mut s, &req, BODY, &unit),
            ApiError::UpdateInProgress
        );
        assert_eq!(st.slots.update_hold(), 1, "the download goes on");
        drop(running);
    }

    #[test]
    fn scenario_charge_in_progress() {
        let (mut s, c) = Session::new();
        let st = Statics::new();
        let mut charging = idle_snapshot(1_000);
        charging.state.link = evse_core::charger::LinkStatus::Up;
        charging.state.status = evse_core::charger::ChargeStatus::Charging;
        let mut unit = st.unit();
        unit.charger = Some(ChargerView {
            state: &charging.state,
            read_at_ms: 1_000,
            now_ms: 1_000,
        });
        let req = download(Some(&c.token), Some(&c.pin));
        assert_eq!(
            refused(&mut s, &req, BODY, &unit),
            ApiError::ChargeInProgress
        );
        assert_nothing_held(&st);
    }

    #[test]
    fn scenario_download_larger_than_the_slot() {
        let (mut s, c) = Session::new();
        let st = Statics::new();
        let unit = st.unit();
        let req = download(Some(&c.token), Some(&c.pin));
        let (_, check, held) = admit_with(&mut s, &req, BODY, true, &unit).unwrap();
        let upload = s.checked(check, held, None, 1).unwrap();
        let too_large = Err(ApiError::ImageTooLarge {
            max_bytes: 1_966_080,
        });
        assert_eq!(upload.fits(2_026_720), too_large);
        assert_eq!(upload.fits(u64::from(SLOT_4MB) + 1), too_large);
        // Not cut to 32 bits.
        assert_eq!(upload.fits((1 << 32) + 100), too_large);
        assert_eq!(upload.fits(u64::from(SLOT_4MB)), Ok(SLOT_4MB));
        drop(upload);
        assert_eq!(st.slots.update_hold(), 0);
    }

    /// Everything wrong at once, then one cause less at a time.
    #[test]
    fn the_refusals_come_in_the_order_of_the_design() {
        let (mut s, c) = Session::new();
        let st = Statics::new();
        let mut unit = st.unit();
        unit.ota = None;
        let mut req = download(None, None);
        req.origin = Some(b"http://evil.example");
        req.path = PATH;
        req.method = b"GET";
        req.content_length = ContentLength::Malformed;
        req.content_type = Some(b"text/plain");
        let too_long = [b' '; guard::MAX_BODY + 1];
        let address = br#"{"version":"https://example.org/a.bin"}"#;

        assert_eq!(
            refused(&mut s, &req, &too_long, &unit),
            ApiError::OriginRejected
        );
        req.origin = None;
        assert_eq!(refused(&mut s, &req, &too_long, &unit), ApiError::NotFound);
        req.path = DOWNLOAD_PATH;
        assert_eq!(
            refused(&mut s, &req, &too_long, &unit),
            ApiError::MethodNotAllowed
        );
        req.method = b"POST";
        assert_eq!(
            refused(&mut s, &req, &too_long, &unit),
            ApiError::InvalidBody
        );
        req.content_length = ContentLength::Bytes(too_long.len() as u64);
        assert_eq!(
            refused(&mut s, &req, &too_long, &unit),
            ApiError::BodyTooLarge
        );
        assert_eq!(
            refused(&mut s, &req, address, &unit),
            ApiError::UnsupportedMediaType
        );
        req.content_type = Some(b"application/json");
        assert_eq!(refused(&mut s, &req, address, &unit), NOT_A_VERSION);
        let no_session = admit_with(&mut s, &req, BODY, false, &unit);
        assert_eq!(no_session.map(drop).unwrap_err(), ApiError::Unauthorized);
        req.authorization = Some(&c.token);
        let no_clock = admit_with(&mut s, &req, BODY, false, &unit);
        assert_eq!(no_clock.map(drop).unwrap_err(), ApiError::ClockNotSet);
        assert_eq!(refused(&mut s, &req, BODY, &unit), ApiError::OtaUnavailable);
        unit.ota = Some(ota_4mb());
        assert_eq!(refused(&mut s, &req, BODY, &unit), ApiError::PinRequired);
        assert_nothing_held(&st);
    }

    #[test]
    fn a_running_update_is_told_from_a_factory_reset() {
        let (mut s, c) = Session::new();
        let st = Statics::new();
        let unit = st.unit();
        let off = evse_core::charger::Command::SetMode(evse_core::charger::Mode::Off);
        let reset = st.slots.submit_exclusive(off, 0).unwrap();
        assert!(st.slots.is_held() && !st.slots.is_updating());
        drop(reset);
        // A foreign image too, which takes no hold; then from the switch to the restart.
        let upload = s.upload(&foreign(c.request(935_312)), &unit).unwrap();
        assert!(st.slots.is_updating());
        let restart = upload.switch(false, 0).unwrap().switched();
        assert!(st.slots.is_updating());
        drop(restart);
    }
}
