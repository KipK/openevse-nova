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

/// v1 user record: `off` selects mode Off; `temporary` is (limit, set_at, until).
pub fn user_bytes(off: bool, permanent_ma: u32, temporary: Option<(u32, u64, u64)>) -> Vec<u8> {
    user_mode_bytes(u8::from(off), permanent_ma, temporary)
}

/// [`user_bytes`] with the mode as stored: 0 = Normal, 1 = Off, 2 = Solar; larger is unknown.
pub fn user_mode_bytes(mode: u8, permanent_ma: u32, temporary: Option<(u32, u64, u64)>) -> Vec<u8> {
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
    envelope(1, 1, &p)
}

pub fn installer_bytes(max_ma: u32) -> Vec<u8> {
    envelope(2, 1, &varint(u64::from(max_ma)))
}

/// v2 installer record (m2-phases-energy-meter D9): the maximum, then the phase count as one
/// byte (postcard `u8`).
pub fn installer_v2_bytes(max_ma: u32, phases: u8) -> Vec<u8> {
    let mut p = varint(u64::from(max_ma));
    p.push(phases);
    envelope(2, 2, &p)
}

/// The shedding settings of a v3 installer record, in postcard order.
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

/// v3 installer record (m2-load-shedding D8): the v2 fields, then the shedding settings.
pub fn installer_v3_bytes(max_ma: u32, phases: u8, s: &SheddingFields) -> Vec<u8> {
    envelope(2, 3, &installer_v3_payload(max_ma, phases, s))
}

fn installer_v3_payload(max_ma: u32, phases: u8, s: &SheddingFields) -> Vec<u8> {
    let mut p = varint(u64::from(max_ma));
    p.extend([phases, u8::from(s.enabled)]);
    p.extend(varint(u64::from(s.power_limit_w)));
    p.extend(varint(u64::from(s.current_limit_ma)));
    p.extend(varint(u64::from(s.refresh_delay_s)));
    p.push(s.fallback);
    p.extend(varint(u64::from(s.rise_filter_s)));
    p
}

/// The solar settings of a v4 installer record, in postcard order.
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

/// v4 installer record (m2-solar-divert D7): the v3 fields, then the solar settings.
pub fn installer_v4_bytes(
    max_ma: u32,
    phases: u8,
    s: &SheddingFields,
    solar: &SolarFields,
) -> Vec<u8> {
    let mut p = installer_v3_payload(max_ma, phases, s);
    p.extend([u8::from(solar.enabled), solar.reference]);
    p.extend(varint(u64::from(solar.accepted_w)));
    p.extend(varint(u64::from(solar.hold_s)));
    p.push(solar.battery);
    envelope(2, 4, &p)
}

/// v1 credentials record: alg 1, 10000 iterations, the given salt and hash bytes.
pub fn credentials_bytes(salt: u8, hash: u8) -> Vec<u8> {
    let mut p = vec![1u8];
    p.extend(varint(10_000));
    p.extend([salt; 16]);
    p.extend([hash; 32]);
    envelope(4, 1, &p)
}

/// System payload for the v1 schema, with no extra host names.
pub fn system_payload(mv: u32, host: &str, ssid: &str, psk: &str, sntp: &str) -> Vec<u8> {
    system_payload_with(mv, host, ssid, psk, sntp, &[])
}

/// System payload for the v1 schema with a list of extra host names (postcard: a varint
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

/// v1 provisioning record: the AP password as a postcard string.
pub fn provisioning_bytes(ap_psk: &str) -> Vec<u8> {
    envelope(5, 1, &string(ap_psk))
}

/// v1 energy record (m2-phases-energy-meter D4): three varints, then two postcard bools.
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
    envelope(6, 1, &p)
}

/// The fields of a v1 energy record, parsed without the crate's decoder; `None` when the CRC,
/// key, version or layout is wrong.
pub fn energy_value(bytes: &[u8]) -> Option<(u64, u64, u32, bool, bool)> {
    if bytes.len() < 6 {
        return None;
    }
    let (body, crc) = bytes.split_at(bytes.len() - 4);
    if crc32(body).to_le_bytes() != crc || body[0] != 6 || body[1] != 1 {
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

/// The fields of an MQTT record (m2-mqtt-client D7, D11), in postcard order. `use_retained` is
/// carried from v2 on, `limit_topic` from v3 on.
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

/// The v1 postcard fields (the stored record of build b6b6e61).
fn mqtt_v1_payload(f: &MqttFields<'_>) -> Vec<u8> {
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
    p
}

/// v1 MQTT record (what build b6b6e61 stored): the key 7 envelope around the v1 fields;
/// `use_retained` is not part of it.
pub fn mqtt_v1_bytes(f: &MqttFields<'_>) -> Vec<u8> {
    envelope(7, 1, &mqtt_v1_payload(f))
}

fn mqtt_v2_payload(f: &MqttFields<'_>) -> Vec<u8> {
    let mut p = mqtt_v1_payload(f);
    p.push(u8::from(f.use_retained));
    p
}

/// v2 MQTT record: the v1 fields, then the option's byte; `limit_topic` is not part of it.
pub fn mqtt_v2_bytes(f: &MqttFields<'_>) -> Vec<u8> {
    envelope(7, 2, &mqtt_v2_payload(f))
}

/// v3 MQTT record, what the encoder writes: the v2 fields, then the dynamic limit's topic.
pub fn mqtt_bytes(f: &MqttFields<'_>) -> Vec<u8> {
    let mut p = mqtt_v2_payload(f);
    p.extend(string(f.limit_topic));
    envelope(7, 3, &p)
}

/// v4 MQTT record (m2-solar-divert D8): the v3 fields, then the topics of battery power and solar
/// power for the car.
pub fn mqtt_v4_bytes(f: &MqttFields<'_>, battery: &str, solar: &str) -> Vec<u8> {
    let mut p = mqtt_v2_payload(f);
    for t in [f.limit_topic, battery, solar] {
        p.extend(string(t));
    }
    envelope(7, 4, &p)
}

/// The broker host (second field) of an MQTT record of any version, parsed without the crate's decoder;
/// `None` when the CRC, key or version is wrong.
pub fn mqtt_host(bytes: &[u8]) -> Option<String> {
    if bytes.len() < 6 {
        return None;
    }
    let (body, crc) = bytes.split_at(bytes.len() - 4);
    if crc32(body).to_le_bytes() != crc || body[0] != 7 || !matches!(body[1], 1..=3) {
        return None;
    }
    let p = &body[2..];
    let (&len, rest) = p.get(1..)?.split_first()?;
    let host = rest.get(..usize::from(len))?;
    String::from_utf8(host.to_vec()).ok()
}
