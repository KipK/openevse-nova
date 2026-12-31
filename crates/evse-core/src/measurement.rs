//! Raw measurement hand-off types (change `m2-mqtt-client`, design D4). Pure and shared with
//! `m2-meter-input`: the MQTT task parses a payload into a [`RawReading`], the meter input
//! decides what to do with it.
//!
//! **Units and signs.** Every value is held in thousandths of its unit (`value_milli`), so a
//! parse never needs a float:
//! - [`Quantity::GridPower`]: milliwatts, positive = import from the grid, negative = export;
//! - [`Quantity::GridCurrentL1`], `L2`, `L3`: milliamperes, signed as published;
//! - [`Quantity::GridVoltage`]: millivolts, line to neutral;
//! - [`Quantity::GridPowerLimit`]: milliwatts, the dynamic limit on the total grid power;
//! - [`Quantity::BatteryPower`]: milliwatts, positive = the home battery discharges;
//! - [`Quantity::SolarPower`]: milliwatts, the solar power for the car;
//! - [`Quantity::GridOverrun`]: [`on_off_milli`], on or off;
//! - [`Quantity::VehicleSoc`], [`Quantity::VehicleChargeLimit`]: thousandths of %;
//! - [`Quantity::VehicleRange`]: thousandths of the [`RangeUnit`] chosen with the topics;
//! - [`Quantity::VehicleChargeTimeLeft`][]: milliseconds.
//!
//! Enforcing these conventions, plausibility and staleness belong to the consumer; this module
//! only carries the number and the time it was received.

/// What a topic read by Nova carries: eight measurements, the overrun signal (change
/// `m5-overrun-signal`, design D1), then four values of the car (change `m3-vehicle-data`, design
/// D1). One cell each.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Quantity {
    GridPower,
    GridCurrentL1,
    GridCurrentL2,
    GridCurrentL3,
    GridVoltage,
    GridPowerLimit,
    BatteryPower,
    SolarPower,
    /// "Limit exceeded", from whoever measures the supply. It can only lower the current.
    GridOverrun,
    VehicleSoc,
    VehicleRange,
    VehicleChargeTimeLeft,
    VehicleChargeLimit,
}

// The "configured" set is a `u16`, one bit per quantity.
const _: () = assert!(Quantity::COUNT <= u16::BITS as usize);

impl Quantity {
    /// Number of quantities.
    pub const COUNT: usize = 13;
    /// Every quantity, in [`Quantity::index`] order.
    pub const ALL: [Quantity; Quantity::COUNT] = [
        Quantity::GridPower,
        Quantity::GridCurrentL1,
        Quantity::GridCurrentL2,
        Quantity::GridCurrentL3,
        Quantity::GridVoltage,
        Quantity::GridPowerLimit,
        Quantity::BatteryPower,
        Quantity::SolarPower,
        Quantity::GridOverrun,
        Quantity::VehicleSoc,
        Quantity::VehicleRange,
        Quantity::VehicleChargeTimeLeft,
        Quantity::VehicleChargeLimit,
    ];
    /// The values of the car, in [`Quantity::index`] order. The measurements are all the others.
    pub const VEHICLE: [Quantity; 4] = [
        Quantity::VehicleSoc,
        Quantity::VehicleRange,
        Quantity::VehicleChargeTimeLeft,
        Quantity::VehicleChargeLimit,
    ];
    /// The bits of [`Quantity::VEHICLE`] in a "configured" set.
    pub const VEHICLE_BITS: u16 = 0b1111 << Quantity::VehicleSoc.index();

    /// Position in a per-quantity array.
    pub const fn index(self) -> usize {
        self as usize
    }
}

/// The unit of [`Quantity::VehicleRange`], chosen with the topics. Nova converts none.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RangeUnit {
    #[default]
    Km,
    Mi,
}

impl RangeUnit {
    /// The API spelling: `"km"` or `"mi"`.
    pub const fn as_str(self) -> &'static str {
        match self {
            RangeUnit::Km => "km",
            RangeUnit::Mi => "mi",
        }
    }

    pub fn parse(s: &str) -> Option<RangeUnit> {
        [RangeUnit::Km, RangeUnit::Mi]
            .into_iter()
            .find(|unit| unit.as_str() == s)
    }
}

/// Why a reading has no value (D4). Codes `too_long`, `not_a_number`, `out_of_range` and
/// `unavailable` on the API.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PayloadError {
    /// More than [`MAX_PAYLOAD_LEN`] bytes.
    TooLong,
    /// Outside the grammar: `unavailable`, an empty payload, JSON, an exponent, a comma, NaN.
    NotANumber,
    /// A number beyond the `i32` range once in thousandths.
    OutOfRange,
    /// A `null` in an HTTP report: the sender says that it has no value (`m3-http-inputs` D1).
    Unavailable,
}

/// How a reading was received (D4, D11). The time is the monotonic Embassy time at which the
/// PUBLISH was decoded. A `Retained` reading's time says nothing about when the value was
/// measured: a broker replays its last message at every subscription, so an hours-old value
/// gets a fresh time at each connect (R9). The two kinds are told apart by the type, so a
/// consumer cannot take a replay for a live message by computing `now - at_ms`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Received {
    /// RETAIN = 0: a message the publisher sent now.
    Live { at_ms: u64 },
    /// RETAIN = 1: a message the broker kept and replayed.
    Retained { at_ms: u64 },
}

/// The latest message of a quantity: its value or its error, and how and when it was received.
/// The fields are private: build it with [`RawReading::live`] or [`RawReading::retained`] and
/// read it through [`RawReading::value_milli`] and [`RawReading::received`] (safety review 10.2,
/// S1). 16 bytes, and `Option<RawReading>` too (A34).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RawReading {
    value_milli: i32,
    /// 0 = `value_milli` is the value; else the [`PayloadError`] (see `error_of`).
    error: u8,
    retained: bool,
    at_ms: u64,
}

// The cell holds one per quantity; a plain extra `bool` would make it 24 bytes (A34).
const _: () = assert!(
    core::mem::size_of::<Option<RawReading>>() == 16,
    "RawReading must stay 16 bytes, Option included (m2-mqtt-client A34)"
);

impl RawReading {
    /// A message with RETAIN = 0, decoded at `at_ms`.
    pub const fn live(value: Result<i32, PayloadError>, at_ms: u64) -> RawReading {
        RawReading::new(value, false, at_ms)
    }

    /// A message with RETAIN = 1, decoded at `at_ms`.
    pub const fn retained(value: Result<i32, PayloadError>, at_ms: u64) -> RawReading {
        RawReading::new(value, true, at_ms)
    }

    /// A reading for the inline tests of this crate, which may not name `live` and `retained`
    /// (`crates/api/tests/grid_readings_built_by_dispatch.rs`).
    #[cfg(test)]
    pub(crate) const fn for_test(
        value: Result<i32, PayloadError>,
        retained: bool,
        at_ms: u64,
    ) -> RawReading {
        RawReading::new(value, retained, at_ms)
    }

    const fn new(value: Result<i32, PayloadError>, retained: bool, at_ms: u64) -> RawReading {
        let (value_milli, error) = match value {
            Ok(v) => (v, 0),
            Err(PayloadError::TooLong) => (0, 1),
            Err(PayloadError::NotANumber) => (0, 2),
            Err(PayloadError::OutOfRange) => (0, 3),
            Err(PayloadError::Unavailable) => (0, 4),
        };
        RawReading {
            value_milli,
            error,
            retained,
            at_ms,
        }
    }

    /// Thousandths of the unit (see the module doc), or the reason the payload was refused.
    pub const fn value_milli(&self) -> Result<i32, PayloadError> {
        match self.error {
            0 => Ok(self.value_milli),
            1 => Err(PayloadError::TooLong),
            2 => Err(PayloadError::NotANumber),
            4 => Err(PayloadError::Unavailable),
            // Only `new` builds one, with 0 to 4: the last arm is OutOfRange.
            _ => Err(PayloadError::OutOfRange),
        }
    }

    /// The kind and the receive time. There is no accessor for the time alone.
    pub const fn received(&self) -> Received {
        if self.retained {
            Received::Retained { at_ms: self.at_ms }
        } else {
            Received::Live { at_ms: self.at_ms }
        }
    }

    /// The same reading with a receive time no lower than `floor_ms` (I5: the time of a
    /// quantity never decreases, whichever the kinds).
    #[must_use]
    pub const fn with_time_floor(mut self, floor_ms: u64) -> RawReading {
        if self.at_ms < floor_ms {
            self.at_ms = floor_ms;
        }
        self
    }
}

/// Longest payload [`parse_raw`] looks at.
pub const MAX_PAYLOAD_LEN: usize = 32;

/// Parses `[ws][+-]digits[.digits][ws]` (`ws`: ASCII space, tab, CR, LF) into thousandths, truncating extra decimals
/// toward zero. Total: any byte sequence gives a value or an error. No floating point.
pub fn parse_raw(payload: &[u8]) -> Result<i32, PayloadError> {
    if payload.len() > MAX_PAYLOAD_LEN {
        return Err(PayloadError::TooLong);
    }
    let body = trim_ascii_space(payload);
    let (negative, digits) = match body.first() {
        Some(b'-') => (true, &body[1..]),
        Some(b'+') => (false, &body[1..]),
        _ => (false, body),
    };
    let (int_part, frac_part, dotted) = match digits.iter().position(|&b| b == b'.') {
        Some(dot) => (&digits[..dot], &digits[dot + 1..], true),
        None => (digits, &digits[..0], false),
    };
    let valid = !int_part.is_empty()
        && int_part.iter().all(u8::is_ascii_digit)
        && frac_part.iter().all(u8::is_ascii_digit)
        && (!dotted || !frac_part.is_empty());
    if !valid {
        return Err(PayloadError::NotANumber);
    }
    // At most 32 digits: saturate instead of overflowing, the range check below rejects it.
    let mut magnitude: u64 = 0;
    for &d in int_part {
        magnitude = magnitude
            .saturating_mul(10)
            .saturating_add(u64::from(d - b'0'));
    }
    magnitude = magnitude.saturating_mul(1000);
    for (place, scale) in frac_part.iter().take(3).zip([100u64, 10, 1]) {
        magnitude = magnitude.saturating_add(u64::from(place - b'0') * scale);
    }
    // `i32::MIN` has one more unit of magnitude than `i32::MAX`.
    let limit = i32::MAX as u64 + u64::from(negative);
    if magnitude > limit {
        return Err(PayloadError::OutOfRange);
    }
    let signed = if negative {
        -(magnitude as i64)
    } else {
        magnitude as i64
    };
    Ok(signed as i32)
}

/// The value of [`Quantity::GridOverrun`]: the thousandths of 1 or 0.
pub const fn on_off_milli(on: bool) -> i32 {
    if on {
        1000
    } else {
        0
    }
}

/// Parses `[ws](on|true|1|off|false|0)[ws]`, any letter case, into [`on_off_milli`]. Total, like
/// [`parse_raw`]: anything else is an error, so it is not on.
pub fn parse_on_off(payload: &[u8]) -> Result<i32, PayloadError> {
    if payload.len() > MAX_PAYLOAD_LEN {
        return Err(PayloadError::TooLong);
    }
    let body = trim_ascii_space(payload);
    let is_one_of = |words: [&[u8]; 3]| words.iter().any(|word| body.eq_ignore_ascii_case(word));
    if is_one_of([b"on", b"true", b"1"]) {
        Ok(on_off_milli(true))
    } else if is_one_of([b"off", b"false", b"0"]) {
        Ok(on_off_milli(false))
    } else {
        Err(PayloadError::NotANumber)
    }
}

/// Strips ASCII whitespace (space, tab, CR, LF) at both ends: publishers and shell tools
/// append a newline or pad with tabs.
fn trim_ascii_space(mut s: &[u8]) -> &[u8] {
    while let [b' ' | b'\t' | b'\r' | b'\n', rest @ ..] = s {
        s = rest;
    }
    while let [rest @ .., b' ' | b'\t' | b'\r' | b'\n'] = s {
        s = rest;
    }
    s
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use proptest::prelude::*;
    use std::format;

    fn parse(s: &str) -> Result<i32, PayloadError> {
        parse_raw(s.as_bytes())
    }

    #[test]
    fn every_quantity_has_its_place_and_the_vehicle_bits_are_its_four() {
        for (i, quantity) in Quantity::ALL.into_iter().enumerate() {
            assert_eq!(quantity.index(), i);
        }
        let bits = |all: &[Quantity]| all.iter().fold(0u16, |b, q| b | 1 << q.index());
        assert_eq!(bits(&Quantity::VEHICLE), Quantity::VEHICLE_BITS);
        assert_eq!(bits(&Quantity::ALL[..9]), !Quantity::VEHICLE_BITS & 0x1FFF);
        // The `http_inputs` of a record are the first eight, one bit each from bit 0.
        assert_eq!(Quantity::GridPower.index(), 0);
        assert_eq!(Quantity::SolarPower.index(), 7);
        assert_eq!(Quantity::GridOverrun.index(), 8);
    }

    #[test]
    fn a_reading_is_16_bytes_and_so_is_its_option() {
        assert_eq!(core::mem::size_of::<RawReading>(), 16);
        assert_eq!(core::mem::size_of::<Option<RawReading>>(), 16);
    }

    #[test]
    fn a_reading_keeps_its_value_error_kind_and_time() {
        for v in [
            Ok(0),
            Ok(i32::MIN),
            Ok(i32::MAX),
            Err(PayloadError::TooLong),
            Err(PayloadError::NotANumber),
            Err(PayloadError::OutOfRange),
            Err(PayloadError::Unavailable),
        ] {
            let l = RawReading::live(v, 7);
            assert_eq!(
                (l.value_milli(), l.received()),
                (v, Received::Live { at_ms: 7 })
            );
            let r = RawReading::retained(v, u64::MAX);
            assert_eq!(
                (r.value_milli(), r.received()),
                (v, Received::Retained { at_ms: u64::MAX })
            );
        }
        assert_eq!(
            RawReading::live(Ok(1), 5).with_time_floor(9).received(),
            Received::Live { at_ms: 9 }
        );
        assert_eq!(
            RawReading::retained(Ok(1), 9).with_time_floor(5).received(),
            Received::Retained { at_ms: 9 }
        );
    }

    #[test]
    fn scenario_integer_current() {
        assert_eq!(parse("12"), Ok(12_000));
    }

    #[test]
    fn scenario_negative_power_with_decimals() {
        assert_eq!(parse(" -1234.5678 "), Ok(-1_234_567));
    }

    #[test]
    fn scenario_source_unavailable() {
        assert_eq!(parse("unavailable"), Err(PayloadError::NotANumber));
        assert_eq!(parse("unknown"), Err(PayloadError::NotANumber));
    }

    #[test]
    fn scenario_json_payload() {
        assert_eq!(parse(r#"{"current":12}"#), Err(PayloadError::NotANumber));
    }

    #[test]
    fn not_a_number_covers_the_rest_of_the_grammar() {
        for s in [
            "", "   ", "-", "+", ".", ".5", "5.", "1e3", "1,5", "NaN", "1 2", "--1", "+-1",
            "1.2.3", "0x10", "-.5", "1.-5", "1\t2", "\x0b1", "\u{a0}1",
        ] {
            assert_eq!(parse(s), Err(PayloadError::NotANumber), "{s:?}");
        }
        assert_eq!(parse_raw(&[0xff, 0xfe]), Err(PayloadError::NotANumber));
    }

    #[test]
    fn too_long() {
        assert_eq!(parse(&"1".repeat(33)), Err(PayloadError::TooLong));
        // The length check comes first, even for a payload that is not a number at all.
        assert_eq!(parse(&"x".repeat(33)), Err(PayloadError::TooLong));
        assert_eq!(parse(&" ".repeat(33)), Err(PayloadError::TooLong));
        assert_eq!(parse(&format!("{:0>32}", 7)), Ok(7_000));
    }

    #[test]
    fn out_of_range() {
        assert_eq!(parse("2147483.647"), Ok(i32::MAX));
        assert_eq!(parse("2147483.648"), Err(PayloadError::OutOfRange));
        assert_eq!(parse("-2147483.648"), Ok(i32::MIN));
        assert_eq!(parse("-2147483.649"), Err(PayloadError::OutOfRange));
        assert_eq!(parse(&"9".repeat(32)), Err(PayloadError::OutOfRange));
        // A syntax error wins over a range error.
        assert_eq!(
            parse(&format!("{}x", "9".repeat(20))),
            Err(PayloadError::NotANumber)
        );
    }

    #[test]
    fn signs_spaces_and_truncation() {
        assert_eq!(parse("\t1\r\n"), Ok(1_000));
        assert_eq!(parse("12\n"), Ok(12_000));
        assert_eq!(parse(" \t-3 \n"), Ok(-3_000));
        assert_eq!(parse("+5"), Ok(5_000));
        assert_eq!(parse("-0"), Ok(0));
        assert_eq!(parse("  0.0009  "), Ok(0));
        assert_eq!(parse("-0.0019"), Ok(-1));
        assert_eq!(parse("007.5"), Ok(7_500));
        assert_eq!(parse("1.99999999999999999999999"), Ok(1_999));
    }

    #[test]
    fn scenario_home_assistant_states() {
        for (payload, on) in [
            ("ON", true),
            ("off", false),
            ("True", true),
            ("0", false),
            (" 1\n", true),
            ("oN", true),
            ("\tFALSE\r\n", false),
            ("true", true),
            ("OFF", false),
            ("1", true),
            (&format!("{:<32}", "on"), true),
        ] {
            let want = if on { 1000 } else { 0 };
            assert_eq!(parse_on_off(payload.as_bytes()), Ok(want), "{payload:?}");
        }
    }

    #[test]
    fn scenario_neither_on_nor_off() {
        for payload in [
            "unavailable",
            "2",
            "1.0",
            "",
            "   ",
            r#"{"state":"ON"}"#,
            "unknown",
            "onn",
            "o n",
            "-1",
            "+1",
            "01",
            "yes",
            "\u{a0}on",
        ] {
            let got = parse_on_off(payload.as_bytes());
            assert_eq!(got, Err(PayloadError::NotANumber), "{payload:?}");
        }
        let got = parse_on_off(format!("{:<33}", "on").as_bytes());
        assert_eq!(got, Err(PayloadError::TooLong));
    }

    /// Renders `milli` with `decimals` decimals, `milli` being a multiple of the decimal's unit.
    fn render(milli: i32, decimals: u32) -> std::string::String {
        let abs = i64::from(milli).unsigned_abs();
        let sign = if milli < 0 { "-" } else { "" };
        let whole = abs / 1000;
        if decimals == 0 {
            return format!("{sign}{whole}");
        }
        let frac = abs % 1000 / 10u64.pow(3 - decimals);
        format!("{sign}{whole}.{frac:0>width$}", width = decimals as usize)
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(10_000))]

        #[test]
        fn arbitrary_bytes_never_panic(bytes in proptest::collection::vec(any::<u8>(), 0..=1024)) {
            let _ = parse_raw(&bytes);
        }

        /// The words, in any case and any place among random bytes too.
        #[test]
        fn scenario_arbitrary_bytes(
            bytes in proptest::collection::vec(any::<u8>(), 0..=1024),
            near in proptest::string::string_regex("[ \t\r\n]{0,2}[oOnNfF01tTrRuUeEaAlLsS]{0,5}[ \t\r\n]{0,2}").unwrap(),
        ) {
            for payload in [&bytes[..], near.as_bytes()] {
                let text = std::string::String::from_utf8_lossy(payload).to_lowercase();
                let want = match text.trim_matches([' ', '\t', '\r', '\n']) {
                    _ if payload.len() > 32 => Err(PayloadError::TooLong),
                    "on" | "true" | "1" => Ok(1000),
                    "off" | "false" | "0" => Ok(0),
                    _ => Err(PayloadError::NotANumber),
                };
                prop_assert_eq!(parse_on_off(payload), want);
            }
        }

        #[test]
        fn decimal_rendering_round_trips(value in any::<i32>(), decimals in 0u32..=3) {
            let unit = 10i64.pow(3 - decimals);
            // Keep only what `decimals` decimals can say, toward zero.
            let milli = (i64::from(value) / unit * unit) as i32;
            prop_assert_eq!(parse(&render(milli, decimals)), Ok(milli));
        }
    }
}
