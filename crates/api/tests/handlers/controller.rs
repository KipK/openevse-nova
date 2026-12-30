//! `installer/controller` and its three neighbours, from the request to the controller and back
//! (changes `m3-cable-current-detection` 3.1, 3.2 and `m3-controller-installer-tools` 3.1, 3.5), L1.
//! [`Unit`] plays both cores as the firmware does: the handler side on [`Rig`], the charger loop on the
//! real `Charger` in front of the fake controller. When a command may leave is the matter of the link
//! (`rapi`, `tests/controller_settings.rs`); here one case per answer.
use api::controller::{self, resource_of, ControllerView, Resource};
use api::error::ApiError;
use api::firmware_update::{self, ContentLength, Heap, OtaState, Slot, UpdateLatch};
use api::queue::InstallerWait;
use api::reset::board::{BoardReset, Reading, Refusal};
use api::reset::ResetFlow;
use api::route::{dispatch, Call, InstallerCall};
use api::state::StateContext;
use api::ws::{Hub, Interface};
use config::Pages;
use evse_core::charger::Command;
use rapi::link::Health;

use crate::contract::assert_declared;
use crate::installer::{Rig, PIN};
use crate::link_support::{FakeController, Override};
use crate::reset::at_board::{gesture, CLAIMED};
use crate::samples::{error_exchange, exchange, request, sample, Exchange, POLICY};
use crate::state::{context, get_state};

const SETTINGS: &str = "/api/v1/installer/controller";
const CALIBRATION: &str = "/api/v1/installer/controller/calibration";
const DISPLAY: &str = "/api/v1/installer/controller/display";
const RESTART: &str = "/api/v1/installer/controller/restart";

/// Level 2, chosen; every check on, no cable detection.
const LEVEL_2: u16 = 0x0021;

struct Unit {
    rig: Rig,
    /// What the charger loop published last.
    view: ControllerView,
}

/// The request is refused at once, or waits.
type Asked = Result<InstallerWait<'static>, Exchange>;

impl Unit {
    /// Synced, past the start window of Nova, with nothing connected.
    fn new(set_up: impl FnOnce(&mut FakeController)) -> Unit {
        Unit::commissioned(Some(32_000), set_up)
    }

    fn commissioned(installer_ma: Option<u32>, set_up: impl FnOnce(&mut FakeController)) -> Unit {
        let mut rig = Rig::bare(installer_ma, None);
        rig.h.ctl = FakeController::idle_v9();
        rig.h.ctl.at_events = true;
        rig.h.ctl.ev_flag = true;
        rig.h.ctl.ge_flags = LEVEL_2;
        set_up(&mut rig.h.ctl);
        rig.h.installer_writes = true;
        rig.h.start();
        rig.h.advance(65_000);
        Unit::on(rig)
    }

    fn on(rig: Rig) -> Unit {
        let view = ControllerView::of(&rig.h.ch);
        Unit { rig, view }
    }

    /// Restarted with these pages open, and a client without a token.
    fn open(pages: Pages) -> Unit {
        let mut rig = Rig::bare(Some(32_000), None).with_open_pages(pages);
        rig.h.ctl = FakeController::idle_v9();
        rig.h.installer_writes = true;
        rig.h.start();
        rig.h.advance(65_000);
        Unit::on(rig)
    }

    /// The handler up to its wait, on the view last published.
    fn ask(&mut self, method: &str, path: &str, body: &str) -> Asked {
        let view = self.view;
        let asked = self
            .rig
            .installer_call(method, path, body, |rig, call, authorized| {
                let Call::Installer(InstallerCall::ChangeController(gated), _) = call else {
                    panic!("{path} changes nothing")
                };
                let command = gated.open(authorized)?;
                let header = (!rig.anonymous).then(|| rig.authorization());
                let now = rig.now();
                controller::ask(
                    &mut rig.auth,
                    rig.slots,
                    command,
                    header.as_deref(),
                    &view,
                    now,
                )
            });
        asked.map_err(|e| {
            let ex = error_exchange(e);
            assert_declared(method, path, &ex);
            ex
        })
    }

    /// One turn of the charger loop: a request, then each frame and what it ended.
    fn charger_turn(&mut self) {
        let h = &mut self.rig.h;
        self.rig.slots.installer_to_link(&mut h.ch, h.now);
        while h.step() {
            Self::ended(&mut self.view, self.rig.slots, &mut h.ch);
        }
        Self::ended(&mut self.view, self.rig.slots, &mut h.ch);
    }

    fn ended(
        view: &mut ControllerView,
        slots: &api::queue::Slots,
        charger: &mut evse_core::charger::Charger,
    ) {
        slots.installer_from_link(charger, |c| *view = ControllerView::of(c));
    }

    /// Both cores for `ms`.
    fn advance(&mut self, ms: u64) {
        for _ in 0..ms.div_ceil(100) {
            self.charger_turn();
            self.rig.h.advance(100);
            Self::ended(&mut self.view, self.rig.slots, &mut self.rig.h.ch);
        }
    }

    /// The answer of a request that waits, if it is there.
    fn answer(&self, wait: &InstallerWait<'_>, resource: Resource) -> Option<Exchange> {
        let result = controller::answer(wait, self.rig.now())?;
        Some(match result {
            Ok(()) => exchange(|buf| controller::render(resource, &self.view, buf)),
            Err(e) => error_exchange(e),
        })
    }

    /// Both cores until the answer.
    fn wait_for(&mut self, wait: InstallerWait<'_>, resource: Resource) -> Exchange {
        for _ in 0..250 {
            self.charger_turn();
            if let Some(ex) = self.answer(&wait, resource) {
                return ex;
            }
            self.advance(100);
        }
        panic!("never answered")
    }

    fn call(&mut self, method: &str, path: &str, body: &str) -> Exchange {
        let (resource, schema, case) = match path {
            SETTINGS => (Resource::Settings, "ControllerSettings", "settings"),
            CALIBRATION => (
                Resource::Calibration,
                "ControllerCalibration",
                "calibration",
            ),
            DISPLAY => (Resource::Display, "ControllerDisplay", "display"),
            _ => (Resource::Restart, "Empty", "controller_restart"),
        };
        let ex = if method == "GET" {
            let shown = self
                .rig
                .installer_call(method, path, body, |_, call, authorized| {
                    let Call::Installer(InstallerCall::GetController(gated), _) = call else {
                        panic!("{path} shows nothing")
                    };
                    gated.open(authorized)
                });
            match shown {
                Ok(shown) => {
                    assert_eq!(shown, resource);
                    exchange(|buf| controller::render(shown, &self.view, buf))
                }
                Err(e) => error_exchange(e),
            }
        } else {
            match self.ask(method, path, body) {
                Ok(wait) => self.wait_for(wait, resource),
                Err(ex) => ex,
            }
        };
        assert_declared(method, path, &ex);
        sample(schema, &format!("{case}_{}", method.to_lowercase()), &ex);
        ex
    }

    fn put(&mut self, path: &str, body: &str) -> Exchange {
        self.call("PUT", path, body)
    }

    fn restart(&mut self) -> Exchange {
        self.call("POST", RESTART, "{}")
    }

    /// Frames of the installer path sent so far, the current that is put back left out.
    fn writes(&self) -> Vec<&str> {
        let bodies = self.rig.h.bodies_from(0);
        bodies
            .into_iter()
            .filter(|b| crate::link_support::is_installer_body(b))
            .collect()
    }

    fn vehicle(&mut self, state: u8) {
        self.rig.h.ctl.state = state;
        self.rig.h.ctl.awake_state = state;
        let at = self.rig.h.ctl.at_line();
        self.rig.h.inject(&at);
        self.rig.h.advance(5_000);
    }

    fn controller_starts(&mut self) {
        let now = self.rig.h.now;
        self.rig.h.ctl.power_on(now);
        let start = self.rig.h.ctl.finish_boot(now, false);
        self.rig.h.inject(&start);
    }

    /// The controller starts again before the sync ends: the link neither ends its command nor goes
    /// down.
    fn restarts_while_syncing(&mut self) {
        assert_eq!(self.rig.h.health(), Health::Syncing);
        let now = self.rig.h.now;
        let start = self.rig.h.ctl.reboot(now, 0x01);
        self.rig.h.receive(&start);
        assert!(self.rig.h.step());
        self.rig.h.jump(100);
    }

    /// The charger loop takes what was asked, up to the write of its frame.
    fn write_leaves(&mut self) {
        let slots = self.rig.slots;
        slots.installer_to_link(&mut self.rig.h.ch, self.rig.h.now);
        while self.writes().is_empty() {
            assert!(self.rig.h.step());
        }
    }

    /// The admission of a firmware upload without a token, dropped at once.
    fn upload(&mut self) -> Result<(), ApiError> {
        let target = Slot {
            offset: 0x1f0000,
            size: 1_966_080,
        };
        let unit = firmware_update::Unit {
            ota: Some(OtaState {
                target: Some(target),
                flash_capacity: 4 * 1024 * 1024,
                confirmed: true,
            }),
            storage_read_only: false,
            interface: Interface::Station,
            heap: Heap {
                free_bytes: 105_000,
                work_block_bytes: 7_000,
                reserve_full_bytes: 40_000,
                reserve_held_bytes: 40_000,
            },
            charger: None,
            slots: self.rig.slots,
            hub: &Hub::new(),
            latch: &UpdateLatch::new(),
        };
        let req = firmware_update::Request {
            method: b"POST",
            path: firmware_update::PATH,
            query: b"",
            host: Some(b"nova-a1b2c3.local"),
            origin: None,
            content_type: Some(b"application/octet-stream"),
            authorization: None,
            installer_pin: None,
            content_length: ContentLength::Bytes(935_312),
        };
        let now = self.rig.now();
        firmware_update::admit(&POLICY, &req, &unit, &mut self.rig.auth, now).map(drop)
    }

    /// The state shows the warning `safety_check_disabled`, as the glue publishes it.
    fn warns_of_a_check(&self) -> bool {
        let h = &self.rig.h;
        let ctx = StateContext {
            safety_check_disabled: h.ch.controller_health().safety_check_disabled(),
            ..context()
        };
        let state = get_state(h, h.now, &ctx, "controller_check");
        state.body.contains(r#""safety_check_disabled""#)
    }
}

fn error(status: u16, rest: &str) -> (u16, String) {
    (status, format!(r#"{{"error":{{"code":{rest}}}}}"#))
}

fn answered(ex: Exchange) -> (u16, String) {
    (ex.status, ex.body)
}

fn busy() -> (u16, String) {
    error(503, r#""busy""#)
}

fn state_unknown() -> (u16, String) {
    error(409, r#""controller_state_unknown""#)
}

fn refused() -> (u16, String) {
    error(409, r#""command_refused""#)
}

/// The member `name` of a rendered resource.
fn member(ex: &Exchange, name: &str) -> String {
    let body: serde_json::Value = serde_json::from_str(&ex.body).expect("JSON");
    body[name].to_string()
}

// ---- what is shown ---------------------------------------------------------------------------

#[test]
fn a_v9_controller_shows_every_setting() {
    let mut unit = Unit::new(|ctl| {
        ctl.ge_flags = LEVEL_2 | 0x0008 | 0x0040;
        ctl.eeprom_max_a = 24;
        ctl.fault_counts = [0, 14, 0];
        ctl.calibration = [220, -135];
    });
    let on = r#"{"value":true,"changeable":true}"#;
    let expected = format!(
        concat!(
            r#"{{"cable_detection":{on},"#,
            r#""max_current_ma":{{"value":24000,"changeable":true}},"#,
            r#""hardware_max_current_ma":{{"value":80000,"changeable":true}},"#,
            r#""service_level":{{"value":2,"detected":false,"changeable":true}},"#,
            r#""diode":{on},"vent":{on},"ground":{{"value":false,"changeable":true}},"#,
            r#""stuck_relay":{on},"gfi_self_test":{on},"temperature":{on},"over_current":{on},"#,
            r#""boot_lock":{on},"fault_counters":"#,
            r#"{{"value":{{"gfci":0,"ground":14,"stuck_relay":0}},"changeable":true}}}}"#,
        ),
        on = on
    );
    assert_eq!(answered(unit.call("GET", SETTINGS, "")), (200, expected));
    assert_eq!(
        unit.call("GET", CALIBRATION, "").body,
        r#"{"current_calibration":{"value":{"scale":220,"offset_ma":-135},"changeable":true}}"#
    );
    assert_eq!(
        unit.call("GET", DISPLAY, "").body,
        r#"{"display_type":{"value":"colour","changeable":true}}"#
    );
}

#[test]
fn nothing_is_known_nor_changeable_before_the_first_reading() {
    let mut unit = Unit::on(Rig::bare(Some(32_000), None));
    for path in [SETTINGS, CALIBRATION, DISPLAY] {
        let ex = unit.call("GET", path, "");
        assert_eq!(ex.status, 200);
        let body: serde_json::Value = serde_json::from_str(&ex.body).unwrap();
        for (name, setting) in body.as_object().unwrap() {
            assert!(setting["value"].is_null(), "{name}: {setting}");
            assert_eq!(setting["changeable"], false, "{name}: {setting}");
        }
    }
}

/// "Version 8 controller that reads the cable", the one that does not, and what else is of v9.
#[test]
fn a_v8_controller_changes_only_what_it_has() {
    for (version, detection) in [("8.2.3.T2", "true"), ("8.2.3.EU", "false")] {
        let mut unit = Unit::new(|ctl| {
            ctl.version = version;
            ctl.boot_lock_enabled = false;
            ctl.ge_flags = LEVEL_2;
        });
        let ex = unit.call("GET", SETTINGS, "");
        let fixed = format!(r#"{{"changeable":false,"value":{detection}}}"#);
        assert_eq!(member(&ex, "cable_detection"), fixed);
        for name in ["over_current", "boot_lock"] {
            let absent = r#"{"changeable":false,"value":null}"#;
            assert_eq!(member(&ex, name), absent, "{name}");
        }
        assert!(member(&ex, "fault_counters").contains(r#""changeable":false"#));
        assert!(member(&ex, "ground").contains(r#""changeable":true"#));
        for body in [
            r#"{"cable_detection":true}"#,
            r#"{"cable_detection":false,"confirm":"cable_detection"}"#,
            r#"{"over_current":false,"confirm":"over_current"}"#,
            r#"{"boot_lock":true}"#,
            r#"{"fault_counters":0,"confirm":"fault_counters"}"#,
        ] {
            assert_eq!(answered(unit.put(SETTINGS, body)), refused(), "{body}");
        }
        assert!(unit.writes().is_empty());
    }
}

// ---- what is written -------------------------------------------------------------------------

#[test]
fn each_setting_is_written_once_and_read_back() {
    #[rustfmt::skip] // one setting per line
    let cases = [
        (SETTINGS, r#"{"cable_detection":true}"#, "FF P 1", "cable_detection", r#"{"changeable":true,"value":true}"#),
        (SETTINGS, r#"{"max_current_ma":28000}"#, "SC 28", "max_current_ma", r#"{"changeable":true,"value":28000}"#),
        (SETTINGS, r#"{"hardware_max_current_ma":40000,"confirm":"hardware_max_current_ma"}"#, "SC 40 M", "hardware_max_current_ma", r#"{"changeable":false,"value":40000}"#),
        (SETTINGS, r#"{"diode":false,"confirm":"diode"}"#, "FF D 0", "diode", r#"{"changeable":true,"value":false}"#),
        (SETTINGS, r#"{"vent":false,"confirm":"vent"}"#, "FF V 0", "vent", r#"{"changeable":true,"value":false}"#),
        (SETTINGS, r#"{"ground":false,"confirm":"ground"}"#, "FF G 0", "ground", r#"{"changeable":true,"value":false}"#),
        (SETTINGS, r#"{"stuck_relay":false,"confirm":"stuck_relay"}"#, "FF R 0", "stuck_relay", r#"{"changeable":true,"value":false}"#),
        (SETTINGS, r#"{"gfi_self_test":false,"confirm":"gfi_self_test"}"#, "FF F 0", "gfi_self_test", r#"{"changeable":true,"value":false}"#),
        (SETTINGS, r#"{"temperature":false,"confirm":"temperature"}"#, "FF T 0", "temperature", r#"{"changeable":true,"value":false}"#),
        (SETTINGS, r#"{"over_current":false,"confirm":"over_current"}"#, "FF O 0", "over_current", r#"{"changeable":true,"value":false}"#),
        (SETTINGS, r#"{"boot_lock":false,"confirm":"boot_lock"}"#, "FF L 0", "boot_lock", r#"{"changeable":true,"value":false}"#),
        (SETTINGS, r#"{"fault_counters":0,"confirm":"fault_counters"}"#, "FC", "fault_counters", r#"{"changeable":true,"value":{"gfci":0,"ground":0,"stuck_relay":0}}"#),
        (CALIBRATION, r#"{"current_calibration":{"scale":37,"offset_ma":-135}}"#, "SA 37 -135", "current_calibration", r#"{"changeable":true,"value":{"offset_ma":-135,"scale":37}}"#),
        (DISPLAY, r#"{"display_type":"monochrome"}"#, "S0 0", "display_type", r#"{"changeable":true,"value":"monochrome"}"#),
    ];
    for (path, body, frame, name, shown) in cases {
        let mut unit = Unit::new(|ctl| {
            ctl.fault_counts = [0, 14, 0];
            ctl.eeprom_max_a = 24;
        });
        let ex = unit.put(path, body);
        assert_eq!(ex.status, 200, "{body}: {}", ex.body);
        assert_eq!(member(&ex, name), shown);
        assert_eq!(unit.writes(), [frame]);
        assert_eq!(unit.call("GET", path, "").body, ex.body, "{body}");
        // The slot is free again.
        assert_eq!(
            unit.put(DISPLAY, r#"{"display_type":"colour"}"#).status,
            200
        );
    }
}

/// "Wrong detection corrected".
#[test]
fn the_service_level_is_set_in_off_only() {
    let mut unit = Unit::new(|ctl| {
        ctl.ge_flags = 0;
        ctl.other_level_max_a = 32;
    });
    let ex = unit.call("GET", SETTINGS, "");
    let detected = r#"{"changeable":true,"detected":true,"value":1}"#;
    assert_eq!(member(&ex, "service_level"), detected);
    let body = r#"{"service_level":2}"#;
    assert_eq!(answered(unit.put(SETTINGS, body)), state_unknown());
    let off = Command::SetMode(evse_core::charger::Mode::Off);
    assert!(unit.rig.h.command(off).is_ok());
    unit.rig.h.advance(5_000);
    let ex = unit.put(SETTINGS, body);
    let set = r#"{"changeable":true,"detected":false,"value":2}"#;
    assert_eq!(member(&ex, "service_level"), set);
    assert_eq!(unit.writes(), ["SL 2"]);
}

#[test]
fn a_value_already_there_is_answered_without_a_write() {
    let mut unit = Unit::new(|_| {});
    let ex = unit.put(SETTINGS, r#"{"ground":true}"#);
    assert_eq!(ex.status, 200);
    assert!(unit.writes().is_empty());
}

// ---- what is refused -------------------------------------------------------------------------

/// The body alone: nothing is asked of the charger loop.
#[test]
fn a_body_is_refused_before_anything_else() {
    let invalid = |field: &str| error(422, &format!(r#""invalid_field","field":"{field}""#));
    let body = || error(400, r#""invalid_body""#);
    let unconfirmed = || error(422, r#""confirmation_required""#);
    #[rustfmt::skip] // one body per line
    let cases = [
        // "Two settings at once", or none.
        (SETTINGS, "{}", invalid("setting")),
        (SETTINGS, r#"{"confirm":"ground"}"#, invalid("setting")),
        (SETTINGS, r#"{"ground":true,"vent":true}"#, invalid("setting")),
        (CALIBRATION, "{}", invalid("setting")),
        // "Setting of another resource", alone or not.
        (SETTINGS, r#"{"current_calibration":{"scale":214,"offset_ma":0}}"#, body()),
        (SETTINGS, r#"{"ground":true,"display_type":"colour"}"#, body()),
        (CALIBRATION, r#"{"ground":false,"confirm":"ground"}"#, body()),
        (CALIBRATION, r#"{"display_type":"colour"}"#, body()),
        (DISPLAY, r#"{"cable_detection":true}"#, body()),
        (DISPLAY, r#"{"current_calibration":{"scale":214,"offset_ma":0}}"#, body()),
        // Shape.
        (SETTINGS, r#"{"restart":true}"#, body()),
        (SETTINGS, r#"{"ground":null}"#, body()),
        (SETTINGS, r#"{"ground":true,"ground":true}"#, body()),
        (CALIBRATION, r#"{"current_calibration":{"scale":214}}"#, body()),
        (DISPLAY, r#"{"display_type":"green"}"#, body()),
        // `confirm` is of the settings only.
        (CALIBRATION, r#"{"current_calibration":{"scale":214,"offset_ma":0},"confirm":"current_calibration"}"#, body()),
        (DISPLAY, r#"{"display_type":"colour","confirm":"display_type"}"#, body()),
        (DISPLAY, r#"{"confirm":"display_type"}"#, body()),
        // Values.
        (SETTINGS, r#"{"max_current_ma":16500}"#, invalid("max_current_ma")),
        (SETTINGS, r#"{"hardware_max_current_ma":40001,"confirm":"hardware_max_current_ma"}"#, invalid("hardware_max_current_ma")),
        (SETTINGS, r#"{"service_level":3}"#, error(422, r#""invalid_field","field":"service_level","min":1,"max":2"#)),
        (SETTINGS, r#"{"fault_counters":1,"confirm":"fault_counters"}"#, error(422, r#""invalid_field","field":"fault_counters","min":0,"max":0"#)),
        (CALIBRATION, r#"{"current_calibration":{"scale":40000,"offset_ma":0}}"#, invalid("scale")),
        (CALIBRATION, r#"{"current_calibration":{"scale":220,"offset_ma":-32769}}"#, invalid("offset_ma")),
        // Confirmation: absent, or of another setting.
        (SETTINGS, r#"{"cable_detection":false}"#, unconfirmed()),
        (SETTINGS, r#"{"cable_detection":false,"confirm":"ground"}"#, unconfirmed()),
        (SETTINGS, r#"{"hardware_max_current_ma":40000}"#, unconfirmed()),
        (SETTINGS, r#"{"hardware_max_current_ma":40000,"confirm":"max_current_ma"}"#, unconfirmed()),
        (SETTINGS, r#"{"diode":false}"#, unconfirmed()),
        (SETTINGS, r#"{"vent":false}"#, unconfirmed()),
        (SETTINGS, r#"{"ground":false,"confirm":"diode"}"#, unconfirmed()),
        (SETTINGS, r#"{"stuck_relay":false}"#, unconfirmed()),
        (SETTINGS, r#"{"gfi_self_test":false}"#, unconfirmed()),
        (SETTINGS, r#"{"temperature":false}"#, unconfirmed()),
        (SETTINGS, r#"{"over_current":false}"#, unconfirmed()),
        (SETTINGS, r#"{"boot_lock":false}"#, unconfirmed()),
        (SETTINGS, r#"{"fault_counters":0}"#, unconfirmed()),
    ];
    let mut unit = Unit::new(|_| {});
    let sent = unit.rig.h.sent.len();
    for (path, body, expected) in cases {
        let Err(ex) = unit.ask("PUT", path, body) else {
            panic!("{body} was accepted")
        };
        assert_eq!(answered(ex), expected, "{path} {body}");
    }
    unit.charger_turn();
    assert_eq!(unit.rig.h.sent.len(), sent, "nothing was read either");
    // The same, whatever the state of the controller.
    unit.rig.h.ctl.mute = true;
    unit.rig.h.advance(60_000);
    unit.view = ControllerView::of(&unit.rig.h.ch);
    let ex = unit.put(SETTINGS, r#"{"ground":false}"#);
    assert_eq!(answered(ex), unconfirmed());
}

fn limits(min_ma: u32, max_ma: u32) -> (u16, String) {
    let bounds = format!(r#""limit_out_of_range","min_ma":{min_ma},"max_ma":{max_ma}"#);
    error(422, &bounds)
}

/// The installer maximum, the installer request, and the answer.
#[test]
fn the_maximums_stay_in_their_bounds() {
    let kept = |ma: u32| format!(r#"{{"max_current_ma":{ma}}}"#);
    let hardware = |ma: u32| {
        format!(r#"{{"hardware_max_current_ma":{ma},"confirm":"hardware_max_current_ma"}}"#)
    };
    let unset = || error(409, r#""limits_not_set""#);
    let level_1 = 0x0020;
    let cases = [
        (Some(16_000), LEVEL_2, kept(32_000), limits(6_000, 16_000)),
        (Some(32_000), LEVEL_2, kept(5_000), limits(6_000, 32_000)),
        (Some(32_000), LEVEL_2, kept(0), limits(6_000, 32_000)),
        (Some(32_000), LEVEL_2, kept(300_000), limits(6_000, 32_000)),
        (Some(32_000), level_1, kept(32_000), limits(6_000, 24_000)),
        (None, LEVEL_2, kept(16_000), unset()),
        (
            Some(32_000),
            LEVEL_2,
            hardware(16_000),
            limits(32_000, 79_000),
        ),
        (
            Some(32_000),
            LEVEL_2,
            hardware(80_000),
            limits(32_000, 79_000),
        ),
        (
            Some(32_000),
            LEVEL_2,
            hardware(5_000),
            limits(32_000, 79_000),
        ),
        (None, LEVEL_2, hardware(40_000), unset()),
        // Nothing left to set, and level 1.
        (Some(80_000), LEVEL_2, hardware(79_000), refused()),
        (Some(32_000), level_1, hardware(40_000), refused()),
    ];
    for (installer_ma, flags, body, expected) in cases {
        let mut unit = Unit::commissioned(installer_ma, |ctl| ctl.ge_flags = flags);
        let ex = unit.put(SETTINGS, &body);
        assert_eq!(answered(ex), expected, "{installer_ma:?} {flags:#x} {body}");
        assert!(unit.writes().is_empty());
    }
}

/// "Another value read" and "Level 1".
#[test]
fn a_hardware_maximum_that_was_set_is_shown_and_fixed() {
    let mut unit = Unit::new(|ctl| ctl.hw_max_a = 32);
    let ex = unit.call("GET", SETTINGS, "");
    let fixed = r#"{"changeable":false,"value":32000}"#;
    assert_eq!(member(&ex, "hardware_max_current_ma"), fixed);
    let body = r#"{"hardware_max_current_ma":40000,"confirm":"hardware_max_current_ma"}"#;
    assert_eq!(answered(unit.put(SETTINGS, body)), refused());
    assert!(unit.writes().is_empty());
    let mut unit = Unit::new(|ctl| ctl.ge_flags = 0x0020);
    let ex = unit.call("GET", SETTINGS, "");
    let unknown = r#"{"changeable":false,"value":null}"#;
    assert_eq!(member(&ex, "hardware_max_current_ma"), unknown);
}

/// "Installer maximum lowered meanwhile": the handler judges on the last view, the charger loop on
/// the installer maximum in force.
#[test]
fn the_bounds_are_checked_again_by_the_charger_loop() {
    let mut unit = Unit::new(|_| {});
    let Ok(wait) = unit.ask("PUT", SETTINGS, r#"{"max_current_ma":20000}"#) else {
        panic!("within the bounds of the view")
    };
    unit.rig.h.set_installer_max(16_000);
    let ex = unit.wait_for(wait, Resource::Settings);
    assert_eq!(answered(ex), limits(6_000, 16_000));
    assert!(unit.writes().is_empty());
}

#[test]
fn a_setting_waits_for_a_controller_without_a_vehicle() {
    let on = r#"{"cable_detection":true}"#;
    let mut unit = Unit::new(|_| {});
    unit.vehicle(0x02);
    let ex = unit.put(SETTINGS, on);
    assert_eq!(answered(ex), error(409, r#""vehicle_connected""#));
    assert!(unit.writes().is_empty());
    // "Turn on during a fault".
    let mut unit = Unit::new(|_| {});
    let now = unit.rig.h.now;
    let fault = unit.rig.h.ctl.enter_fault(now, 0x0F);
    unit.rig.h.inject(&fault);
    assert_eq!(answered(unit.put(SETTINGS, on)), state_unknown());
    assert!(unit.writes().is_empty());
    // "Heartbeat not verified".
    let mut unit = Unit::new(|ctl| ctl.heartbeat_supported = false);
    let ex = unit.put(SETTINGS, r#"{"max_current_ma":16000}"#);
    assert_eq!(answered(ex), state_unknown());
    assert!(unit.writes().is_empty());
}

/// `$NK`: "Controller without the setting", "Set to 80 A before", "Controller without the command",
/// "Controller without a colour display". The resource shows what it showed.
#[test]
fn a_command_that_the_controller_refuses_changes_nothing() {
    #[rustfmt::skip] // one setting per line
    let cases = [
        (SETTINGS, "FF", "FF P 1", r#"{"cable_detection":true}"#),
        (SETTINGS, "SC", "SC 40 M", r#"{"hardware_max_current_ma":40000,"confirm":"hardware_max_current_ma"}"#),
        (SETTINGS, "FC", "FC", r#"{"fault_counters":0,"confirm":"fault_counters"}"#),
        (DISPLAY, "S0", "S0 0", r#"{"display_type":"monochrome"}"#),
    ];
    for (path, name, frame, body) in cases {
        let mut unit = Unit::new(|ctl| ctl.fault_counts = [0, 14, 0]);
        let before = unit.call("GET", path, "").body;
        unit.rig.h.ctl.override_next(name, Override::Nk(""));
        assert_eq!(answered(unit.put(path, body)), refused(), "{body}");
        assert_eq!(unit.writes(), [frame]);
        assert_eq!(unit.call("GET", path, "").body, before, "{body}");
    }
}

/// "Older controller and a negative offset": the value changed, and not to the one asked. The answer
/// is an error, and the resource shows what is in force.
#[test]
fn a_value_stored_wrong_is_refused_and_shown() {
    let mut unit = Unit::new(|_| {});
    let body = r#"{"current_calibration":{"scale":220,"offset_ma":-135}}"#;
    let wait = unit.ask("PUT", CALIBRATION, body).unwrap();
    unit.write_leaves();
    assert_eq!(unit.writes(), ["SA 220 -135"]);
    unit.rig.h.ctl.calibration = [220, -2865];
    let ex = unit.wait_for(wait, Resource::Calibration);
    assert_eq!(answered(ex), refused());
    let shown = r#"{"changeable":true,"value":{"offset_ma":-2865,"scale":220}}"#;
    let ex = unit.call("GET", CALIBRATION, "");
    assert_eq!(member(&ex, "current_calibration"), shown);
}

#[test]
fn a_command_that_is_lost_is_not_sent_again() {
    let on = r#"{"cable_detection":true}"#;
    let mut unit = Unit::new(|_| {});
    let before = unit.call("GET", SETTINGS, "").body;
    unit.rig.h.ctl.override_next("FF", Override::Mute);
    let ex = unit.put(SETTINGS, on);
    assert_eq!(answered(ex), error(504, r#""outcome_unknown""#));
    assert_eq!(unit.writes(), ["FF P 1"], "not sent again");
    assert_eq!(unit.call("GET", SETTINGS, "").body, before);
    // The value read back decides.
    let mut unit = Unit::new(|_| {});
    unit.rig.h.ctl.override_next("FF", Override::ReplyLost);
    assert_eq!(unit.put(SETTINGS, on).status, 200);
}

/// "Ground check off", "Ground check restored" and "GFCI self-test off".
#[test]
fn the_state_warns_while_a_check_is_off() {
    let mut unit = Unit::new(|_| {});
    assert!(!unit.warns_of_a_check());
    let ground_off = r#"{"ground":false,"confirm":"ground"}"#;
    assert_eq!(unit.put(SETTINGS, ground_off).status, 200);
    assert!(unit.warns_of_a_check());
    assert_eq!(unit.put(SETTINGS, r#"{"ground":true}"#).status, 200);
    assert!(!unit.warns_of_a_check());
    let test_off = r#"{"gfi_self_test":false,"confirm":"gfi_self_test"}"#;
    assert_eq!(unit.put(SETTINGS, test_off).status, 200);
    assert!(!unit.warns_of_a_check());
}

/// "Reset": what Nova's meter counts from does not change.
#[test]
fn a_reset_of_the_counters_leaves_the_energy_alone() {
    let mut unit = Unit::new(|ctl| ctl.fault_counts = [0, 14, 0]);
    unit.vehicle(0x03);
    unit.rig.h.advance(60_000);
    unit.vehicle(0x01);
    let counted = |unit: &Unit| {
        let counters = unit.rig.h.ch.state(unit.rig.h.now).energy;
        (counters.energy_nj, counters.charge_ms, counters.plug_ins)
    };
    let before = counted(&unit);
    assert!(before.0 > 0 && before.1 > 0, "{before:?}");
    let reset = r#"{"fault_counters":0,"confirm":"fault_counters"}"#;
    assert_eq!(unit.put(SETTINGS, reset).status, 200);
    assert_eq!(unit.writes(), ["FC"]);
    assert_eq!(counted(&unit), before);
}

/// D9: the state of the link is said before the slot is looked at, also on an older view.
#[test]
fn a_link_that_is_not_synced_refuses_at_once() {
    let mut unit = Unit::new(|_| {});
    let synced = unit.view;
    unit.rig.h.ctl.mute = true;
    unit.rig.h.advance(60_000);
    assert_eq!(unit.rig.h.health(), Health::Down);
    let on = r#"{"cable_detection":true}"#;
    let down = ControllerView::of(&unit.rig.h.ch);
    for view in [down, synced] {
        unit.view = view;
        assert_eq!(answered(unit.put(SETTINGS, on)), state_unknown());
        unit.view = view;
        assert_eq!(answered(unit.restart()), error(409, r#""link_not_ready""#));
    }
    assert!(unit.writes().is_empty());
}

// ---- access ----------------------------------------------------------------------------------

/// "Energy counter open" and "Calibration on an open page".
#[test]
fn an_open_page_opens_its_own_resource_only() {
    let unauthorized = || error(401, r#""unauthorized""#);
    let calibration = r#"{"current_calibration":{"scale":214,"offset_ma":0}}"#;
    let check_off = r#"{"ground":false,"confirm":"ground"}"#;
    let mut unit = Unit::open(Pages::ENERGY);
    assert_eq!(unit.call("GET", CALIBRATION, "").status, 200);
    for path in [SETTINGS, DISPLAY] {
        assert_eq!(answered(unit.call("GET", path, "")), unauthorized());
    }
    assert_eq!(unit.put(CALIBRATION, calibration).status, 200);
    assert_eq!(answered(unit.put(SETTINGS, check_off)), unauthorized());
    assert_eq!(answered(unit.restart()), unauthorized());
    assert_eq!(unit.writes(), ["SA 214 0"]);
    // Every page open.
    let mut unit = Unit::open(Pages::ALL);
    assert_eq!(answered(unit.put(SETTINGS, check_off)), unauthorized());
    assert_eq!(answered(unit.call("GET", SETTINGS, "")), unauthorized());
    let display = unit.put(DISPLAY, r#"{"display_type":"monochrome"}"#);
    assert_eq!(display.status, 200);
    assert_eq!(unit.writes(), ["S0 0"]);
    // "Light and screen open": that page alone, not Firmware.
    let monochrome = r#"{"display_type":"monochrome"}"#;
    let mut unit = Unit::open(Pages::DISPLAY);
    assert_eq!(unit.put(DISPLAY, monochrome).status, 200);
    assert_eq!(unit.writes(), ["S0 0"]);
    // "Open and protected page", for the restart.
    let mut unit = Unit::open(Pages::FIRMWARE);
    assert_eq!(answered(unit.put(DISPLAY, monochrome)), unauthorized());
    assert!(unit.writes().is_empty());
    let wait = restart_sent(&mut unit);
    unit.advance(3_000);
    unit.controller_starts();
    let ex = unit.wait_for(wait, Resource::Restart);
    assert_eq!(answered(ex), (200, "{}".into()));
    let mut unit = Unit::open(Pages::NONE);
    assert_eq!(answered(unit.restart()), unauthorized());
    assert!(unit.writes().is_empty());
}

/// The grant asks for the access again, by the page of the command itself; a refusal leaves the slot
/// free.
#[test]
fn a_command_of_a_closed_page_gets_no_grant() {
    let mut unit = Unit::open(Pages::ALL);
    let now = unit.rig.now();
    let command = rapi::InstallerCommand::SetCableDetection(true);
    let slots = unit.rig.slots;
    let view = unit.view;
    let asked = controller::ask(&mut unit.rig.auth, slots, command, None, &view, now);
    assert_eq!(asked.unwrap_err(), ApiError::Unauthorized);
    let display = unit.put(DISPLAY, r#"{"display_type":"monochrome"}"#);
    assert_eq!(display.status, 200);
    assert_eq!(unit.writes(), ["S0 0"]);
}

// ---- one at a time, in time ------------------------------------------------------------------

/// "Second request", from another client, on any of the resources.
#[test]
fn a_second_request_is_busy_until_the_first_has_ended() {
    let mut unit = Unit::new(|_| {});
    let first = unit
        .ask("PUT", SETTINGS, r#"{"cable_detection":true}"#)
        .unwrap();
    let calibration = r#"{"current_calibration":{"scale":214,"offset_ma":0}}"#;
    for (method, path, body) in [
        ("PUT", SETTINGS, r#"{"vent":true}"#),
        ("PUT", CALIBRATION, calibration),
        ("POST", RESTART, "{}"),
    ] {
        let second = unit.ask(method, path, body).unwrap_err();
        assert_eq!(answered(second), busy(), "{path}");
    }
    // In the resync that follows the write too.
    unit.write_leaves();
    unit.view = ControllerView::of(&unit.rig.h.ch);
    assert_eq!(unit.rig.h.health(), Health::Syncing);
    let second = unit.ask("PUT", SETTINGS, r#"{"vent":true}"#).unwrap_err();
    assert_eq!(answered(second), busy());
    assert_eq!(unit.wait_for(first, Resource::Settings).status, 200);
    assert_eq!(unit.writes(), ["FF P 1"]);
}

/// "Even if the client of the first is gone": its outcome goes to nobody.
#[test]
fn an_abandoned_request_keeps_the_slot_until_the_link_ends_it() {
    let mut unit = Unit::new(|_| {});
    let first = unit
        .ask("PUT", SETTINGS, r#"{"cable_detection":true}"#)
        .unwrap();
    let slots = unit.rig.slots;
    slots.installer_to_link(&mut unit.rig.h.ch, unit.rig.h.now);
    drop(first);
    let display = r#"{"display_type":"monochrome"}"#;
    let second = unit.ask("PUT", DISPLAY, display).unwrap_err();
    assert_eq!(answered(second), busy());
    unit.rig.h.ctl.override_next("FF", Override::Nk(""));
    unit.advance(1_000);
    assert_eq!(unit.writes(), ["FF P 1"]);
    // Free, and the refusal of the first is not the answer of this one.
    assert_eq!(unit.put(DISPLAY, display).status, 200);
}

/// What the handler answers with is published before it can know that its command ended.
#[test]
fn the_values_are_published_before_the_outcome() {
    let mut unit = Unit::new(|_| {});
    let on = r#"{"cable_detection":true}"#;
    let wait = unit.ask("PUT", SETTINGS, on).unwrap();
    let slots = unit.rig.slots;
    let h = &mut unit.rig.h;
    slots.installer_to_link(&mut h.ch, h.now);
    let mut published = None;
    while published.is_none() {
        assert!(h.step());
        let now = h.now;
        slots.installer_from_link(&mut h.ch, |charger| {
            assert_eq!(controller::answer(&wait, now), None);
            published = Some(ControllerView::of(charger));
        });
    }
    assert_eq!(controller::answer(&wait, h.now), Some(Ok(())));
    let ex = exchange(|buf| controller::render(Resource::Settings, &published.unwrap(), buf));
    assert!(member(&ex, "cable_detection").contains(r#""value":true"#));
}

/// A request that its client left before the charger loop took it is never sent.
#[test]
fn a_request_given_up_early_is_withdrawn() {
    let mut unit = Unit::new(|_| {});
    drop(unit.ask("PUT", SETTINGS, r#"{"cable_detection":true}"#));
    unit.advance(1_000);
    assert!(unit.writes().is_empty());
    assert_eq!(unit.put(SETTINGS, r#"{"vent":true}"#).status, 200);
}

/// "Link busy": the 3000 ms count from the request, whoever notices.
#[test]
fn a_late_request_is_never_sent() {
    let on = r#"{"cable_detection":true}"#;
    // The charger loop takes it 100 ms before the end, at the end, or later.
    for (late_ms, sent) in [(2_900, 1), (3_000, 0), (5_000, 0)] {
        let mut unit = Unit::new(|_| {});
        let wait = unit.ask("PUT", SETTINGS, on).unwrap();
        unit.rig.h.jump(late_ms);
        unit.charger_turn();
        let ex = unit.wait_for(wait, Resource::Settings);
        let expected = if sent == 1 { 200 } else { 503 };
        assert_eq!(ex.status, expected, "after {late_ms} ms: {}", ex.body);
        assert_eq!(unit.writes().len(), sent, "after {late_ms} ms");
    }
    // The charger loop is stalled: the handler withdraws the request, and answers.
    let mut unit = Unit::new(|_| {});
    let wait = unit.ask("PUT", SETTINGS, on).unwrap();
    unit.rig.h.jump(2_999);
    assert_eq!(unit.answer(&wait, Resource::Settings), None);
    unit.rig.h.jump(1);
    let ex = unit.answer(&wait, Resource::Settings).expect("given up");
    assert_eq!(answered(ex), busy());
    unit.charger_turn();
    assert!(unit.writes().is_empty());
}

/// "Within a time limit": 12 s for a setting, whatever the controller does. A controller that starts
/// again and again is then said to be unknown, not busy.
#[test]
fn a_setting_is_answered_within_12_s() {
    let mut unit = Unit::new(|_| {});
    let synced = unit.view;
    let asked_at = unit.rig.now();
    let wait = unit
        .ask("PUT", SETTINGS, r#"{"cable_detection":true}"#)
        .unwrap();
    unit.write_leaves();
    let ex = loop {
        unit.view = ControllerView::of(&unit.rig.h.ch);
        if let Some(ex) = unit.answer(&wait, Resource::Settings) {
            break ex;
        }
        let second = unit.ask("PUT", SETTINGS, r#"{"vent":true}"#).unwrap_err();
        assert_eq!(answered(second), busy(), "the first can still be answered");
        unit.restarts_while_syncing();
    };
    assert_eq!(answered(ex), error(504, r#""outcome_unknown""#));
    assert_eq!(unit.rig.now(), asked_at + 12_000);
    let next = unit.ask("PUT", SETTINGS, r#"{"vent":true}"#).unwrap_err();
    assert_eq!(answered(next), state_unknown());
    drop(wait);
    let next = unit.ask("PUT", SETTINGS, r#"{"vent":true}"#).unwrap_err();
    assert_eq!(answered(next), state_unknown());
    // The slot is still taken, until the link has read the value.
    unit.view = synced;
    let next = unit.ask("PUT", SETTINGS, r#"{"vent":true}"#).unwrap_err();
    assert_eq!(answered(next), busy());
    unit.advance(10_000);
    assert_eq!(unit.put(SETTINGS, r#"{"vent":true}"#).status, 200);
    assert_eq!(unit.writes(), ["FF P 1"]);
}

// ---- the restart -----------------------------------------------------------------------------

/// Asks for the restart, and lets `$FR` go.
fn restart_sent(unit: &mut Unit) -> InstallerWait<'static> {
    let wait = unit.ask("POST", RESTART, "{}").unwrap();
    unit.charger_turn();
    assert_eq!(unit.writes(), ["FR"]);
    wait
}

#[test]
fn a_restart_is_answered_when_the_controller_starts() {
    let mut unit = Unit::new(|_| {});
    let wait = restart_sent(&mut unit);
    unit.advance(3_000);
    assert_eq!(unit.answer(&wait, Resource::Restart), None);
    // "Setting asked meanwhile".
    let setting = unit
        .ask("PUT", SETTINGS, r#"{"cable_detection":true}"#)
        .unwrap_err();
    assert_eq!(answered(setting), busy());
    unit.controller_starts();
    let ex = unit.wait_for(wait, Resource::Restart);
    assert_eq!(answered(ex), (200, "{}".into()));
    // A second one soon after.
    unit.advance(10_000);
    let ex = unit.restart();
    let code = r#""too_soon","retry_after_s":"#;
    assert_eq!(ex.status, 409);
    assert!(ex.body.contains(code), "{}", ex.body);
    assert_eq!(unit.writes(), ["FR"]);
}

/// "Restart from a fault", which is there again: the controller did restart.
#[test]
fn a_restart_whose_self_test_fails_is_answered_too() {
    let mut unit = Unit::new(|_| {});
    let now = unit.rig.h.now;
    let fault = unit.rig.h.ctl.enter_fault(now, 0x07);
    unit.rig.h.inject(&fault);
    let wait = restart_sent(&mut unit);
    unit.advance(3_000);
    let now = unit.rig.h.now;
    unit.rig.h.ctl.power_on(now);
    let start = unit.rig.h.ctl.fail_boot(now, 0x07);
    unit.rig.h.inject(&start);
    let ex = unit.wait_for(wait, Resource::Restart);
    assert_eq!(answered(ex), (200, "{}".into()));
    unit.rig.h.advance(5_000);
    let state = unit.rig.h.ch.link().snapshot().state;
    assert_eq!(state.map(|s| s.value), Some(0x07));
}

/// "No answer": 20 s from the frame, 23 s from the request at most.
#[test]
fn a_restart_that_is_not_seen_is_not_sent_again() {
    let mut unit = Unit::new(|_| {});
    let asked_at = unit.rig.now();
    let wait = restart_sent(&mut unit);
    unit.rig.h.ctl.mute = true;
    unit.advance(19_900);
    assert_eq!(unit.answer(&wait, Resource::Restart), None);
    // The link is down by then: a setting is still busy.
    unit.view = ControllerView::of(&unit.rig.h.ch);
    let setting = unit.ask("PUT", SETTINGS, r#"{"vent":true}"#).unwrap_err();
    assert_eq!(answered(setting), busy());
    let ex = unit.wait_for(wait, Resource::Restart);
    assert_eq!(answered(ex), error(504, r#""outcome_unknown""#));
    assert!(unit.rig.now() <= asked_at + 23_000);
    assert_eq!(unit.writes(), ["FR"]);
}

#[test]
fn a_restart_is_refused_for_what_is_read() {
    let code = |code: &str| error(409, &format!(r#""{code}""#));
    let mut unit = Unit::new(|_| {});
    unit.vehicle(0x03);
    assert_eq!(answered(unit.restart()), code("charge_in_progress"));
    assert!(unit.writes().is_empty());
    // "Ventilation asked".
    let mut unit = Unit::new(|_| {});
    unit.vehicle(0x04);
    assert_eq!(answered(unit.restart()), code("vehicle_connected"));
    assert!(unit.writes().is_empty());
    // The check off, and a stuck relay.
    let mut unit = Unit::new(|ctl| ctl.ge_flags = LEVEL_2 | 0x0010);
    let now = unit.rig.h.now;
    let fault = unit.rig.h.ctl.enter_fault(now, 0x08);
    unit.rig.h.inject(&fault);
    assert_eq!(answered(unit.restart()), code("stuck_relay"));
    assert!(unit.writes().is_empty());
    // Its `$GE` lost.
    let mut unit = Unit::new(|_| {});
    unit.rig.h.ctl.override_next("GE", Override::Mute);
    assert_eq!(answered(unit.restart()), state_unknown());
    assert!(unit.writes().is_empty());
}

/// "Both restarts" and "Update or factory reset meanwhile", for the two that `api` answers here; the
/// upload is in `firmware_update/tests.rs`.
#[test]
fn neither_a_restart_of_nova_nor_a_reset_comes_while_the_controller_restarts() {
    let mut unit = Unit::new(|_| {});
    let slots = unit.rig.slots;
    let nova_restart = |unit: &mut Unit| {
        let header = unit.rig.authorization();
        let req = request("POST", "/api/v1/installer/restart", "{}");
        let Ok(Call::Restart(gated)) = dispatch(&POLICY, &req) else {
            panic!("not the restart")
        };
        let now = unit.rig.now();
        api::reset::restart(&mut unit.rig.auth, gated, Some(&header), now, slots).map(drop)
    };
    let reset = |unit: &mut Unit| {
        let header = unit.rig.authorization();
        let body = format!(r#"{{"confirm":"factory-reset","current_pin":"{PIN}"}}"#);
        let req = request("POST", "/api/v1/installer/factory-reset", &body);
        let Ok(Call::FactoryReset(gated)) = dispatch(&POLICY, &req) else {
            panic!("not the reset")
        };
        let now = unit.rig.now();
        ResetFlow::begin(&mut unit.rig.auth, gated, Some(&header), now, slots)
    };
    let wait = restart_sent(&mut unit);
    // A reset whose PIN was checked before the restart of the controller gets no latch.
    let off = Command::SetMode(evse_core::charger::Mode::Off);
    assert!(slots.submit_exclusive(off, unit.rig.now()).is_none());
    unit.advance(3_000);
    assert_eq!(nova_restart(&mut unit), Err(ApiError::Busy));
    assert_eq!(reset(&mut unit).unwrap_err(), ApiError::Busy);
    assert!(!slots.is_latched());
    // Its client gone: still.
    drop(wait);
    assert_eq!(nova_restart(&mut unit), Err(ApiError::Busy));
    unit.controller_starts();
    unit.advance(1_000);
    assert!(reset(&mut unit).is_ok());
    let latched = slots.submit_exclusive(off, unit.rig.now());
    assert!(latched.is_some());
    drop(latched);
    assert_eq!(nova_restart(&mut unit), Ok(()));
    // From then on Nova is about to restart.
    let late = unit.ask("PUT", SETTINGS, r#"{"vent":true}"#).unwrap_err();
    assert_eq!(answered(late), busy());
}

/// The same for an upload: once `$FR` has left, and its client is gone.
#[test]
fn no_upload_comes_while_the_controller_restarts() {
    let mut unit = Unit::open(Pages::FIRMWARE);
    assert_eq!(unit.upload(), Ok(()));
    drop(restart_sent(&mut unit));
    assert_eq!(unit.upload(), Err(ApiError::Busy));
    unit.advance(3_000);
    assert_eq!(unit.upload(), Err(ApiError::Busy));
    unit.controller_starts();
    unit.advance(1_000);
    assert_eq!(unit.upload(), Ok(()));
}

/// A controller that starts again and again keeps the command in the link: updates wait for the time
/// of its answer, no longer.
#[test]
fn a_controller_that_never_settles_does_not_stop_the_updates() {
    let mut unit = Unit::open(Pages::FIRMWARE.with(Pages::DISPLAY));
    let display = r#"{"display_type":"monochrome"}"#;
    let synced = unit.view;
    let asked_at = unit.rig.now();
    let wait = unit.ask("PUT", DISPLAY, display).unwrap();
    unit.write_leaves();
    drop(wait);
    while unit.rig.now() < asked_at + 12_000 {
        assert_eq!(unit.upload(), Err(ApiError::Busy));
        unit.restarts_while_syncing();
    }
    unit.view = synced;
    let next = unit.ask("PUT", DISPLAY, display).unwrap_err();
    assert_eq!(answered(next), busy(), "the link still has the first");
    assert_eq!(unit.upload(), Ok(()));
    assert_eq!(unit.writes(), ["S0 0"]);
}

/// What the handler keeps across its waits: no body, no lock, no view.
#[test]
fn a_request_that_waits_is_small() {
    let words = std::mem::size_of::<InstallerWait<'_>>() / std::mem::size_of::<usize>();
    assert!(words <= 5, "{words} words");
    let view = std::mem::size_of::<ControllerView>();
    assert!(view <= 128, "{view} bytes");
    assert_eq!(
        resource_of(rapi::InstallerCommand::RestartController),
        Resource::Restart
    );
}

/// "Something else has the charger": each hold, before the request and between it and the charger
/// loop. The upload is in `firmware_update/tests.rs`.
#[test]
fn nothing_is_sent_while_something_else_has_the_charger() {
    let on = r#"{"cable_detection":true}"#;
    let off = Command::SetMode(evse_core::charger::Mode::Off);
    for hold in ["reset", "nova restart"] {
        for asked_first in [false, true] {
            let mut unit = Unit::new(|_| {});
            let slots = unit.rig.slots;
            let wait = asked_first.then(|| unit.ask("PUT", SETTINGS, on).unwrap());
            let mut latched = None;
            match hold {
                "reset" => latched = slots.submit_exclusive(off, unit.rig.now()),
                _ => slots.nova_restarts(),
            }
            let ex = match wait {
                Some(wait) => unit.wait_for(wait, Resource::Settings),
                None => unit.put(SETTINGS, on),
            };
            assert_eq!(answered(ex), busy(), "{hold}, asked first: {asked_first}");
            assert!(unit.writes().is_empty(), "{hold}");
            drop(latched);
        }
    }
}

/// The reset from the board (`m4-physical-recovery` D3) and an installer command, in both orders, and
/// an upload that comes after it. Refused, the reset does not come back once the command has ended.
#[test]
fn a_reset_from_the_board_waits_for_no_installer_command_and_lets_none_in() {
    fn begin(unit: &Unit) -> Result<BoardReset<'static>, Refusal> {
        let link = unit.rig.h.ch.link();
        let reading = Reading {
            link: link.snapshot(),
            health: link.health(),
            max_age_ms: 15_000,
            answered: 0,
        };
        let now = unit.rig.now();
        BoardReset::begin(gesture(), CLAIMED, reading, now, unit.rig.slots).map(|(flow, _)| flow)
    }
    let display = r#"{"display_type":"monochrome"}"#;
    let mut unit = Unit::open(Pages::FIRMWARE.with(Pages::DISPLAY));
    let wait = unit.ask("PUT", DISPLAY, display).expect("free");
    assert_eq!(begin(&unit).unwrap_err(), Refusal::Busy, "asked");
    let slots = unit.rig.slots;
    slots.installer_to_link(&mut unit.rig.h.ch, unit.rig.h.now);
    assert_eq!(unit.rig.h.health(), Health::Up);
    assert_eq!(begin(&unit).unwrap_err(), Refusal::Busy, "in the link");
    assert_eq!(unit.wait_for(wait, Resource::Display).status, 200);
    unit.advance(5_000);
    assert!(!unit.rig.slots.is_latched());

    let flow = begin(&unit).expect("free again");
    let refused = unit.ask("PUT", DISPLAY, display).expect_err("latched");
    assert_eq!(answered(refused), busy());
    assert_eq!(unit.upload(), Err(ApiError::Busy));
    drop(flow);
    assert_eq!(unit.upload(), Ok(()));
}
