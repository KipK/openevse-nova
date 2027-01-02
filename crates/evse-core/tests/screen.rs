//! The text of the controller's display (change `m4-controller-display`), L1: the table of the
//! design in both languages, the scenarios of `controller-display` that the module decides, and
//! what no input may break.
use core::net::Ipv4Addr;

use evse_core::board_button::Stage;
use evse_core::charger::{
    ChargeStatus, Charger, ChargerConfig, Mode, PauseCause, RfidAccess, ScheduleStatus,
    UserSettings,
};
use evse_core::constraints::{CapSource, Gate, Gates};
use evse_core::screen::{
    in_force, BadgeAddition, DisplayText, Facts, Inputs, Language, ScreenMaker, ROTATION_MS,
    SCREEN_MAX_AGE_MS, UNKNOWN_BADGE_MS,
};
use evse_core::status_led::{self, Network, Settings, StatusLed};
use proptest::prelude::*;
use rapi::link::{Screen, ScreenText};

const OFF: u8 = 0;
const GREEN: u8 = 2;
const YELLOW: u8 = 3;
const VIOLET: u8 = 5;
const TEAL: u8 = 6;
const WHITE: u8 = 7;

const fn nova(cause: PauseCause) -> ChargeStatus {
    ChargeStatus::Paused { cause }
}

fn gates(closed: &[Gate]) -> Gates {
    let mut all = Gates::NONE;
    for gate in closed {
        all.insert(*gate);
    }
    all
}

fn facts(status: ChargeStatus) -> Facts {
    Facts {
        status,
        permitted_ma: 16_000,
        ..Facts::UNKNOWN
    }
}

fn inputs(status: ChargeStatus) -> Inputs {
    Inputs {
        language: Some(Language::En),
        off_at_rest: true,
        facts: facts(status),
        state_age_ms: 0,
        boost: false,
        schedule: ScheduleStatus::default(),
        session_wh: 0,
        address: None,
        access: RfidAccess::Free,
        unknown_badge_at_ms: None,
        addition: None,
        recovery: None,
    }
}

fn charging(measured_ma: Option<i32>) -> Inputs {
    let mut i = inputs(ChargeStatus::Charging);
    i.facts.measured_ma = measured_ma;
    i
}

/// A display with its light, run as the `led` task runs them.
#[derive(Default)]
struct Rig {
    light: StatusLed,
    maker: ScreenMaker,
}

impl Rig {
    fn turn(&mut self, now_ms: u64, inputs: &Inputs) -> (Screen, [String; 2]) {
        self.woken(now_ms, inputs, false)
    }

    fn woken(&mut self, now_ms: u64, inputs: &Inputs, wake: bool) -> (Screen, [String; 2]) {
        let led = self.light.update(
            now_ms,
            &status_led::Inputs {
                wake,
                ..light(inputs)
            },
        );
        let screen = self.maker.update(now_ms, inputs, led);
        (screen, self.maker.lines().map(String::from))
    }

    fn lines(&mut self, now_ms: u64, inputs: &Inputs) -> [String; 2] {
        self.turn(now_ms, inputs).1
    }
}

fn first(inputs: &Inputs) -> String {
    let [first, _] = Rig::default().lines(0, inputs);
    first
}

fn second(inputs: &Inputs) -> String {
    let [_, second] = Rig::default().lines(0, inputs);
    second
}

fn in_french(mut inputs: Inputs) -> Inputs {
    inputs.language = Some(Language::Fr);
    inputs
}

fn assert_both(inputs: &Inputs, en: &str, fr: &str) {
    assert_eq!(first(inputs), en);
    assert_eq!(first(&in_french(*inputs)), fr);
}

fn paused(status: ChargeStatus, closed: &[Gate]) -> Inputs {
    let mut i = inputs(status);
    i.facts.closed = gates(closed);
    i
}

/// The first lines of the table of the design, as the owner read them.
#[test]
fn every_first_line_of_the_table() {
    use ChargeStatus::*;
    assert_both(&inputs(Unknown), "State unknown", "Etat inconnu");
    assert_both(
        &inputs(Disconnected),
        "Ready       16 A",
        "Libre       16 A",
    );
    assert_both(&inputs(Connected), "Plugged in  16 A", "Branchee    16 A");
    assert_both(
        &charging(Some(15_800)),
        "Charging  15.8 A",
        "En charge 15,8 A",
    );
    let mut hot = charging(Some(15_800));
    hot.facts.temperature_limited_a = Some(12);
    assert_both(&hot, "Hot: max 12 A", "Chaud: max 12 A");
    let by_gate = nova(PauseCause::Gate);
    assert_both(
        &paused(nova(PauseCause::ModeOff), &[Gate::ModeOff]),
        "Charging off",
        "Charge arretee",
    );
    assert_both(
        &paused(nova(PauseCause::UserPause), &[]),
        "Paused",
        "En pause",
    );
    assert_both(
        &paused(by_gate, &[Gate::FirmwareUpdate]),
        "Updating",
        "Mise a jour",
    );
    for gate in [
        Gate::HeartbeatUnavailable,
        Gate::UnsupportedController,
        Gate::InstallerConfigInvalid,
    ] {
        assert_both(
            &paused(by_gate, &[gate]),
            "See the web page",
            "Voir la page web",
        );
    }
    assert_both(
        &paused(by_gate, &[Gate::SessionLimit]),
        "Limit reached",
        "Limite atteinte",
    );
    assert_both(
        &paused(by_gate, &[Gate::Schedule]),
        "Scheduled later",
        "Attend l'heure",
    );
    for (binding, en, fr) in [
        (CapSource::Solar, "Waiting for sun", "Attend le soleil"),
        (CapSource::LoadShedding, "Home power high", "Delestage"),
        (CapSource::User, "Current too low", "Courant trop bas"),
        (CapSource::Cable, "Current too low", "Courant trop bas"),
    ] {
        let mut i = paused(by_gate, &[Gate::BelowMinimum]);
        i.facts.binding = binding;
        assert_both(&i, en, fr);
    }
    for cause in [PauseCause::MinOffTime, PauseCause::Resuming] {
        assert_both(
            &paused(nova(cause), &[]),
            "Starting soon",
            "Reprise bientot",
        );
    }
    // The dwell after a gate reopened.
    assert_both(&paused(by_gate, &[]), "Starting soon", "Reprise bientot");
    assert_both(&inputs(Disabled), "Disabled", "Desactivee");
}

/// Several causes hold the pause: the first of the table is shown.
#[test]
fn the_order_of_the_causes() {
    let mut all = vec![
        (Gate::ModeOff, "Charging off"),
        (Gate::FirmwareUpdate, "Updating"),
        (Gate::HeartbeatUnavailable, "See the web page"),
        (Gate::SessionLimit, "Limit reached"),
        (Gate::Schedule, "Scheduled later"),
        (Gate::BelowMinimum, "Current too low"),
    ];
    while !all.is_empty() {
        let closed: Vec<Gate> = all.iter().map(|(gate, _)| *gate).collect();
        for status in [nova(PauseCause::Gate), nova(PauseCause::Resuming)] {
            assert_eq!(first(&paused(status, &closed)), all[0].1, "{status:?}");
        }
        all.remove(0);
    }
    // The user's pause comes after mode Off, before every other gate.
    let user = nova(PauseCause::UserPause);
    assert_eq!(first(&paused(user, &[Gate::FirmwareUpdate])), "Paused");
    assert_eq!(first(&paused(user, &[Gate::ModeOff])), "Charging off");
    let off = nova(PauseCause::ModeOff);
    assert_eq!(first(&paused(off, &[])), "Charging off");
}

#[test]
fn a_goal_reached_is_a_limit_and_a_lost_meter_no_high_power() {
    let mut goal = scheduled(true, 1_500, 1_800);
    goal.schedule.goal_reached = true;
    assert_both(&goal, "Limit reached", "Limite atteinte");
    let mut home = paused(nova(PauseCause::Gate), &[Gate::BelowMinimum]);
    home.facts.binding = CapSource::LoadShedding;
    assert_both(&home, "Home power high", "Delestage");
    home.facts.meter_lost = true;
    assert_both(&home, "See the web page", "Voir la page web");
}

fn scheduled(in_slot: bool, now_minute: u16, next_minute: u32) -> Inputs {
    let mut i = paused(nova(PauseCause::Gate), &[Gate::Schedule]);
    i.facts.mode = Mode::Scheduled;
    i.schedule = ScheduleStatus {
        in_slot: Some(in_slot),
        goal_reached: false,
        now_minute: Some(now_minute),
        next_minute: Some(next_minute),
    };
    i
}

#[test]
fn every_second_line_of_the_table() {
    let mut energy = inputs(ChargeStatus::Connected);
    energy.session_wh = 12_499;
    assert_eq!(second(&energy), "Session 12.4 kWh");
    assert_eq!(second(&in_french(energy)), "Charge 12,4 kWh");
    // Monday 20:00, a slot at 22:00.
    let start = scheduled(false, 1_200, 1_320);
    assert_eq!(second(&start), "Starts 22:00");
    assert_eq!(second(&in_french(start)), "Debut 22:00");
    // Tuesday 01:00 to 06:00 the same day.
    let end = scheduled(true, 1_500, 1_800);
    assert_eq!(second(&end), "Ends 06:00");
    assert_eq!(second(&in_french(end)), "Fin 06:00");
    // Past the week.
    assert_eq!(second(&scheduled(false, 10_000, 10_085)), "Starts 00:05");
    let mut address = inputs(ChargeStatus::Disconnected);
    address.address = Some(Ipv4Addr::new(192, 168, 1, 42));
    assert_eq!(second(&address), "192.168.1.42");
    assert_eq!(second(&in_french(address)), "192.168.1.42");
    assert_eq!(second(&inputs(ChargeStatus::Disconnected)), "");
}

#[test]
fn extreme_values() {
    let mut i = inputs(ChargeStatus::Connected);
    for (ma, line) in [
        (0, "Plugged in   0 A"),
        (6_999, "Plugged in   6 A"),
        (80_000, "Plugged in  80 A"),
        // No current that a charger has: no figure.
        (80_001, "Plugged in"),
        (u32::MAX, "Plugged in"),
    ] {
        i.facts.permitted_ma = ma;
        assert_eq!(first(&i), line, "{ma}");
    }
    assert_eq!(first(&charging(Some(0))), "Charging   0.0 A");
    assert_eq!(first(&charging(Some(80_000))), "Charging  80.0 A");
    for unknown in [None, Some(-1), Some(80_001), Some(i32::MIN), Some(i32::MAX)] {
        assert_eq!(first(&charging(unknown)), "Charging", "{unknown:?}");
    }
    let mut hot = inputs(ChargeStatus::Connected);
    hot.facts.temperature_limited_a = Some(u8::MAX);
    assert_eq!(first(&hot), "Hot: max 255 A");
    assert_eq!(first(&in_french(hot)), "Chaud: max 255 A");

    let energy = |wh, fr| {
        let mut i = inputs(ChargeStatus::Connected);
        i.session_wh = wh;
        second(&if fr { in_french(i) } else { i })
    };
    assert_eq!(energy(1, false), "Session 0.0 kWh");
    assert_eq!(energy(99_999, false), "Session 99.9 kWh");
    assert_eq!(energy(100_000, false), "Session 100 kWh");
    assert_eq!(energy(9_999_999, false), "Session 9999 kWh");
    assert_eq!(energy(10_000_000, false), "");
    assert_eq!(energy(999_999, true), "Charge 999,9 kWh");
    assert_eq!(energy(u64::MAX, true), "");

    let mut address = inputs(ChargeStatus::Connected);
    address.address = Some(Ipv4Addr::BROADCAST);
    assert_eq!(second(&address), "255.255.255.255");
}

#[test]
fn scenario_measured_current_missing() {
    let mut rig = Rig::default();
    let [line, _] = rig.lines(0, &charging(Some(15_800)));
    assert_eq!(line, "Charging  15.8 A");
    // At once, however recent the figure.
    let [line, _] = rig.lines(250, &charging(None));
    assert_eq!(line, "Charging");
}

#[test]
fn scenario_state_not_known() {
    let mut rig = Rig::default();
    let mut i = charging(Some(15_800));
    i.session_wh = 5_000;
    i.address = Some(Ipv4Addr::new(10, 0, 0, 2));
    i.state_age_ms = 1_000;
    assert_eq!(rig.lines(0, &i)[0], "Charging  15.8 A");
    i.state_age_ms = 1_001;
    let (screen, lines) = rig.turn(250, &i);
    // Nothing that comes from the old state.
    assert_eq!(lines, ["State unknown", "10.0.0.2"]);
    let text = ScreenText::new(["State unknown", "10.0.0.2"], WHITE);
    assert_eq!(screen, Screen::Nova(text));
}

#[test]
fn scenario_figures_change_every_4_s_a_state_at_once() {
    let mut rig = Rig::default();
    rig.lines(0, &charging(Some(15_800)));
    for now in [250, ROTATION_MS - 1] {
        let [line, _] = rig.lines(now, &charging(Some(15_200)));
        assert_eq!(line, "Charging  15.8 A");
    }
    let [line, _] = rig.lines(ROTATION_MS, &charging(Some(15_200)));
    assert_eq!(line, "Charging  15.2 A");
    let now = ROTATION_MS + 250;
    let [line, _] = rig.lines(now, &paused(nova(PauseCause::UserPause), &[]));
    assert_eq!(line, "Paused");
    let [line, _] = rig.lines(now + 250, &charging(Some(7_000)));
    assert_eq!(line, "Charging   7.0 A");
    // Another language at once, the figure as old as before.
    let [line, _] = rig.lines(now + 500, &in_french(charging(Some(8_000))));
    assert_eq!(line, "En charge  7,0 A");
}

fn three_details() -> Inputs {
    let mut i = scheduled(false, 1_200, 1_320);
    i.session_wh = 12_400;
    i.address = Some(Ipv4Addr::new(192, 168, 1, 42));
    i
}

#[test]
fn the_details_take_turns() {
    let mut rig = Rig::default();
    let turns = [
        "Session 12.4 kWh",
        "Starts 22:00",
        "192.168.1.42",
        "Session 12.4 kWh",
    ];
    for (n, expected) in turns.iter().enumerate() {
        let start = n as u64 * ROTATION_MS;
        assert_eq!(rig.lines(start, &three_details())[1], *expected);
        let end = start + ROTATION_MS - 1;
        assert_eq!(rig.lines(end, &three_details())[1], *expected);
    }
}

#[test]
fn scenario_home_network_lost() {
    let mut rig = Rig::default();
    let mut i = inputs(ChargeStatus::Disconnected);
    i.address = Some(Ipv4Addr::new(192, 168, 1, 42));
    assert_eq!(rig.lines(0, &i)[1], "192.168.1.42");
    i.address = None;
    assert_eq!(rig.lines(250, &i)[1], "");
    i.address = Some(Ipv4Addr::new(192, 168, 4, 1));
    assert_eq!(rig.lines(500, &i)[1], "192.168.4.1");
}

#[test]
fn scenario_schedule_off_or_time_unknown() {
    let mut off = scheduled(false, 1_200, 1_320);
    off.schedule = ScheduleStatus::default();
    assert_eq!(second(&off), "");
}

/// A start or an end only where the schedule decides the next one.
#[test]
fn no_start_nor_end_that_would_not_happen() {
    let base = scheduled(false, 1_200, 1_320);
    for mode in [Mode::Normal, Mode::Solar, Mode::Off] {
        let mut i = base;
        i.facts.mode = mode;
        assert_eq!(second(&i), "", "{mode:?}");
    }
    let mut boost = base;
    boost.boost = true;
    assert_eq!(second(&boost), "");
    for status in [nova(PauseCause::UserPause), ChargeStatus::Disabled] {
        let mut i = base;
        i.facts.status = status;
        assert_eq!(second(&i), "", "{status:?}");
    }
    let mut limit = base;
    limit.facts.closed.insert(Gate::SessionLimit);
    assert_eq!(second(&limit), "");
    // This vehicle has its energy, in a slot or not; the next one has not.
    for mut goal in [base, scheduled(true, 1_500, 1_800)] {
        goal.schedule.goal_reached = true;
        assert_eq!(second(&goal), "");
        goal.facts.status = ChargeStatus::Disconnected;
        assert_ne!(second(&goal), "");
    }
    let mut stale = base;
    stale.state_age_ms = 1_001;
    assert_eq!(second(&stale), "");
    // Less than 24 h away.
    assert_eq!(second(&scheduled(false, 100, 100 + 1_439)), "Starts 01:39");
    assert_eq!(second(&scheduled(false, 100, 100 + 1_440)), "");
    assert_eq!(second(&scheduled(false, 100, 99)), "");
}

#[test]
fn scenario_nobody_there() {
    let mut rig = Rig::default();
    let mut i = inputs(ChargeStatus::Disconnected);
    i.session_wh = 12_400;
    i.address = Some(Ipv4Addr::new(192, 168, 1, 42));
    let (screen, before) = rig.turn(0, &i);
    let lit = ScreenText::new(["Ready       16 A", "Session 12.4 kWh"], GREEN);
    assert_eq!(screen, Screen::Nova(lit));
    let mut shown = before;
    for now in (250..60_000).step_by(250) {
        shown = rig.lines(now, &i);
    }
    // The default delay: the backlight goes off, the text stays, the turn stops.
    for now in (60_000..90_000).step_by(250) {
        let (screen, lines) = rig.turn(now, &i);
        assert_eq!(lines, shown, "{now}");
        let text = ScreenText::new([&shown[0], &shown[1]], OFF);
        assert_eq!(screen, Screen::Nova(text));
    }
    // A vehicle: lit again with the colour of the new state.
    i.facts.status = ChargeStatus::Connected;
    let (screen, lines) = rig.turn(90_000, &i);
    assert_eq!(
        screen,
        Screen::Nova(ScreenText::new([&lines[0], &lines[1]], YELLOW))
    );
}

#[test]
fn scenario_long_charge_and_paused_with_a_vehicle() {
    let mut rig = Rig::default();
    let i = charging(Some(16_000));
    for now in [0, 60_000, 8 * 3_600_000] {
        let text = ScreenText::new(["Charging  16.0 A", ""], TEAL);
        assert_eq!(rig.turn(now, &i).0, Screen::Nova(text), "{now}");
    }
    let end = 8 * 3_600_000 + 250;
    let i = paused(nova(PauseCause::UserPause), &[]);
    let violet = ScreenText::new(["Paused", ""], VIOLET);
    assert_eq!(rig.turn(end, &i).0, Screen::Nova(violet));
    let dark = ScreenText::new(["Paused", ""], OFF);
    assert_eq!(rig.turn(end + 60_000, &i).0, Screen::Nova(dark));
}

/// Spec "The backlight rests with the LEDs", `m4-screen-at-rest`: only the light rests, and the
/// details go on in turn.
#[test]
fn scenario_screen_that_stays_lit() {
    let mut rig = Rig::default();
    let mut i = inputs(ChargeStatus::Disconnected);
    i.off_at_rest = false;
    i.session_wh = 12_400;
    i.address = Some(Ipv4Addr::new(192, 168, 1, 42));
    let [energy, address] = ["Session 12.4 kWh", "192.168.1.42"];
    for (now, second) in [
        (0, energy),
        (4_000, address),
        (3_600_000, energy),
        (3_604_000, address),
    ] {
        let text = ScreenText::new(["Ready       16 A", second], GREEN);
        assert_eq!(rig.turn(now, &i).0, Screen::Nova(text), "{now}");
    }
    // Chosen while the light rests: dark at once, on the detail shown.
    i.off_at_rest = true;
    let text = ScreenText::new(["Ready       16 A", address], OFF);
    assert_eq!(rig.turn(3_604_250, &i).0, Screen::Nova(text));
}

/// Spec "Faults are shown by the controller": red means the controller's own text.
#[test]
fn scenario_missing_ground() {
    let mut rig = Rig::default();
    rig.turn(0, &charging(Some(16_000)));
    let fault = inputs(ChargeStatus::Fault { state: 6 });
    let (screen, lines) = rig.turn(250, &fault);
    assert_eq!((screen, lines), (Screen::Controller, Default::default()));
    // The failed self-test closes the gate without the status, and an old state may still be one.
    for age in [0, 1_001] {
        let mut i = paused(nova(PauseCause::UserPause), &[]);
        i.facts.closed.insert(Gate::ControllerFault);
        i.state_age_ms = age;
        assert_eq!(rig.turn(500, &i).0, Screen::Controller);
        let mut i = fault;
        i.state_age_ms = age;
        assert_eq!(rig.turn(750, &i).0, Screen::Controller);
    }
    // The end of the fault: written at once.
    assert_eq!(
        rig.lines(1_000, &charging(Some(9_000)))[0],
        "Charging   9.0 A"
    );
}

#[test]
fn scenario_turned_off() {
    let mut i = charging(Some(16_000));
    i.language = DisplayText::default().language();
    assert_eq!(Rig::default().turn(0, &i).0, Screen::Controller);
    assert_eq!(DisplayText::default(), DisplayText::Controller);
}

/// `m6-language-packs` D11: one value per language of the screen, and its number in the record.
#[test]
fn scenario_languages_of_the_screen() {
    use DisplayText as T;
    use Language as L;
    let choices = [
        (T::En, "en", L::En),
        (T::Fr, "fr", L::Fr),
        (T::Es, "es", L::Es),
        (T::De, "de", L::De),
        (T::Cs, "cs", L::Cs),
        (T::Nl, "nl", L::Nl),
        (T::It, "it", L::It),
        (T::Pt, "pt", L::Pt),
        (T::Hu, "hu", L::Hu),
    ];
    assert_eq!(T::from_number(0), T::Controller);
    assert_eq!(T::parse("controller"), Some(T::Controller));
    for (number, (text, name, language)) in (1u8..).zip(choices) {
        assert_eq!(
            (text.name(), text.language(), text as u8),
            (name, Some(language), number)
        );
        assert_eq!(T::parse(name), Some(text));
        assert_eq!(T::from_number(number), text);
    }
    for unknown in [10, u8::MAX] {
        assert_eq!(T::from_number(unknown), T::Controller);
    }
    for absent in ["ja", "zh", "ko", "", "DE"] {
        assert_eq!(T::parse(absent), None);
    }
}

#[test]
fn scenario_text_no_longer_made() {
    let text = Screen::Nova(ScreenText::new(["a", "b"], WHITE));
    assert_eq!(in_force(None, 0), None, "nothing is sent before the first");
    let made = Some((text, 1_000));
    assert_eq!(in_force(made, 1_000 + SCREEN_MAX_AGE_MS), Some(text));
    assert_eq!(
        in_force(made, 1_001 + SCREEN_MAX_AGE_MS),
        Some(Screen::Controller)
    );
    // The stamp is the other core's: it may be ahead of this clock.
    assert_eq!(in_force(made, 0), Some(text));
}

/// What the module keeps of the published state.
#[test]
fn the_facts_of_a_state() {
    let cfg = ChargerConfig::new(32_000);
    let state = Charger::new(cfg, UserSettings::defaults(&cfg)).state(0);
    let facts = Facts::of(&state);
    assert_eq!(facts.status, ChargeStatus::Unknown);
    assert_eq!(facts.binding, state.binding);
    assert_eq!(facts.permitted_ma, state.permitted_ma);
    assert_eq!(facts.closed, state.closed);
    assert_eq!(
        facts.controller_fault(),
        state.closed.contains(Gate::ControllerFault)
    );
    assert_eq!(facts.measured_ma, None);
    assert_eq!(facts.mode, Mode::Normal);
}

fn any_status() -> impl Strategy<Value = ChargeStatus> {
    use ChargeStatus::*;
    prop::sample::select(vec![
        Unknown,
        Disconnected,
        Connected,
        Charging,
        Disabled,
        Fault { state: 8 },
        nova(PauseCause::ModeOff),
        nova(PauseCause::UserPause),
        nova(PauseCause::Gate),
        nova(PauseCause::MinOffTime),
        nova(PauseCause::Resuming),
    ])
}

fn any_inputs() -> impl Strategy<Value = Inputs> {
    let facts = (
        any_status(),
        any::<bool>(),
        prop::collection::vec(prop::sample::select(Gate::ALL.to_vec()), 0..3),
        prop::sample::select(CapSource::ALL.to_vec()),
        any::<(u32, Option<bool>)>(),
        any::<Option<i32>>(),
        any::<Option<u8>>(),
        prop::sample::select(vec![Mode::Normal, Mode::Off, Mode::Solar, Mode::Scheduled]),
    );
    let facts = facts.prop_map(|f| Facts {
        status: f.0,
        closed: gates(&f.2),
        binding: f.3,
        meter_lost: f.1,
        permitted_ma: f.4 .0,
        vehicle: f.4 .1,
        measured_ma: f.5,
        temperature_limited_a: f.6,
        mode: f.7,
    });
    let schedule =
        any::<(Option<bool>, Option<u16>, Option<u32>, bool)>().prop_map(|s| ScheduleStatus {
            in_slot: s.0,
            goal_reached: s.3,
            now_minute: s.1,
            next_minute: s.2,
        });
    let language = prop::option::of(prop::sample::select(
        LANGUAGES.map(|(language, _)| language).to_vec(),
    ));
    (
        language,
        facts,
        prop_oneof![0..=1_000u64, any::<u64>()],
        any::<bool>(),
        schedule,
        any::<u64>(),
        any::<Option<[u8; 4]>>(),
        any::<bool>(),
        prop::sample::select(vec![
            RfidAccess::Free,
            RfidAccess::Granted,
            RfidAccess::Waiting,
            RfidAccess::ReaderError,
            RfidAccess::SettingsError,
        ]),
        prop::option::of(prop_oneof![0..=200_000u64, any::<u64>()]),
        prop::option::of(prop::sample::select(vec![
            BadgeAddition::Waiting,
            BadgeAddition::Added,
            BadgeAddition::AlreadyStored,
            BadgeAddition::NotAdded,
        ])),
        prop::option::weighted(
            0.2,
            prop::sample::select(vec![Stage::Access, Stage::Reset, Stage::Confirm]),
        ),
    )
        .prop_map(|i| Inputs {
            language: i.0,
            facts: i.1,
            state_age_ms: i.2,
            boost: i.3,
            schedule: i.4,
            session_wh: i.5,
            address: i.6.map(Ipv4Addr::from),
            off_at_rest: i.7,
            access: i.8,
            unknown_badge_at_ms: i.9,
            addition: i.10,
            recovery: i.11,
        })
}

proptest! {
    /// Spec "Texts fit the display" and "Faults are shown by the controller", over any history.
    #[test]
    fn texts_fit_and_hide_no_fault(
        turns in prop::collection::vec((0..100_000u64, any_inputs()), 1..40),
    ) {
        let mut rig = Rig::default();
        let mut now = 0;
        for (later, i) in turns {
            now += later;
            let (screen, lines) = rig.turn(now, &i);
            for line in &lines {
                prop_assert!(line.len() <= 16, "{line:?}");
                prop_assert!(line.bytes().all(|b| (b' '..=b'~').contains(&b)), "{line:?}");
            }
            let fault = i.facts.controller_fault()
                || matches!(i.facts.status, ChargeStatus::Fault { .. });
            let red = status_led::colour(i.facts.status, i.facts.controller_fault())
                == status_led::Colour::Red;
            if red || i.language.is_none() {
                prop_assert_eq!(screen, Screen::Controller);
            } else {
                prop_assert!(!fault || i.facts.status == ChargeStatus::Unknown);
                prop_assert!(matches!(screen, Screen::Nova(_)));
                if i.state_age_ms > status_led::STATE_MAX_AGE_MS {
                    let (_, code) = LANGUAGES[i.language.expect("not the controller's") as usize];
                    prop_assert_eq!(&lines[0], &word(code, "unknown"));
                }
            }
        }
    }
}

// ---- badge access (change `m4-rfid`, design D6) ----------------------------------------

/// Paused with the RFID gate closed, as the control core publishes a wait for a badge.
fn badge_wait(access: RfidAccess) -> Inputs {
    let mut i = paused(nova(PauseCause::Gate), &[Gate::Rfid]);
    i.access = access;
    i
}

fn unknown_at(at_ms: u64) -> Inputs {
    let mut i = badge_wait(RfidAccess::Waiting);
    i.unknown_badge_at_ms = Some(at_ms);
    i
}

#[test]
fn the_badge_first_lines() {
    assert_both(&badge_wait(RfidAccess::Waiting), "Tap badge", "Badge SVP");
    assert_both(&unknown_at(0), "Unknown badge", "Badge inconnu");
    for access in [RfidAccess::ReaderError, RfidAccess::SettingsError] {
        assert_both(&badge_wait(access), "RFID error", "Erreur RFID");
        // A badge refused before the failure says nothing any more.
        let mut i = unknown_at(0);
        i.access = access;
        assert_both(&i, "RFID error", "Erreur RFID");
    }
    for access in [RfidAccess::Free, RfidAccess::Granted] {
        let mut i = unknown_at(0);
        i.access = access;
        assert_eq!(first(&i), "Starting soon", "{access:?}");
    }
}

#[test]
fn the_place_of_the_badge_among_the_causes() {
    for access in [RfidAccess::Waiting, RfidAccess::ReaderError] {
        let line = first(&badge_wait(access));
        // One tap ends the wait and the limit: the badge comes first.
        for gate in [Gate::SessionLimit, Gate::Schedule, Gate::BelowMinimum] {
            let mut i = badge_wait(access);
            i.facts.closed.insert(gate);
            assert_eq!(first(&i), line, "{gate:?}");
            i.schedule.goal_reached = true;
            assert_eq!(first(&i), line, "{gate:?}");
        }
        for (gate, higher) in [
            (Gate::ModeOff, "Charging off"),
            (Gate::FirmwareUpdate, "Updating"),
            (Gate::HeartbeatUnavailable, "See the web page"),
        ] {
            let mut i = badge_wait(access);
            i.facts.closed.insert(gate);
            assert_eq!(first(&i), higher, "{gate:?}");
        }
        let mut i = badge_wait(access);
        i.facts.status = nova(PauseCause::UserPause);
        assert_eq!(first(&i), "Paused");
        let mut hot = badge_wait(access);
        hot.facts.status = ChargeStatus::Connected;
        hot.facts.temperature_limited_a = Some(12);
        assert_eq!(first(&hot), "Hot: max 12 A");
    }
}

// ---- the wait for a start (change `m5-manual-start`) -----------------------------------

/// Paused with the gate "waiting for a manual start" closed, as the control core publishes it.
fn start_wait(vehicle: Option<bool>) -> Inputs {
    let mut i = paused(nova(PauseCause::Gate), &[Gate::ManualStart]);
    i.facts.vehicle = vehicle;
    i
}

/// Without a car: a free charger.
#[test]
fn scenario_car_waiting_and_no_car() {
    // Under the boot lock the car is unknown, and it can be started.
    for vehicle in [Some(true), None] {
        assert_both(&start_wait(vehicle), "Press Start", "Attend Demarrer");
    }
    assert_both(
        &start_wait(Some(false)),
        "Ready       16 A",
        "Libre       16 A",
    );
}

#[test]
fn the_place_of_the_start_among_the_causes() {
    // Without a car, the same line as without the option.
    for (vehicle, limit, no_current) in [
        (Some(true), "Press Start", "Press Start"),
        (None, "Press Start", "Press Start"),
        (Some(false), "Limit reached", "Home power high"),
    ] {
        for (gate, line) in [
            (Gate::SessionLimit, limit),
            (Gate::BelowMinimum, no_current),
        ] {
            let mut i = start_wait(vehicle);
            i.facts.closed.insert(gate);
            i.facts.binding = CapSource::LoadShedding;
            i.facts.permitted_ma = 0;
            assert_eq!(first(&i), line, "{gate:?}");
        }
        for (gate, higher) in [
            (Gate::ModeOff, "Charging off"),
            (Gate::FirmwareUpdate, "Updating"),
            (Gate::HeartbeatUnavailable, "See the web page"),
            (Gate::UnsupportedController, "See the web page"),
            (Gate::InstallerConfigInvalid, "See the web page"),
        ] {
            let mut i = start_wait(vehicle);
            i.facts.closed.insert(gate);
            assert_eq!(first(&i), higher, "{gate:?}");
        }
        let mut i = start_wait(vehicle);
        i.facts.status = nova(PauseCause::UserPause);
        assert_eq!(first(&i), "Paused");
        let mut hot = start_wait(vehicle);
        hot.facts.status = ChargeStatus::Connected;
        hot.facts.temperature_limited_a = Some(12);
        assert_eq!(first(&hot), "Hot: max 12 A");
        // A fault gives the controller its own text.
        let mut fault = start_wait(vehicle);
        fault.facts.status = ChargeStatus::Fault { state: 0x06 };
        assert_eq!(Rig::default().turn(0, &fault).0, Screen::Controller);
    }
}

#[test]
fn scenario_started_without_room() {
    let mut i = start_wait(Some(true));
    i.facts.closed.insert(Gate::BelowMinimum);
    i.facts.binding = CapSource::LoadShedding;
    let mut rig = Rig::default();
    assert_eq!(rig.lines(0, &i)[0], "Press Start");
    i.facts.closed = gates(&[Gate::BelowMinimum]);
    assert_eq!(rig.lines(250, &i)[0], "Home power high");
    assert_eq!(first(&in_french(i)), "Delestage");
}

#[test]
fn scenario_waiting_for_two_things() {
    let mut i = scheduled(false, 1_200, 1_320);
    i.facts.closed.insert(Gate::Rfid);
    i.access = RfidAccess::Waiting;
    for (i, lines) in [
        (i, ["Tap badge", "Starts 22:00"]),
        (in_french(i), ["Badge SVP", "Debut 22:00"]),
    ] {
        let text = ScreenText::new(lines, VIOLET);
        assert_eq!(Rig::default().turn(0, &i).0, Screen::Nova(text));
    }
}

#[test]
fn scenario_reader_missing() {
    let mut rig = Rig::default();
    assert_eq!(
        rig.lines(0, &badge_wait(RfidAccess::Waiting))[0],
        "Tap badge"
    );
    let failed = badge_wait(RfidAccess::ReaderError);
    assert_eq!(rig.lines(250, &failed)[0], "RFID error");
}

#[test]
fn scenario_reader_lost_during_a_charge() {
    // The permission stands, so the access stays granted and nothing speaks of the reader.
    let mut i = charging(Some(16_000));
    i.access = RfidAccess::Granted;
    assert_eq!(first(&i), "Charging  16.0 A");
}

#[test]
fn scenario_controller_fault_during_the_badge_wait() {
    let mut rig = Rig::default();
    let mut i = unknown_at(0);
    rig.turn(0, &i);
    i.facts.status = ChargeStatus::Fault { state: 6 };
    assert_eq!(rig.turn(250, &i).0, Screen::Controller);
    let led = rig.light.update(500, &light(&i));
    assert_eq!(
        (led.colour, led.effect),
        (status_led::Colour::Red, status_led::Effect::Steady)
    );
    // The fault is higher than the refusal: it does not come back.
    let after = unknown_at(0);
    assert_eq!(rig.lines(1_000, &after)[0], "Tap badge");
}

#[test]
fn scenario_no_phone_at_the_charger() {
    let mut rig = Rig::default();
    let waiting = badge_wait(RfidAccess::Waiting);
    assert_eq!(rig.lines(0, &waiting)[0], "Tap badge");
    let mut pending = paused(nova(PauseCause::MinOffTime), &[]);
    pending.access = RfidAccess::Granted;
    assert_eq!(rig.lines(250, &pending)[0], "Starting soon");
    // The second tap cancels.
    assert_eq!(rig.lines(500, &waiting)[0], "Tap badge");
}

#[test]
fn scenario_unknown_badge_at_the_charger() {
    let mut rig = Rig::default();
    let waiting = badge_wait(RfidAccess::Waiting);
    rig.lines(0, &waiting);
    let refused = unknown_at(1_000);
    let end = 1_000 + UNKNOWN_BADGE_MS;
    for now in [1_000, end - 1] {
        assert_eq!(rig.lines(now, &refused)[0], "Unknown badge", "{now}");
    }
    assert_eq!(rig.lines(end, &refused)[0], "Tap badge");
    // Another refusal starts 5 s of its own; its stamp is the other core's, maybe ahead.
    assert_eq!(
        rig.lines(end + 250, &unknown_at(end + 500))[0],
        "Unknown badge"
    );
}

#[test]
fn an_unknown_badge_ends_early_at_a_new_tap_or_a_higher_state() {
    let waiting = badge_wait(RfidAccess::Waiting);
    // A known badge: its time is gone with it.
    let mut rig = Rig::default();
    rig.lines(0, &unknown_at(0));
    assert_eq!(rig.lines(250, &waiting)[0], "Tap badge");
    // A higher state, and after it the prompt even within the 5 s.
    let mut user = unknown_at(0);
    user.facts.status = nova(PauseCause::UserPause);
    let mut granted = unknown_at(0);
    granted.access = RfidAccess::Granted;
    let mut stale = unknown_at(0);
    stale.state_age_ms = 1_001;
    let mut reader = unknown_at(0);
    reader.access = RfidAccess::ReaderError;
    for higher in [user, granted, stale, reader] {
        let mut rig = Rig::default();
        assert_eq!(rig.lines(0, &unknown_at(0))[0], "Unknown badge");
        assert_ne!(rig.lines(250, &higher)[0], "Unknown badge");
        assert_eq!(rig.lines(500, &unknown_at(0))[0], "Tap badge");
    }
}

fn adding(mut inputs: Inputs, addition: BadgeAddition) -> Inputs {
    inputs.addition = Some(addition);
    inputs
}

/// Spec `controller-display` "The addition of a badge is followed at the charger".
#[test]
fn scenario_a_badge_added_at_the_charger() {
    let ready = inputs(ChargeStatus::Disconnected);
    for (addition, en, fr) in [
        (BadgeAddition::Waiting, "Tap new badge", "Badge a ajouter"),
        (BadgeAddition::Added, "Badge added", "Badge ajoute"),
        (
            BadgeAddition::AlreadyStored,
            "Already stored",
            "Deja enregistre",
        ),
        (
            BadgeAddition::NotAdded,
            "Badge not added",
            "Badge non ajoute",
        ),
    ] {
        // Whatever the charge does, an unknown badge just refused included.
        for i in [
            ready,
            charging(Some(16_000)),
            unknown_at(0),
            paused(nova(PauseCause::UserPause), &[Gate::ModeOff]),
        ] {
            assert_both(&adding(i, addition), en, fr);
        }
    }
    // The second line goes on, and the state is back at once.
    let mut i = ready;
    i.session_wh = 12_400;
    let mut rig = Rig::default();
    let lines = rig.lines(0, &adding(i, BadgeAddition::Waiting));
    assert_eq!(lines, ["Tap new badge", "Session 12.4 kWh"]);
    assert_eq!(rig.lines(250, &i)[0], "Ready       16 A");
}

/// It hides neither a fault nor that the state is unknown.
#[test]
fn an_addition_hides_no_fault() {
    let fault = inputs(ChargeStatus::Fault { state: 6 });
    let i = adding(fault, BadgeAddition::Waiting);
    assert_eq!(Rig::default().turn(0, &i).0, Screen::Controller);
    let mut old = adding(charging(None), BadgeAddition::Waiting);
    old.state_age_ms = 1_001;
    assert_eq!(first(&old), "State unknown");
}

/// Spec "The backlight rests with the LEDs".
#[test]
fn scenario_a_badge_added_at_night() {
    let mut rig = Rig::default();
    let i = inputs(ChargeStatus::Disconnected);
    let ready = "Ready       16 A";
    rig.turn(0, &i);
    let dark = Screen::Nova(ScreenText::new([ready, ""], OFF));
    assert_eq!(rig.turn(100_000, &i).0, dark);
    // Lit for the whole wait and its end, longer than the delay of the LEDs.
    let waiting = adding(i, BadgeAddition::Waiting);
    for now in [100_250, 170_000] {
        let text = ScreenText::new(["Tap new badge", ""], GREEN);
        assert_eq!(rig.turn(now, &waiting).0, Screen::Nova(text), "{now}");
    }
    let added = ScreenText::new(["Badge added", ""], GREEN);
    let i_added = adding(i, BadgeAddition::Added);
    assert_eq!(rig.turn(170_250, &i_added).0, Screen::Nova(added));
    assert_eq!(rig.turn(175_250, &i).0, dark);
}

// ---- recovery prompts (change `m4-physical-recovery`, design D4) -----------------------

fn holding(mut inputs: Inputs, stage: Stage) -> Inputs {
    inputs.recovery = Some(stage);
    inputs
}

/// Spec `controller-display` "Choosing recovery".
#[test]
fn scenario_choosing_recovery() {
    let mut i = inputs(ChargeStatus::Disconnected);
    i.session_wh = 12_400;
    let ready = "Ready       16 A";
    let mut rig = Rig::default();
    assert_eq!(rig.lines(0, &i), [ready, "Session 12.4 kWh"]);
    for (now, stage, en, fr) in [
        (250, Stage::Access, "Release: Wi-Fi", "Lacher: Wi-Fi"),
        (500, Stage::Reset, "Release: reset", "Lacher: reset"),
        (750, Stage::Confirm, "Hold 3 s: erase", "3 s pour effacer"),
    ] {
        let held = holding(i, stage);
        assert_eq!(rig.lines(now, &held), [ready, en]);
        assert_eq!(second(&holding(in_french(i), stage)), fr);
    }
    assert_eq!(rig.lines(1_000, &i), [ready, "Session 12.4 kWh"]);
}

#[test]
fn a_recovery_stage_lights_the_display() {
    let mut rig = Rig::default();
    let i = inputs(ChargeStatus::Disconnected);
    let ready = "Ready       16 A";
    rig.turn(0, &i);
    let dark = Screen::Nova(ScreenText::new([ready, ""], OFF));
    assert_eq!(rig.turn(100_000, &i).0, dark);
    let held = holding(i, Stage::Access);
    let lit = ScreenText::new([ready, "Release: Wi-Fi"], GREEN);
    assert_eq!(rig.turn(100_250, &held).0, Screen::Nova(lit));
    // The end of the gesture is a change the backlight stays up for, as the LEDs do.
    let after = ScreenText::new([ready, ""], GREEN);
    assert_eq!(rig.turn(100_500, &i).0, Screen::Nova(after));
    assert_eq!(rig.turn(160_500, &i).0, dark);
}

/// A fault and the controller's own text keep the display; a badge keeps the first line.
#[test]
fn a_recovery_prompt_hides_neither_a_fault_nor_a_badge() {
    let fault = holding(inputs(ChargeStatus::Fault { state: 6 }), Stage::Confirm);
    assert_eq!(Rig::default().turn(0, &fault).0, Screen::Controller);
    let mut own = holding(inputs(ChargeStatus::Disconnected), Stage::Confirm);
    own.language = None;
    assert_eq!(Rig::default().turn(0, &own).0, Screen::Controller);
    let i = holding(badge_wait(RfidAccess::Waiting), Stage::Access);
    let i = adding(i, BadgeAddition::Waiting);
    let lines = Rig::default().lines(0, &i);
    assert_eq!(lines, ["Tap new badge", "Release: Wi-Fi"]);
}

fn light(inputs: &Inputs) -> status_led::Inputs {
    status_led::Inputs {
        status: inputs.facts.status,
        controller_fault: inputs.facts.controller_fault(),
        vehicle: inputs.facts.vehicle,
        state_age_ms: inputs.state_age_ms,
        network: Network::Connected,
        settings: Settings::default(),
        wake: false,
        recovery: inputs.recovery,
    }
}

/// Spec `status-led` "Badge at night", the backlight's part.
#[test]
fn scenario_badge_at_night_lights_the_display() {
    let mut rig = Rig::default();
    let i = badge_wait(RfidAccess::Waiting);
    rig.turn(0, &i);
    let dark = ScreenText::new(["Tap badge", ""], OFF);
    assert_eq!(rig.turn(100_000, &i).0, Screen::Nova(dark));
    let lit = ScreenText::new(["Tap badge", ""], VIOLET);
    assert_eq!(rig.woken(100_250, &i, true).0, Screen::Nova(lit));
    // Held there: no further wake, the delay runs out.
    assert_eq!(rig.turn(160_250, &i).0, Screen::Nova(dark));
}

// ---- the languages (change `m6-language-packs`, design D11) ----------------------

/// With the code of their translation file.
const LANGUAGES: [(Language, &str); 9] = [
    (Language::En, "en"),
    (Language::Fr, "fr"),
    (Language::Es, "es"),
    (Language::De, "de"),
    (Language::Cs, "cs"),
    (Language::Nl, "nl"),
    (Language::It, "it"),
    (Language::Pt, "pt"),
    (Language::Hu, "hu"),
];

/// A word of the screen, as the translation file of the page has it.
fn word(code: &str, key: &str) -> String {
    let path = format!(
        "{}/../../web-ui/src/locales/{code}.json",
        env!("CARGO_MANIFEST_DIR")
    );
    let file = std::fs::read_to_string(path).expect("a translation file");
    let texts: serde_json::Value = serde_json::from_str(&file).expect("JSON");
    let text = texts[format!("lcd.{key}")].as_str().expect("a word");
    text.to_string()
}

/// An input for each state of the first line, with the figure it shows.
fn every_state() -> Vec<(&'static str, Inputs, &'static str)> {
    use ChargeStatus::*;
    let by_gate = |closed: &[Gate]| paused(nova(PauseCause::Gate), closed);
    let with_access = |access| {
        let mut i = by_gate(&[Gate::Rfid]);
        i.access = access;
        i
    };
    let with_binding = |binding| {
        let mut i = by_gate(&[Gate::BelowMinimum]);
        i.facts.binding = binding;
        i
    };
    let addition = |a| adding(inputs(Disconnected), a);
    let mut hot = charging(Some(15_800));
    hot.facts.temperature_limited_a = Some(12);
    vec![
        ("unknown", inputs(Unknown), ""),
        ("ready", inputs(Disconnected), "16 A"),
        ("pluggedIn", inputs(Connected), "16 A"),
        ("charging", charging(Some(15_800)), "15.8 A"),
        ("hot", hot, "12 A"),
        ("off", by_gate(&[Gate::ModeOff]), ""),
        ("userPause", inputs(nova(PauseCause::UserPause)), ""),
        ("updating", by_gate(&[Gate::FirmwareUpdate]), ""),
        ("seePage", by_gate(&[Gate::UnsupportedController]), ""),
        ("tapBadge", with_access(RfidAccess::Waiting), ""),
        ("unknownBadge", unknown_at(0), ""),
        ("rfidError", with_access(RfidAccess::ReaderError), ""),
        ("addBadge", addition(BadgeAddition::Waiting), ""),
        ("badgeAdded", addition(BadgeAddition::Added), ""),
        (
            "badgeAlreadyStored",
            addition(BadgeAddition::AlreadyStored),
            "",
        ),
        ("badgeNotAdded", addition(BadgeAddition::NotAdded), ""),
        ("pressStart", by_gate(&[Gate::ManualStart]), ""),
        ("limitReached", by_gate(&[Gate::SessionLimit]), ""),
        ("scheduled", by_gate(&[Gate::Schedule]), ""),
        ("waitingSun", with_binding(CapSource::Solar), ""),
        ("homePower", with_binding(CapSource::LoadShedding), ""),
        ("tooLow", with_binding(CapSource::Installer), ""),
        ("starting", by_gate(&[]), ""),
        ("disabled", inputs(Disabled), ""),
    ]
}

/// A line of the table: 16 columns at most, plain ASCII.
fn assert_fits(line: &str) {
    assert!(line.len() <= 16, "{line:?}");
    assert!(line.bytes().all(|b| (b' '..=b'~').contains(&b)), "{line:?}");
}

/// Spec "Longest texts": the words of the files, on their rows.
#[test]
fn every_state_and_label_in_every_language() {
    for (language, code) in LANGUAGES {
        let of = |mut i: Inputs| {
            i.language = Some(language);
            i
        };
        let comma = if language == Language::En { "." } else { "," };
        for (key, i, figure) in every_state() {
            let line = first(&of(i));
            assert_fits(&line);
            let label = word(code, key);
            let figure = figure.replace('.', comma);
            let expected = match key {
                _ if figure.is_empty() => label,
                "hot" => format!("{label} {figure}"),
                _ => format!("{label}{figure:>w$}", w = 16 - label.len()),
            };
            assert_eq!(line, expected, "{code} {key}");
        }
        for (stage, key) in [
            (Stage::Access, "wifi"),
            (Stage::Reset, "reset"),
            (Stage::Confirm, "confirm"),
        ] {
            let i = of(holding(inputs(ChargeStatus::Disconnected), stage));
            assert_eq!(second(&i), word(code, key), "{code}");
        }
        let mut energy = inputs(ChargeStatus::Connected);
        energy.session_wh = 12_499;
        let expected = format!("{} 12{comma}4 kWh", word(code, "energy"));
        assert_eq!(second(&of(energy)), expected);
        let start = of(scheduled(false, 1_200, 1_320));
        assert_eq!(second(&start), format!("{} 22:00", word(code, "starts")));
        let end = of(scheduled(true, 1_500, 1_800));
        assert_eq!(second(&end), format!("{} 06:00", word(code, "ends")));
    }
}

/// The widest figures beside the words of every language.
#[test]
fn extreme_values_in_every_language() {
    for (language, code) in LANGUAGES {
        let of = |mut i: Inputs| {
            i.language = Some(language);
            i
        };
        for status in [ChargeStatus::Disconnected, ChargeStatus::Connected] {
            let mut i = inputs(status);
            i.facts.permitted_ma = 80_000;
            let line = first(&of(i));
            assert_fits(&line);
            assert!(line.ends_with(" 80 A"), "{code} {line:?}");
        }
        let line = first(&of(charging(Some(80_000))));
        assert_fits(&line);
        assert!(line.ends_with(" 80,0 A") || line.ends_with(" 80.0 A"));
        // A temperature current that no charger has is left out where it does not fit.
        for a in [80, 99, 100, u8::MAX] {
            let mut i = charging(Some(16_000));
            i.facts.temperature_limited_a = Some(a);
            let line = first(&of(i));
            assert_fits(&line);
            let label = word(code, "hot");
            let full = format!("{label} {a} A");
            let expected = if full.len() <= 16 { full } else { label };
            assert_eq!(line, expected, "{code}");
        }
        for wh in [99_999, 100_000, 9_999_999, 10_000_000, u64::MAX] {
            let mut i = inputs(ChargeStatus::Connected);
            i.session_wh = wh;
            let line = second(&of(i));
            assert_fits(&line);
            // Gone only where even the whole kWh do not fit beside the word.
            let whole = format!("{} {} kWh", word(code, "energy"), wh / 1000);
            assert_eq!(line.is_empty(), whole.len() > 16, "{code} {wh}");
        }
    }
}
