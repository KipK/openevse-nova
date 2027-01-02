//! What Nova writes on the two-line display of the controller (change `m4-controller-display`,
//! design D4, D7, D8 and the table "The texts"): two lines and a backlight colour from the
//! published state, the schedule, the session energy, the address and the light of the LEDs. The
//! time is given, never read; the link sends what differs.
//!
//! A recovery stage of the board button takes the second line (change `m4-physical-recovery`,
//! design D4); the LEDs do not rest during one, so the backlight is on.
//!
//! Nothing here reaches what drives the charge. Owner: the `led` task alone; only the [`Screen`]
//! and the time it was made cross to the control core, which asks [`in_force`].

use core::fmt::Write;
use core::net::Ipv4Addr;

use heapless::String;
use rapi::link::{Screen, ScreenText};

use crate::board_button::Stage;
use crate::charger::{
    ChargeStatus, ChargerState, Mode, PauseCause, RfidAccess, ScheduleStatus, MAX_CURRENT_MA,
};
use crate::constraints::{CapSource, Gate, Gates};
use crate::schedule::DAY_MINUTES;
use crate::shedding::shedder::SheddingState;
use crate::status_led::{self, Colour, STATE_MAX_AGE_MS};

/// A figure of the first line and the detail of the second change at most this often.
pub const ROTATION_MS: u64 = 4_000;
/// How long a refused unknown badge shows, and how the addition of a badge ended.
pub const UNKNOWN_BADGE_MS: u64 = 5_000;
/// A screen made longer ago than this is no longer written (D7).
pub const SCREEN_MAX_AGE_MS: u64 = 10_000;
/// Columns of the display.
const COLUMNS: usize = 16;
/// Wider than the display, so that a text too long shows in the tests instead of being cut.
type Line = String<24>;
/// A current above this one is no current of a charger: it gives no figure.
const MAX_MA: u32 = MAX_CURRENT_MA.unsigned_abs();

/// The languages of the screen, in the order of the texts of `WORDS`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Language {
    En,
    Fr,
    Es,
    De,
    Cs,
    Nl,
    It,
    Pt,
    Hu,
}

const LANGUAGES: usize = Language::Hu as usize + 1;

/// Who writes the display, as the installer chose. The number of a value is the one stored.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DisplayText {
    /// The controller's own text.
    #[default]
    Controller,
    En,
    Fr,
    Es,
    De,
    Cs,
    Nl,
    It,
    Pt,
    Hu,
}

/// In the order of the numbers. Tables and no `match`, for the same reason as [`WORDS`].
static CHOICES: [DisplayText; LANGUAGES + 1] = {
    use DisplayText::*;
    [Controller, En, Fr, Es, De, Cs, Nl, It, Pt, Hu]
};

/// The languages of [`CHOICES`] after the controller.
static SPOKEN: [Language; LANGUAGES] = {
    use Language::*;
    [En, Fr, Es, De, Cs, Nl, It, Pt, Hu]
};

impl DisplayText {
    /// Its name in the API.
    pub fn name(self) -> &'static str {
        static NAMES: [&str; LANGUAGES + 1] = [
            "controller",
            "en",
            "fr",
            "es",
            "de",
            "cs",
            "nl",
            "it",
            "pt",
            "hu",
        ];
        NAMES[self as usize]
    }

    /// The language Nova writes in; `None` with the controller's own text.
    pub fn language(self) -> Option<Language> {
        (self as usize).checked_sub(1).map(|i| SPOKEN[i])
    }

    /// The value of a stored number; the controller's own text for one of a newer image.
    pub fn from_number(number: u8) -> DisplayText {
        CHOICES
            .get(usize::from(number))
            .copied()
            .unwrap_or_default()
    }

    pub fn parse(name: &str) -> Option<DisplayText> {
        CHOICES.iter().copied().find(|text| text.name() == name)
    }
}

/// The screen for the control core to give the link at `now_ms`, from the last one made and the
/// time it was made: `None` before the first, and the controller's own text once it is too old.
/// The time may be ahead of `now_ms`: it is the other core's.
pub fn in_force(made: Option<(Screen, u64)>, now_ms: u64) -> Option<Screen> {
    made.map(|(screen, made_at_ms)| {
        if now_ms.saturating_sub(made_at_ms) > SCREEN_MAX_AGE_MS {
            Screen::Controller
        } else {
            screen
        }
    })
}

/// What the texts take from the [`ChargerState`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Facts {
    pub status: ChargeStatus,
    pub closed: Gates,
    pub binding: CapSource,
    /// Load shedding misses an input: its cap says nothing of the power of the home.
    pub meter_lost: bool,
    pub permitted_ma: u32,
    /// `None` when unknown or stale.
    pub measured_ma: Option<i32>,
    pub temperature_limited_a: Option<u8>,
    pub mode: Mode,
    /// [`ChargerState::vehicle_connected`].
    pub vehicle: Option<bool>,
}

impl Facts {
    /// Nothing published yet.
    pub const UNKNOWN: Facts = Facts {
        status: ChargeStatus::Unknown,
        closed: Gates::NONE,
        binding: CapSource::Installer,
        meter_lost: false,
        permitted_ma: 0,
        measured_ma: None,
        temperature_limited_a: None,
        mode: Mode::Normal,
        vehicle: None,
    };

    pub fn of(state: &ChargerState) -> Facts {
        Facts {
            status: state.status,
            closed: state.closed,
            binding: state.binding,
            meter_lost: matches!(state.shedding.state, SheddingState::Fallback { .. }),
            permitted_ma: state.permitted_ma,
            measured_ma: state
                .measured_current_ma
                .filter(|v| !v.stale)
                .map(|v| v.value),
            temperature_limited_a: state.temperature_limited_a,
            mode: state.settings.mode,
            vehicle: state.vehicle_connected,
        }
    }

    pub fn controller_fault(&self) -> bool {
        self.closed.contains(Gate::ControllerFault)
    }
}

/// The addition of a badge, as the person at the reader has to follow it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BadgeAddition {
    /// The reader waits for the badge to add.
    Waiting,
    Added,
    /// The badge was stored before, under whatever name.
    AlreadyStored,
    NotAdded,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Inputs {
    /// The language of the screen; `None` leaves the controller its own text.
    pub language: Option<Language>,
    /// The backlight goes off while the LEDs rest.
    pub off_at_rest: bool,
    pub facts: Facts,
    /// Age of the published state that `facts`, `boost` and `schedule` come from.
    pub state_age_ms: u64,
    /// A Boost runs.
    pub boost: bool,
    pub schedule: ScheduleStatus,
    /// The meter's session energy.
    pub session_wh: u64,
    /// Where the web page is: the home network's address, else the access point's.
    pub address: Option<Ipv4Addr>,
    /// `Charger::rfid_access`, of the same publish as `facts`.
    pub access: RfidAccess,
    /// When the reader last refused an unknown badge; `None` once a known one was presented.
    pub unknown_badge_at_ms: Option<u64>,
    /// The addition of a badge that waits, or just ended.
    pub addition: Option<BadgeAddition>,
    /// The stage of the board button: its prompt takes the second line.
    pub recovery: Option<Stage>,
}

/// The state of the first line; the table of the design.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Unknown,
    Ready,
    PluggedIn,
    Charging,
    Hot,
    Off,
    UserPause,
    Updating,
    SeePage,
    TapBadge,
    UnknownBadge,
    RfidError,
    AddBadge,
    BadgeAdded,
    BadgeAlreadyStored,
    BadgeNotAdded,
    PressStart,
    LimitReached,
    Scheduled,
    WaitingSun,
    HomePower,
    TooLow,
    Starting,
    Disabled,
}

/// The words of the screen, made by `build.rs` from the `lcd.*` keys of the translation files: one
/// text per language with a word on each line, the states in the order of [`State`], the prompts in
/// the order of [`Stage`], then the labels of the second line. No table of words and no `match` on
/// the word or the language: the ESP32 linker script keeps in RAM the tables that the compiler
/// makes of a `match`, and every word of 4, 8 or 16 bytes that is a constant of its own.
static WORDS: [&str; LANGUAGES] = include!(concat!(env!("OUT_DIR"), "/lcd_words.rs"));

/// The lines of a text of [`WORDS`] after the states.
const PROMPTS: usize = State::Disabled as usize + 1;
const ENERGY: usize = PROMPTS + Stage::Confirm as usize + 1;
const STARTS: usize = ENERGY + 1;
const ENDS: usize = STARTS + 1;

fn word(row: usize, language: Language) -> &'static str {
    WORDS[language as usize]
        .split('\n')
        .nth(row)
        .unwrap_or_default()
}

/// The decimal mark: a comma in every language but English.
fn comma(language: Language) -> char {
    if language == Language::En {
        '.'
    } else {
        ','
    }
}

/// The first line before its words: a state and its figure, A, or tenths of A while charging.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct First {
    state: State,
    figure: Option<u32>,
}

impl First {
    fn of(inputs: &Inputs, stale: bool) -> First {
        let facts = &inputs.facts;
        let permitted = Some(facts.permitted_ma)
            .filter(|ma| *ma <= MAX_MA)
            .map(|ma| ma / 1000);
        // Somebody at the charger adds a badge: ahead of any state of the charge.
        if let Some(addition) = inputs.addition.filter(|_| !stale) {
            let state = match addition {
                BadgeAddition::Waiting => State::AddBadge,
                BadgeAddition::Added => State::BadgeAdded,
                BadgeAddition::AlreadyStored => State::BadgeAlreadyStored,
                BadgeAddition::NotAdded => State::BadgeNotAdded,
            };
            return First {
                state,
                figure: None,
            };
        }
        let (state, figure) = match facts.status {
            _ if stale => (State::Unknown, None),
            ChargeStatus::Connected | ChargeStatus::Charging
                if facts.temperature_limited_a.is_some() =>
            {
                (State::Hot, facts.temperature_limited_a.map(u32::from))
            }
            ChargeStatus::Disconnected => (State::Ready, permitted),
            ChargeStatus::Connected => (State::PluggedIn, permitted),
            ChargeStatus::Charging => {
                let tenths = facts
                    .measured_ma
                    .and_then(|ma| u32::try_from(ma).ok())
                    .filter(|ma| *ma <= MAX_MA)
                    .map(|ma| ma / 100);
                (State::Charging, tenths)
            }
            ChargeStatus::Paused { cause } => match pause(cause, inputs) {
                State::Ready => (State::Ready, permitted),
                state => (state, None),
            },
            ChargeStatus::Disabled => (State::Disabled, None),
            // A fault never reaches here: it gives the controller its display.
            ChargeStatus::Unknown | ChargeStatus::Fault { .. } => (State::Unknown, None),
        };
        First { state, figure }
    }

    /// The label, with its figure ended on the last column.
    fn line(self, language: Language) -> Line {
        let label = word(self.state as usize, language);
        let comma = comma(language);
        let mut figure = Line::new();
        // Every figure is bounded: none of these can fill its line.
        let _ = match (self.state, self.figure) {
            (_, None) => Ok(()),
            (State::Charging, Some(t)) => write!(figure, "{}{comma}{} A", t / 10, t % 10),
            (_, Some(a)) => write!(figure, "{a} A"),
        };
        let mut line = Line::new();
        let _ = match self.state {
            _ if figure.is_empty() => line.write_str(label),
            State::Hot if label.len() + 1 + figure.len() > COLUMNS => line.write_str(label),
            State::Hot => write!(line, "{label} {figure}"),
            _ => {
                let width = COLUMNS.saturating_sub(label.len());
                write!(line, "{label}{:>width$}", figure.as_str())
            }
        };
        line
    }
}

/// The cause of a pause: the first of the table that holds it.
fn pause(cause: PauseCause, inputs: &Inputs) -> State {
    let facts = &inputs.facts;
    let closed = |gate| facts.closed.contains(gate);
    if closed(Gate::ModeOff) || cause == PauseCause::ModeOff {
        State::Off
    } else if cause == PauseCause::UserPause {
        State::UserPause
    } else if closed(Gate::FirmwareUpdate) {
        State::Updating
    } else if closed(Gate::HeartbeatUnavailable)
        || closed(Gate::UnsupportedController)
        || closed(Gate::InstallerConfigInvalid)
    {
        State::SeePage
    } else if inputs.access == RfidAccess::Waiting {
        // One tap ends this wait, and a reached limit too: it comes before one.
        State::TapBadge
    } else if matches!(
        inputs.access,
        RfidAccess::ReaderError | RfidAccess::SettingsError
    ) {
        State::RfidError
    } else if closed(Gate::ManualStart) && facts.vehicle != Some(false) {
        // A start ends a reached limit, and waits for the current.
        State::PressStart
    } else if closed(Gate::SessionLimit) || (closed(Gate::Schedule) && inputs.schedule.goal_reached)
    {
        State::LimitReached
    } else if closed(Gate::Schedule) {
        State::Scheduled
    } else if closed(Gate::BelowMinimum) {
        match facts.binding {
            CapSource::Solar => State::WaitingSun,
            CapSource::LoadShedding if facts.meter_lost => State::SeePage,
            CapSource::LoadShedding => State::HomePower,
            _ => State::TooLow,
        }
    } else if closed(Gate::ManualStart) {
        // Without a car, nothing else holds the charge: a free charger.
        State::Ready
    } else {
        State::Starting
    }
}

/// What the second line can give, in the order of its turns.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Detail {
    Energy,
    Change,
    Address,
}

impl Detail {
    const ALL: [Detail; 3] = [Detail::Energy, Detail::Change, Detail::Address];

    /// Its line; `None` while it is not known, or does not fit.
    fn line(self, inputs: &Inputs, language: Language) -> Option<Line> {
        let fresh = inputs.state_age_ms <= STATE_MAX_AGE_MS;
        match self {
            Detail::Energy if fresh => energy_line(inputs.session_wh, language),
            Detail::Change if fresh => change_line(inputs, language),
            Detail::Energy | Detail::Change => None,
            Detail::Address => {
                let mut line = Line::new();
                write!(line, "{}", inputs.address?).ok()?;
                Some(line)
            }
        }
    }
}

/// The session energy once above 0: tenths of kWh, whole kWh once they do not fit.
fn energy_line(wh: u64, language: Language) -> Option<Line> {
    let (label, comma) = (word(ENERGY, language), comma(language));
    if wh == 0 {
        return None;
    }
    let (kwh, tenth) = (wh / 1000, wh % 1000 / 100);
    let mut line = Line::new();
    if write!(line, "{label} {kwh}{comma}{tenth} kWh").is_err() || line.len() > COLUMNS {
        line.clear();
        write!(line, "{label} {kwh} kWh").ok()?;
    }
    (line.len() <= COLUMNS).then_some(line)
}

/// The next start or end, less than 24 h away, where the schedule decides it: in mode Scheduled,
/// with no Boost, nothing that only the user ends, and no goal that this vehicle has reached.
fn change_line(inputs: &Inputs, language: Language) -> Option<Line> {
    let facts = &inputs.facts;
    let schedule = inputs.schedule;
    let held = matches!(
        facts.status,
        ChargeStatus::Disabled
            | ChargeStatus::Paused {
                cause: PauseCause::UserPause
            }
    ) || facts.closed.contains(Gate::SessionLimit)
        || (schedule.goal_reached && facts.status != ChargeStatus::Disconnected);
    if facts.mode != Mode::Scheduled || inputs.boost || held {
        return None;
    }
    let in_slot = schedule.in_slot?;
    let next = schedule.next_minute?;
    let away = next.checked_sub(u32::from(schedule.now_minute?))?;
    if away >= u32::from(DAY_MINUTES) {
        return None;
    }
    let label = word(if in_slot { ENDS } else { STARTS }, language);
    let minute = next % u32::from(DAY_MINUTES);
    let mut line = Line::new();
    write!(line, "{label} {:02}:{:02}", minute / 60, minute % 60).ok()?;
    Some(line)
}

/// The memory that "every 4 s at most" needs.
#[derive(Clone, Debug, Default)]
pub struct ScreenMaker {
    /// The first line shown, and when it last changed.
    first: Option<(First, u64)>,
    /// The detail shown, and when its turn started.
    second: Option<(Detail, u64)>,
    lines: [Line; 2],
    /// The time of a refused badge that a higher state has ended.
    spent_refusal_ms: Option<u64>,
}

impl ScreenMaker {
    /// The two lines of the last update; empty with the controller's own text.
    pub fn lines(&self) -> [&str; 2] {
        self.lines.each_ref().map(|line| line.as_str())
    }

    /// The screen wanted at `now_ms`, a monotonic time. `led` is the output of
    /// [`status_led::StatusLed::update`] for the same state.
    #[inline(never)]
    pub fn update(&mut self, now_ms: u64, inputs: &Inputs, led: status_led::Output) -> Screen {
        let facts = &inputs.facts;
        // An old state may show a fault that is over, never hide one: the controller knows.
        let red = status_led::colour(facts.status, facts.controller_fault()) == Colour::Red;
        let Some(language) = inputs.language.filter(|_| !red) else {
            *self = ScreenMaker {
                spent_refusal_ms: inputs.unknown_badge_at_ms,
                ..ScreenMaker::default()
            };
            return Screen::Controller;
        };
        let stale = inputs.state_age_ms > STATE_MAX_AGE_MS;
        let charging = !stale && facts.status == ChargeStatus::Charging;
        // A dark display cannot be read, and the button that wakes it also pauses the charge.
        let dark = inputs.off_at_rest && led.at_rest && !charging && inputs.addition.is_none();

        let mut new = First::of(inputs, stale);
        self.refusal(now_ms, inputs.unknown_badge_at_ms, &mut new);
        let (first, since_ms) = match self.first {
            // Only one figure for another waits: a state, or a figure lost or found, does not.
            Some((old, since_ms))
                if old == new
                    || (old.state == new.state
                        && old.figure.is_some()
                        && new.figure.is_some()
                        && now_ms.saturating_sub(since_ms) < ROTATION_MS) =>
            {
                (old, since_ms)
            }
            _ => (new, now_ms),
        };
        self.first = Some((first, since_ms));
        let second = match inputs.recovery {
            Some(stage) => {
                let mut line = Line::new();
                // `build.rs` holds a prompt to 16 characters.
                let _ = line.push_str(word(PROMPTS + stage as usize, language));
                line
            }
            None => self.turn(now_ms, inputs, language, dark),
        };
        self.lines = [first.line(language), second];

        let colour = if dark { 0 } else { backlight(led.colour) };
        let [first, second] = self.lines();
        Screen::Nova(ScreenText::new([first, second], colour))
    }

    /// Puts a refused badge in place of the prompt. Any other first line ends it for good.
    fn refusal(&mut self, now_ms: u64, at_ms: Option<u64>, first: &mut First) {
        if first.state != State::TapBadge {
            self.spent_refusal_ms = at_ms;
        } else if at_ms != self.spent_refusal_ms
            && at_ms.is_some_and(|at| now_ms.saturating_sub(at) < UNKNOWN_BADGE_MS)
        {
            first.state = State::UnknownBadge;
        }
    }

    /// The second line. The turn stops while the backlight is off.
    fn turn(&mut self, now_ms: u64, inputs: &Inputs, language: Language, dark: bool) -> Line {
        if let Some((detail, since_ms)) = self.second {
            if dark || now_ms.saturating_sub(since_ms) < ROTATION_MS {
                // One that is no longer known leaves at once.
                if let Some(line) = detail.line(inputs, language) {
                    return line;
                }
            }
        }
        let after = self.second.map_or(0, |(detail, _)| detail as usize + 1);
        let next = (0..Detail::ALL.len())
            .map(|i| Detail::ALL[(after + i) % Detail::ALL.len()])
            .find_map(|detail| Some((detail, detail.line(inputs, language)?)));
        self.second = next.as_ref().map(|(detail, _)| (*detail, now_ms));
        next.map_or_else(Line::new, |(_, line)| line)
    }
}

/// The number of `$FB` for a colour of the LEDs.
const fn backlight(colour: Colour) -> u8 {
    match colour {
        Colour::Red => 1,
        Colour::Green => 2,
        Colour::Yellow => 3,
        Colour::Violet => 5,
        Colour::Teal => 6,
        Colour::White => 7,
    }
}
