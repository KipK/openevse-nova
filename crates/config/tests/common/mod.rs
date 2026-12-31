#![allow(dead_code)]
//! Test helpers: an independent CRC-32 and postcard builders, so tests can forge
//! envelopes with a valid check without using the crate's own encoder.
pub mod rig;

pub fn crc32(data: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

pub fn envelope(key: u8, version: u8, payload: &[u8]) -> Vec<u8> {
    let mut v = vec![key, version];
    v.extend_from_slice(payload);
    let crc = crc32(&v);
    v.extend_from_slice(&crc.to_le_bytes());
    v
}

/// A record of the current format.
pub fn stored(key: u8, payload: &[u8]) -> Vec<u8> {
    envelope(key, 0x80, payload)
}

/// An optional entry: its number, its length, its value.
pub fn entry(number: u8, value: &[u8]) -> Vec<u8> {
    let mut v = vec![number];
    v.extend((value.len() as u16).to_le_bytes());
    v.extend(value);
    v
}

/// What is between the version and the CRC of a record.
pub fn payload_of(record: &[u8]) -> &[u8] {
    &record[2..record.len() - 4]
}

pub fn varint(mut n: u64) -> Vec<u8> {
    let mut out = Vec::new();
    loop {
        let b = (n & 0x7f) as u8;
        n >>= 7;
        if n == 0 {
            out.push(b);
            return out;
        }
        out.push(b | 0x80);
    }
}

pub fn string(s: &str) -> Vec<u8> {
    let mut v = varint(s.len() as u64);
    v.extend_from_slice(s.as_bytes());
    v
}

pub fn golden(name: &str) -> Vec<u8> {
    let path = format!("{}/tests/golden/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

/// A user record without a session limit nor a schedule: `off` selects mode Off; `temporary` is (limit, set_at, until).
pub fn user_bytes(off: bool, permanent_ma: u32, temporary: Option<(u32, u64, u64)>) -> Vec<u8> {
    user_mode_bytes(u8::from(off), permanent_ma, temporary)
}

/// [`user_bytes`] with the mode as stored: 0 = Normal, 1 = Off, 2 = Solar, 3 = Scheduled (never
/// valid without a schedule); larger is unknown.
pub fn user_mode_bytes(mode: u8, permanent_ma: u32, temporary: Option<(u32, u64, u64)>) -> Vec<u8> {
    stored(1, &user_mode_payload(mode, permanent_ma, temporary))
}

pub fn user_mode_payload(
    mode: u8,
    permanent_ma: u32,
    temporary: Option<(u32, u64, u64)>,
) -> Vec<u8> {
    let mut p = user_payload(mode, permanent_ma, temporary);
    p.extend(limit_payload(None));
    p.extend(schedule_payload(&ScheduleFields::default()));
    p
}

fn user_payload(mode: u8, permanent_ma: u32, temporary: Option<(u32, u64, u64)>) -> Vec<u8> {
    let mut p = varint(u64::from(mode));
    p.extend(varint(u64::from(permanent_ma)));
    match temporary {
        None => p.push(0),
        Some((limit, set_at, until)) => {
            p.push(1);
            p.extend(varint(u64::from(limit)));
            p.extend(varint(set_at));
            p.extend(varint(until));
        }
    }
    p
}

/// A session limit as stored: kind (0 = time, 1 = energy), target, `from`, reached.
pub type LimitFields = (u8, u32, u32, bool);

fn limit_payload(limit: Option<LimitFields>) -> Vec<u8> {
    let mut p = vec![u8::from(limit.is_some())];
    if let Some((kind, target, from, reached)) = limit {
        p.push(kind);
        p.extend(varint(u64::from(target)));
        p.extend(varint(u64::from(from)));
        p.push(u8::from(reached));
    }
    p
}

/// A user record with a session limit (m2-session-limits D6) and no schedule.
pub fn user_limit_bytes(mode: u8, permanent_ma: u32, limit: LimitFields) -> Vec<u8> {
    user_schedule_bytes(mode, permanent_ma, Some(limit), &ScheduleFields::default())
}

/// A time zone in postcard order: the changes are month, week, weekday, minute.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ZoneFields {
    pub name: String,
    pub offset_min: i16,
    pub summer: Option<(i16, Change, Change)>,
}

pub type Change = (u8, u8, u8, u16);

impl ZoneFields {
    pub fn paris() -> ZoneFields {
        ZoneFields {
            name: "Europe/Paris".into(),
            offset_min: 60,
            summer: Some((120, (3, 5, 7, 120), (10, 5, 7, 180))),
        }
    }
}

/// A schedule in postcard order. A slot is days, start minute, end minute.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ScheduleFields {
    pub enabled: bool,
    pub slots: Vec<(u8, u16, u16)>,
    pub sun_outside: bool,
    pub goal_wh: Option<u32>,
    pub zone: Option<ZoneFields>,
}

impl ScheduleFields {
    /// On: 22:00 to 06:00 every day and 12:00 to 14:00 on Saturday and Sunday, in Paris.
    pub fn nights() -> ScheduleFields {
        ScheduleFields {
            enabled: true,
            slots: vec![(127, 1_320, 360), (96, 720, 840)],
            zone: Some(ZoneFields::paris()),
            ..ScheduleFields::default()
        }
    }

    /// The domain value; `None` when a name or a number of slots does not fit in it.
    pub fn value(&self) -> Option<evse_core::schedule::Schedule> {
        use evse_core::schedule::{Change, Schedule, Slot, Slots, Summer, Zone, ZoneName};
        let change = |c: (u8, u8, u8, u16)| Change {
            month: c.0,
            week: c.1,
            weekday: c.2,
            minute: c.3,
        };
        let slots: Vec<Slot> = self
            .slots
            .iter()
            .map(|&(days, start_minute, end_minute)| Slot {
                days,
                start_minute,
                end_minute,
            })
            .collect();
        let zone = match &self.zone {
            None => None,
            Some(z) => Some(Zone {
                name: ZoneName::new(&z.name)?,
                offset_min: z.offset_min,
                summer: z.summer.map(|(offset_min, start, end)| Summer {
                    offset_min,
                    start: change(start),
                    end: change(end),
                }),
            }),
        };
        Some(Schedule {
            enabled: self.enabled,
            slots: Slots::new(&slots)?,
            sun_outside: self.sun_outside,
            goal_wh: self.goal_wh,
            zone,
            random_start_min: 0,
        })
    }
}

/// postcard's signed integers: zigzag, then a varint.
fn signed(n: i16) -> Vec<u8> {
    let n = i64::from(n);
    let zigzag = if n < 0 { -2 * n - 1 } else { 2 * n };
    varint(zigzag as u64)
}

pub fn schedule_payload(s: &ScheduleFields) -> Vec<u8> {
    let mut p = vec![u8::from(s.enabled)];
    p.extend(varint(s.slots.len() as u64));
    for (days, start, end) in &s.slots {
        p.push(*days);
        p.extend(varint(u64::from(*start)));
        p.extend(varint(u64::from(*end)));
    }
    p.push(u8::from(s.sun_outside));
    p.push(u8::from(s.goal_wh.is_some()));
    if let Some(wh) = s.goal_wh {
        p.extend(varint(u64::from(wh)));
    }
    p.push(u8::from(s.zone.is_some()));
    if let Some(z) = &s.zone {
        p.extend(string(&z.name));
        p.extend(signed(z.offset_min));
        p.push(u8::from(z.summer.is_some()));
        if let Some((offset, start, end)) = z.summer {
            p.extend(signed(offset));
            for (month, week, weekday, minute) in [start, end] {
                p.extend([month, week, weekday]);
                p.extend(varint(u64::from(minute)));
            }
        }
    }
    p
}

/// A user record with a schedule (m2-schedule-boost D8).
pub fn user_schedule_bytes(
    mode: u8,
    permanent_ma: u32,
    limit: Option<LimitFields>,
    s: &ScheduleFields,
) -> Vec<u8> {
    let mut p = user_payload(mode, permanent_ma, None);
    p.extend(limit_payload(limit));
    p.extend(schedule_payload(s));
    stored(1, &p)
}

/// A single-phase installer record, shedding and solar never set.
pub fn installer_bytes(max_ma: u32) -> Vec<u8> {
    installer_phases_bytes(max_ma, 1)
}

pub fn installer_phases_bytes(max_ma: u32, phases: u8) -> Vec<u8> {
    installer_shedding_bytes(max_ma, phases, &SheddingFields::OFF)
}

/// The shedding settings of an installer record, in postcard order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SheddingFields {
    pub enabled: bool,
    pub power_limit_w: u32,
    pub current_limit_ma: u32,
    pub refresh_delay_s: u16,
    /// 0 = stop, 1 = min; larger is unknown.
    pub fallback: u8,
    pub rise_filter_s: u16,
}

impl SheddingFields {
    /// Never set: the delays are the defaults of `evse-core`.
    pub const OFF: SheddingFields = SheddingFields {
        enabled: false,
        power_limit_w: 0,
        current_limit_ma: 0,
        refresh_delay_s: evse_core::shedding::Settings::DISABLED.refresh_delay_s,
        fallback: 0,
        rise_filter_s: evse_core::shedding::Settings::DISABLED.rise_filter_s,
    };
    /// Lost with an unreadable record: enabled, no limit, stop.
    pub const LOST: SheddingFields = SheddingFields {
        enabled: true,
        ..SheddingFields::OFF
    };
}

impl From<evse_core::shedding::Settings> for SheddingFields {
    fn from(s: evse_core::shedding::Settings) -> SheddingFields {
        SheddingFields {
            enabled: s.enabled,
            power_limit_w: s.power_limit_w,
            current_limit_ma: s.current_limit_ma,
            refresh_delay_s: s.refresh_delay_s,
            fallback: match s.fallback {
                evse_core::shedding::Fallback::Stop => 0,
                evse_core::shedding::Fallback::Min => 1,
            },
            rise_filter_s: s.rise_filter_s,
        }
    }
}

/// An installer record with shedding settings (m2-load-shedding D8), solar never set.
pub fn installer_shedding_bytes(max_ma: u32, phases: u8, s: &SheddingFields) -> Vec<u8> {
    installer_solar_bytes(max_ma, phases, s, &SolarFields::DEFAULT)
}

fn limits_and_shedding_payload(max_ma: u32, phases: u8, s: &SheddingFields) -> Vec<u8> {
    let mut p = varint(u64::from(max_ma));
    p.extend([phases, u8::from(s.enabled)]);
    p.extend(varint(u64::from(s.power_limit_w)));
    p.extend(varint(u64::from(s.current_limit_ma)));
    p.extend(varint(u64::from(s.refresh_delay_s)));
    p.push(s.fallback);
    p.extend(varint(u64::from(s.rise_filter_s)));
    p
}

/// The solar settings of an installer record, in postcard order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SolarFields {
    pub enabled: bool,
    /// 0 = grid, 1 = solar power; larger is unknown.
    pub reference: u8,
    pub accepted_w: u32,
    pub hold_s: u16,
    /// 0 = none, 1 = battery first, 2 = car first; larger is unknown.
    pub battery: u8,
}

impl SolarFields {
    /// Never set.
    pub const DEFAULT: SolarFields = SolarFields {
        enabled: false,
        reference: 0,
        accepted_w: 0,
        hold_s: 300,
        battery: 0,
    };
}

impl From<evse_core::solar::Settings> for SolarFields {
    fn from(s: evse_core::solar::Settings) -> SolarFields {
        use evse_core::solar::{Battery, Reference};
        SolarFields {
            enabled: s.enabled,
            reference: match s.reference {
                Reference::Grid => 0,
                Reference::SolarPower => 1,
            },
            accepted_w: s.accepted_w,
            hold_s: s.hold_s,
            battery: match s.battery {
                Battery::None => 0,
                Battery::BatteryFirst => 1,
                Battery::CarFirst => 2,
            },
        }
    }
}

/// An installer record with solar settings (m2-solar-divert D7).
pub fn installer_solar_bytes(
    max_ma: u32,
    phases: u8,
    s: &SheddingFields,
    solar: &SolarFields,
) -> Vec<u8> {
    let mut p = limits_and_shedding_payload(max_ma, phases, s);
    p.extend([u8::from(solar.enabled), solar.reference]);
    p.extend(varint(u64::from(solar.accepted_w)));
    p.extend(varint(u64::from(solar.hold_s)));
    p.push(solar.battery);
    stored(2, &p)
}

/// A credentials record: alg 1, 10000 iterations, the given salt and hash bytes.
pub fn credentials_bytes(salt: u8, hash: u8) -> Vec<u8> {
    let mut p = vec![1u8];
    p.extend(varint(10_000));
    p.extend([salt; 16]);
    p.extend([hash; 32]);
    stored(4, &p)
}

/// System payload with no extra host names.
pub fn system_payload(mv: u32, host: &str, ssid: &str, psk: &str, sntp: &str) -> Vec<u8> {
    system_payload_with(mv, host, ssid, psk, sntp, &[])
}

/// System payload with a list of extra host names (postcard: a varint
/// count, then each name as a length-prefixed string).
pub fn system_payload_with(
    mv: u32,
    host: &str,
    ssid: &str,
    psk: &str,
    sntp: &str,
    extra: &[&str],
) -> Vec<u8> {
    let mut p = varint(u64::from(mv));
    for s in [host, ssid, psk, sntp] {
        p.extend(string(s));
    }
    p.extend(varint(extra.len() as u64));
    for n in extra {
        p.extend(string(n));
    }
    p
}

/// A provisioning record: the AP password as a postcard string.
pub fn provisioning_bytes(ap_psk: &str) -> Vec<u8> {
    stored(5, &string(ap_psk))
}

/// An energy record (m2-phases-energy-meter D4): three varints, then two postcard bools.
pub fn energy_bytes(
    total_mwh: u64,
    session_mwh: u64,
    session_time_s: u32,
    session_open: bool,
    importable: bool,
) -> Vec<u8> {
    let mut p = varint(total_mwh);
    p.extend(varint(session_mwh));
    p.extend(varint(u64::from(session_time_s)));
    p.push(u8::from(session_open));
    p.push(u8::from(importable));
    stored(6, &p)
}

/// The fields of an energy record without entries, parsed without the crate's decoder; `None` when the CRC,
/// key, version or layout is wrong.
pub fn energy_value(bytes: &[u8]) -> Option<(u64, u64, u32, bool, bool)> {
    if bytes.len() < 6 {
        return None;
    }
    let (body, crc) = bytes.split_at(bytes.len() - 4);
    if crc32(body).to_le_bytes() != crc || body[0] != 6 || body[1] != 0x80 {
        return None;
    }
    let mut p = &body[2..];
    let mut take = || -> Option<u64> {
        let mut v: u64 = 0;
        for shift in (0..64).step_by(7) {
            let (&byte, rest) = p.split_first()?;
            p = rest;
            v |= u64::from(byte & 0x7f).checked_shl(shift)?;
            if byte & 0x80 == 0 {
                return Some(v);
            }
        }
        None
    };
    let total = take()?;
    let session = take()?;
    let time = u32::try_from(take()?).ok()?;
    let flag = |b: u8| match b {
        0 => Some(false),
        1 => Some(true),
        _ => None,
    };
    match p {
        [open, importable] => Some((total, session, time, flag(*open)?, flag(*importable)?)),
        _ => None,
    }
}

/// Core 1's counters and the D3 debounce, as `evse-core`'s `Charger` publishes them.
#[derive(Clone, Debug, Default)]
pub struct Core1 {
    pub c: evse_core::charger::EnergyCounters,
    pending_unplug: bool,
}

impl Core1 {
    /// One post-resync status reading taken at `at_ms`.
    pub fn reading(&mut self, at_ms: u64, raw: bool) {
        let c = &mut self.c;
        c.reading_at_ms = Some(at_ms);
        if raw {
            if c.presence == Some(false) {
                c.plug_ins = c.plug_ins.wrapping_add(1);
                c.at_plug_in = Some((c.energy_nj, c.charge_ms));
            }
            c.presence = Some(true);
            self.pending_unplug = false;
        } else if c.presence == Some(false) {
            self.pending_unplug = false;
        } else if !self.pending_unplug {
            self.pending_unplug = true;
        } else {
            c.presence = Some(false);
            self.pending_unplug = false;
        }
        c.settled = c.presence == Some(raw) && !self.pending_unplug;
    }

    pub fn count(&mut self, ms: u64, power_uw: u64) {
        self.c.charge_ms = self.c.charge_ms.wrapping_add(ms);
        self.c.energy_nj = self.c.energy_nj.wrapping_add(power_uw * ms);
    }
}

/// The fields of an MQTT record (m2-mqtt-client D7, D11), in postcard order, without the solar topics
/// and the options.
#[derive(Clone, Copy)]
pub struct MqttFields<'a> {
    pub enabled: bool,
    pub host: &'a str,
    pub port: u16,
    /// 0 = MQTT 5, 1 = MQTT 3.1.1; larger is an unknown variant.
    pub protocol: u8,
    pub client_id: &'a str,
    pub user: &'a str,
    pub password: &'a str,
    pub base_topic: &'a str,
    /// Grid power, current L1, L2, L3, voltage.
    pub topics: [&'a str; 5],
    pub use_retained: bool,
    /// The dynamic power limit (m2-load-shedding D9).
    pub limit_topic: &'a str,
}

impl MqttFields<'static> {
    /// A usable configuration of a Linky behind Home Assistant.
    pub const BASIC: MqttFields<'static> = MqttFields {
        enabled: true,
        host: "broker.local.lan",
        port: 1883,
        protocol: 0,
        client_id: "nova-010203",
        user: "nova",
        password: "s3cret-pass",
        base_topic: "nova/010203",
        topics: [
            "nova/meter/grid_power",
            "nova/meter/grid_current_l1",
            "nova/meter/grid_current_l2",
            "nova/meter/grid_current_l3",
            "nova/meter/grid_voltage",
        ],
        use_retained: false,
        limit_topic: "",
    };
}

/// An MQTT record with every field (m2-solar-divert D8, m3-mqtt-discovery D7): `f`, the topics of
/// battery power and solar power for the car, and the options "Home Assistant" and "accept commands".
pub fn mqtt_full_bytes(
    f: &MqttFields<'_>,
    battery: &str,
    solar: &str,
    options: [bool; 2],
) -> Vec<u8> {
    let mut p = vec![u8::from(f.enabled)];
    p.extend(string(f.host));
    p.extend(varint(u64::from(f.port)));
    p.extend(varint(u64::from(f.protocol)));
    for s in [f.client_id, f.user, f.password, f.base_topic] {
        p.extend(string(s));
    }
    for t in f.topics {
        p.extend(string(t));
    }
    p.push(u8::from(f.use_retained));
    for t in [f.limit_topic, battery, solar] {
        p.extend(string(t));
    }
    p.extend(options.map(u8::from));
    stored(7, &p)
}

/// `f` alone: no solar topic, both options off.
pub fn mqtt_bytes(f: &MqttFields<'_>) -> Vec<u8> {
    mqtt_full_bytes(f, "", "", [false; 2])
}

/// The four topics of a vehicle record in postcard order (state of charge, range, charge time left,
/// charge limit) around its unit: 0 = km, 1 = miles; larger is an unknown variant.
pub fn vehicle_payload([soc, range, time_left, limit]: [&str; 4], unit: u8) -> Vec<u8> {
    let mut p = [string(soc), string(range)].concat();
    p.push(unit);
    p.extend([string(time_left), string(limit)].concat());
    p
}

pub fn vehicle_bytes(topics: [&str; 4], unit: u8) -> Vec<u8> {
    stored(8, &vehicle_payload(topics, unit))
}

/// A limit by what the car says, as its entry of the user record holds it: kind (0 = state of
/// charge, 1 = km, 2 = miles), target, reached, set with a car connected.
pub type CarLimitFields = (u8, u32, bool, bool);

/// The entry 1 of a user record.
pub fn car_limit_entry((kind, target, reached, with_car): CarLimitFields) -> Vec<u8> {
    let mut p = vec![1, kind];
    p.extend(varint(u64::from(target)));
    p.extend([u8::from(reached), u8::from(with_car)]);
    entry(1, &p)
}

/// `record` with these bytes after its fixed part.
pub fn with_entries(record: &[u8], entries: &[u8]) -> Vec<u8> {
    stored(record[0], &[payload_of(record), entries].concat())
}

/// The MQTT or vehicle record of version 0x80 `record`, with these HTTP inputs (m3-http-inputs D3).
pub fn with_http_inputs(record: &[u8], mask: u8) -> Vec<u8> {
    envelope(record[0], 0x81, &[payload_of(record), &[mask]].concat())
}

/// The MQTT record of version 0x80 or 0x81 `record` with the overrun signal (m5-overrun-signal D6):
/// the content of 0x81, then the HTTP choice, the topic and the delay.
pub fn with_overrun(record: &[u8], http: u8, topic: &str, delay_s: u8) -> Vec<u8> {
    let mut p = payload_of(record).to_vec();
    if record[1] == 0x80 {
        p.push(0);
    }
    p.push(http);
    p.extend(string(topic));
    p.push(delay_s);
    envelope(record[0], 0x82, &p)
}

/// The broker host (second field) of an MQTT record, parsed without the crate's decoder; `None`
/// when the CRC, key or version is wrong.
pub fn mqtt_host(bytes: &[u8]) -> Option<String> {
    if bytes.len() < 6 {
        return None;
    }
    let (body, crc) = bytes.split_at(bytes.len() - 4);
    if crc32(body).to_le_bytes() != crc || body[0] != 7 || body[1] != 0x80 {
        return None;
    }
    let p = &body[2..];
    let (&len, rest) = p.get(1..)?.split_first()?;
    let host = rest.get(..usize::from(len))?;
    String::from_utf8(host.to_vec()).ok()
}

/// An RFID record (m4-rfid D5): two flags, then 16 places of 32 bytes (two lengths, 10 bytes of
/// number, 20 of name). `badges` are (place, number, name); no rule is applied.
pub fn rfid_bytes(required: bool, remote_start: bool, badges: &[(usize, &[u8], &[u8])]) -> Vec<u8> {
    let mut slots = [[0u8; 32]; 16];
    for (place, number, name) in badges {
        let slot = &mut slots[*place];
        slot[0] = number.len() as u8;
        slot[1] = name.len() as u8;
        slot[2..2 + number.len()].copy_from_slice(number);
        slot[12..12 + name.len()].copy_from_slice(name);
    }
    let mut p = vec![u8::from(required), u8::from(remote_start)];
    p.extend(slots.concat());
    stored(9, &p)
}

/// The record of `golden/rfid_80.bin`: one badge of each number size.
pub fn golden_rfid_bytes() -> Vec<u8> {
    rfid_bytes(
        true,
        true,
        &[
            (0, &[0, 0, 0x12, 0x34], b"Alice"),
            (5, &[4, 1, 2, 3, 4, 5, 6], "Zo\u{e9}".as_bytes()),
            (15, &[9, 8, 7, 6, 5, 4, 3, 2, 1, 0], b"Twenty bytes of name"),
        ],
    )
}
