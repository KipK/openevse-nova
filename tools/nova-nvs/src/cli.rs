//! Command line: `provision` and `inspect`. Secrets only through `--secrets <FILE|->`.
use std::format;
use std::io::Read;
use std::prelude::v1::*;

use config::Pages;
use evse_core::charger::{LimitValue, SessionLimit};
use evse_core::schedule::{Change, Schedule, Slot, Slots, Summer, Zone, ZoneName};

use crate::{
    ap_psk_matches, build_image, inspect_image, table, MqttSpec, RfidFixture, SheddingSpec,
    SolarSpec, Spec, SystemSpec, VehicleSpec,
};

const USAGE: &str = "usage:
  nova-nvs provision --out FILE (--size BYTES | --partition-table FILE) [options]
  nova-nvs inspect FILE [--secrets FILE|-]
options:
  --fixture l2                esp-emu's access point: SSID myssid, passphrase mypassword
  --wifi-ssid S --hostname H  system record (the passphrase is wifi_psk in --secrets)
  --sntp-server S             SNTP server of the system record: host name or IPv4 address,
                              empty disables SNTP (default pool.ntp.org)
  --installer-max-ma N        installer record (commissions the unit; needs --phases)
  --phases 1|3                phase count of the installer record
  --shedding-power-limit-w N --shedding-current-limit-ma N
  --shedding-refresh-delay-s N --shedding-fallback stop|min --shedding-rise-filter-s N
  --shedding-disabled         load shedding settings of the installer record;
                              any of them enables shedding, except with --shedding-disabled, and
                              the others keep their defaults
  --solar                     solar charging on in the installer record
  --solar-reference grid|solar_power --solar-accepted-grid-power-w N --solar-hold-s N
  --solar-battery none|battery_first|car_first
  --solar-disabled            the other solar settings; any of them turns the option on, except with
                              --solar-disabled, and the others keep their defaults (the refresh
                              delay is --shedding-refresh-delay-s)
  --user-off | --user-solar | --user-scheduled
                              user record in mode Off, Solar or Scheduled (else Normal)
  --user-limit-ma N           permanent limit of the user record
  --rfid free|required|remote the access record, with the two made-up test badges (L2 only):
                              access free, a badge needed, or also a remote start without one
  --session-limit-s N | --session-limit-wh N
                              session limit of the user record: 300 to 86400 s of charging
                              or 1000 to 200000 Wh
  --session-limit-soc-pct N | --session-limit-range-km N | --session-limit-range-mi N
                              or one of the car: 1 to 100 %, 10 to 1000 km or miles
  --session-limit-from N      the session when it was set, in its unit (default 0); for a limit of
                              the car, 1 when it was set with a car connected
  --session-limit-reached     the limit is reached
  --schedule-slot DAYS,START,END
                              a weekly slot of the user record, 6 at most: days as a sum
                              (Monday 1 to Sunday 64), local minutes of the day
  --schedule-zone NAME,OFFSET[,SUMMER,MONTH,WEEK,DAY,MINUTE,MONTH,WEEK,DAY,MINUTE]
                              its time zone, offsets in minutes; the summer offset, then when it
                              starts and ends: week 1 to 4 or 5 for the last, day 1 = Monday
  --schedule-goal-wh N --schedule-sun-outside
  --schedule-disabled         any of the others turns the schedule on, except with this one
  --aged-for-installer-ma N   store the user record again until its next store, and that of an
                              installer maximum of N mA, collect garbage (L2 tests)
  --with-energy               write a zero energy record (the sixth key of the map)
  --aged-for-energy           write a zero energy record, then store the user record again until
                              the next energy store collects garbage (L2 tests)
  --mqtt-host H               enabled MQTT record (needs --mqtt-client-id and --mqtt-base-topic)
  --mqtt-port N               broker port (default 1883)
  --mqtt-protocol 5|3.1.1     MQTT version (default 5)
  --mqtt-user U               broker user (the password is mqtt_password in --secrets -)
  --mqtt-client-id ID --mqtt-base-topic T
  --mqtt-grid-power-topic T --mqtt-grid-current-l1-topic T --mqtt-grid-current-l2-topic T
  --mqtt-grid-current-l3-topic T --mqtt-grid-voltage-topic T
  --mqtt-topic grid_power_limit=T (also battery_power=T, solar_power=T)
                              measurement topics, at most 52 bytes, empty = not subscribed
  --mqtt-use-retained         accept retained messages as marked readings (default off)
  --mqtt-home-assistant       announce the charger to Home Assistant (default off)
  --mqtt-accept-commands      act on commands received over MQTT (default off)
  --vehicle-soc-topic T --vehicle-range-topic T --vehicle-charge-time-left-topic T
  --vehicle-charge-limit-topic T
                              vehicle topics, at most 52 bytes, empty = not subscribed
  --vehicle-range-unit km|mi  unit of the values on the range topic (default km)
  --open-pages A,B            the pages that do not ask for the installer_pin of --secrets
                              (default schedule, empty = none): schedule, solar, shedding, vehicle,
                              network, mqtt, measurements, energy, firmware
  --secrets FILE|-            lines key=value, keys: ap_psk, wifi_psk, installer_pin, mqtt_password
                              (`-` reads stdin; nothing secret is accepted on the command line,
                              and mqtt_password only on stdin);
                              with inspect: ap_psk only, compared with the stored one
";

/// Largest secrets input read; three short lines are expected.
const SECRETS_MAX: u64 = 4096;

pub fn run(args: &[String], stdin: &mut dyn Read) -> Result<String, String> {
    match args.first().map(String::as_str) {
        Some("provision") => provision(&args[1..], stdin),
        Some("inspect") => inspect(&args[1..], stdin),
        _ => Err(USAGE.into()),
    }
}

/// `inspect FILE [--secrets FILE|-]`: the records, then whether the stored AP password equals
/// the `ap_psk` given (`matches`, `differs`, or `absent` without a readable record).
fn inspect(args: &[String], stdin: &mut dyn Read) -> Result<String, String> {
    let (path, secrets) = match args {
        [path] => (path, None),
        [path, flag, source] if flag == "--secrets" => (path, Some(source)),
        _ => return Err(USAGE.into()),
    };
    let image = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
    let mut lines = inspect_image(&image)?;
    if let Some(source) = secrets {
        let keys = Secrets::read(source, stdin)?;
        if keys.wifi_psk.is_some() || keys.installer_pin.is_some() {
            return Err("inspect compares ap_psk only".into());
        }
        let ap_psk = keys
            .ap_psk
            .ok_or("inspect --secrets needs an ap_psk line")?;
        let verdict = match ap_psk_matches(&image, &ap_psk)? {
            Some(true) => "matches",
            Some(false) => "differs",
            None => "absent",
        };
        lines.push(format!("ap_psk: {verdict}"));
    }
    Ok(lines.join("\n") + "\n")
}

fn provision(args: &[String], stdin: &mut dyn Read) -> Result<String, String> {
    let mut spec = Spec::default();
    let (mut out, mut size, mut table_path, mut secrets) = (None, None, None, None);
    let (mut fixture, mut ssid, mut hostname, mut sntp) = (false, None, None, None);
    let mut mqtt = MqttSpec::new("", "", "");
    let mut mqtt_flags = false;
    let (mut limit, mut from, mut reached) = (Vec::new(), None, false);
    let (mut slots, mut schedule_off) = (Vec::new(), false);
    let mut it = args.iter();
    while let Some(flag) = it.next() {
        let mut value = || it.next().cloned().ok_or(format!("{flag} needs a value"));
        mqtt_flags |= flag.starts_with("--mqtt-");
        match flag.as_str() {
            "--out" => out = Some(value()?),
            "--size" => size = Some(number(&value()?)?),
            "--partition-table" => table_path = Some(value()?),
            "--secrets" => secrets = Some(value()?),
            "--fixture" => match value()?.as_str() {
                "l2" => fixture = true,
                other => return Err(format!("unknown fixture {other:?} (l2)")),
            },
            "--wifi-ssid" => ssid = Some(value()?),
            "--hostname" => hostname = Some(value()?),
            "--sntp-server" => sntp = Some(value()?),
            "--mqtt-host" => mqtt.host = value()?,
            "--mqtt-port" => mqtt.port = number(&value()?)?,
            "--mqtt-protocol" => mqtt.protocol = value()?,
            "--mqtt-user" => mqtt.user = value()?,
            "--mqtt-client-id" => mqtt.client_id = value()?,
            "--mqtt-base-topic" => mqtt.base_topic = value()?,
            "--mqtt-grid-power-topic" => mqtt.topics[0] = value()?,
            "--mqtt-grid-current-l1-topic" => mqtt.topics[1] = value()?,
            "--mqtt-grid-current-l2-topic" => mqtt.topics[2] = value()?,
            "--mqtt-grid-current-l3-topic" => mqtt.topics[3] = value()?,
            "--mqtt-grid-voltage-topic" => mqtt.topics[4] = value()?,
            "--mqtt-topic" => {
                let v = value()?;
                let (slot, topic) = match v.split_once('=') {
                    Some(("grid_power_limit", topic)) => (5, topic),
                    Some(("battery_power", topic)) => (6, topic),
                    Some(("solar_power", topic)) => (7, topic),
                    _ => {
                        let names = "grid_power_limit|battery_power|solar_power";
                        return Err(format!("--mqtt-topic: {names}=<topic>"));
                    }
                };
                mqtt.topics[slot] = topic.into();
            }
            "--mqtt-use-retained" => mqtt.use_retained = true,
            "--mqtt-home-assistant" => mqtt.home_assistant = true,
            "--mqtt-accept-commands" => mqtt.accept_commands = true,
            "--vehicle-soc-topic" => vehicle(&mut spec).topics[0] = value()?,
            "--vehicle-range-topic" => vehicle(&mut spec).topics[1] = value()?,
            "--vehicle-charge-time-left-topic" => vehicle(&mut spec).topics[2] = value()?,
            "--vehicle-charge-limit-topic" => vehicle(&mut spec).topics[3] = value()?,
            "--vehicle-range-unit" => vehicle(&mut spec).range_unit = value()?,
            "--installer-max-ma" => spec.installer_max_ma = Some(number(&value()?)?),
            "--phases" => {
                let phases = number(&value()?)?;
                spec.installer_phases =
                    Some(u8::try_from(phases).map_err(|_| format!("--phases {phases}: 1 or 3"))?);
            }
            "--shedding-disabled" => shedding(&mut spec).enabled = false,
            "--shedding-power-limit-w" => {
                shedding(&mut spec).power_limit_w = Some(number(&value()?)?);
            }
            "--shedding-current-limit-ma" => {
                shedding(&mut spec).current_limit_ma = Some(number(&value()?)?);
            }
            "--shedding-refresh-delay-s" => {
                shedding(&mut spec).refresh_delay_s = number(&value()?)?;
            }
            "--shedding-fallback" => shedding(&mut spec).fallback = value()?,
            "--shedding-rise-filter-s" => {
                shedding(&mut spec).rise_filter_s = number(&value()?)?;
            }
            "--solar" => _ = solar(&mut spec),
            "--solar-disabled" => solar(&mut spec).enabled = false,
            "--solar-reference" => solar(&mut spec).reference = value()?,
            "--solar-accepted-grid-power-w" => {
                solar(&mut spec).accepted_grid_power_w = number(&value()?)?;
            }
            "--solar-hold-s" => solar(&mut spec).hold_s = number(&value()?)?,
            "--solar-battery" => solar(&mut spec).battery = value()?,
            "--user-limit-ma" => spec.user_limit_ma = Some(number(&value()?)?),
            "--session-limit-s" => limit.push(LimitValue::DurationS(number(&value()?)?)),
            "--session-limit-wh" => limit.push(LimitValue::EnergyWh(number(&value()?)?)),
            "--session-limit-soc-pct" => limit.push(LimitValue::SocPct(number(&value()?)?)),
            "--session-limit-range-km" => limit.push(LimitValue::RangeKm(number(&value()?)?)),
            "--session-limit-range-mi" => limit.push(LimitValue::RangeMi(number(&value()?)?)),
            "--session-limit-from" => from = Some(number(&value()?)?),
            "--session-limit-reached" => reached = true,
            "--rfid" => {
                spec.rfid = Some(match value()?.as_str() {
                    "free" => RfidFixture::Free,
                    "required" => RfidFixture::Required,
                    "remote" => RfidFixture::Remote,
                    other => {
                        return Err(format!("unknown --rfid {other:?} (free|required|remote)"))
                    }
                });
            }
            "--with-energy" => spec.with_energy = true,
            "--aged-for-energy" => spec.aged_for_energy = true,
            "--open-pages" => spec.open_pages = Some(pages(&value()?)?),
            "--user-off" => spec.user_off = true,
            "--user-solar" => spec.user_solar = true,
            "--user-scheduled" => spec.user_scheduled = true,
            "--schedule-slot" => slots.push(slot(&value()?)?),
            "--schedule-zone" => schedule(&mut spec).zone = Some(zone(&value()?)?),
            "--schedule-goal-wh" => schedule(&mut spec).goal_wh = Some(number(&value()?)?),
            "--schedule-sun-outside" => schedule(&mut spec).sun_outside = true,
            "--schedule-disabled" => schedule_off = true,
            "--aged-for-installer-ma" => spec.aged_for_installer_ma = Some(number(&value()?)?),
            other => return Err(format!("unknown argument {other:?}\n{USAGE}")),
        }
    }
    spec.session_limit = match limit[..] {
        [value] => Some(SessionLimit {
            value,
            from: from.unwrap_or(0),
            reached,
        }),
        [] if from.is_some() || reached => {
            return Err("--session-limit-from and -reached need a session limit".into())
        }
        [] => None,
        _ => return Err("give one session limit".into()),
    };
    if !slots.is_empty() || schedule_off || spec.schedule.is_some() {
        let s = schedule(&mut spec);
        s.enabled = !schedule_off;
        s.slots = Slots::new(&slots).ok_or("--schedule-slot: 6 at most")?;
    }
    let out = out.ok_or("--out is required")?;
    let mut offset = None;
    let size = match (size, table_path) {
        (Some(s), None) => s,
        (None, Some(p)) => {
            let (o, s) = table::nvs_location(&std::fs::read(&p).map_err(|e| format!("{p}: {e}"))?)?;
            offset = Some(o);
            s
        }
        _ => return Err("give exactly one of --size and --partition-table".into()),
    };

    let mut keys = Secrets::default();
    if let Some(src) = secrets {
        keys = Secrets::read(&src, stdin)?;
    }
    spec.ap_psk = keys.ap_psk;
    spec.installer_pin = keys.installer_pin;
    if !mqtt.host.is_empty() {
        mqtt.password = keys.mqtt_password.unwrap_or_default();
        spec.mqtt = Some(mqtt);
    } else if mqtt_flags || keys.mqtt_password.is_some() {
        return Err("the MQTT options and mqtt_password need --mqtt-host".into());
    }
    if fixture {
        ssid.get_or_insert("myssid".into());
        keys.wifi_psk.get_or_insert("mypassword".into());
    }
    if ssid.is_some() || keys.wifi_psk.is_some() || hostname.is_some() || sntp.is_some() {
        let mut system = SystemSpec::new(
            ssid.as_deref().ok_or(
                "--wifi-ssid is required with a Wi-Fi passphrase, a hostname or an SNTP server",
            )?,
            keys.wifi_psk.as_deref().unwrap_or(""),
        );
        if let Some(h) = hostname {
            system.hostname = h;
        }
        if let Some(s) = sntp {
            system.sntp_server = s;
        }
        spec.system = Some(system);
    }

    let image = build_image(&spec, size)?;
    std::fs::write(&out, &image).map_err(|e| format!("{out}: {e}"))?;
    let at = offset.map_or_else(|| "<nvs offset of the table>".into(), |o| format!("{o:#x}"));
    Ok(format!(
        "wrote {out} ({size} B)\nflash: espflash write-bin --chip <esp32|esp32s3> {at} {out}\n"
    ))
}

fn shedding(spec: &mut Spec) -> &mut SheddingSpec {
    spec.shedding.get_or_insert_default()
}

fn solar(spec: &mut Spec) -> &mut SolarSpec {
    spec.solar.get_or_insert_default()
}

fn vehicle(spec: &mut Spec) -> &mut VehicleSpec {
    spec.vehicle.get_or_insert_default()
}

fn schedule(spec: &mut Spec) -> &mut Schedule {
    spec.schedule.get_or_insert_default()
}

/// `A,B`, or nothing for no page.
fn pages(s: &str) -> Result<Pages, String> {
    let mut open = Pages::NONE;
    for name in s.split(',').filter(|_| !s.is_empty()) {
        let page = Pages::named(name).ok_or(format!("--open-pages {name:?}: see the usage"))?;
        open = open.with(page);
    }
    Ok(open)
}

/// `DAYS,START,END`; the values are checked with the record.
fn slot(s: &str) -> Result<Slot, String> {
    match fields(s)?[..] {
        [days, start, end] => Ok(Slot {
            days: small(days)?,
            start_minute: small(start)?,
            end_minute: small(end)?,
        }),
        _ => Err(format!("--schedule-slot {s:?}: DAYS,START,END")),
    }
}

/// `NAME,OFFSET`, then the summer offset and its two changes.
fn zone(s: &str) -> Result<Zone, String> {
    let usage = || format!("--schedule-zone {s:?}: see the usage");
    let (name, rest) = s.split_once(',').ok_or_else(usage)?;
    let name = ZoneName::new(name).ok_or("--schedule-zone: 1 to 40 printable ASCII")?;
    let change = |c: &[i32]| match *c {
        [month, week, weekday, minute] => Ok(Change {
            month: small(month)?,
            week: small(week)?,
            weekday: small(weekday)?,
            minute: small(minute)?,
        }),
        _ => Err(usage()),
    };
    let (offset, summer) = match &fields(rest)?[..] {
        [offset] => (*offset, None),
        [offset, summer, changes @ ..] if changes.len() == 8 => {
            let (start, end) = changes.split_at(4);
            let summer = Summer {
                offset_min: small(*summer)?,
                start: change(start)?,
                end: change(end)?,
            };
            (*offset, Some(summer))
        }
        _ => return Err(usage()),
    };
    Ok(Zone {
        name,
        offset_min: small(offset)?,
        summer,
    })
}

fn fields(s: &str) -> Result<Vec<i32>, String> {
    s.split(',')
        .map(|n| n.parse().map_err(|_| format!("{n:?} is not a number")))
        .collect()
}

fn small<T: TryFrom<i32>>(n: i32) -> Result<T, String> {
    T::try_from(n).map_err(|_| format!("{n} is out of range"))
}

fn number(s: &str) -> Result<u32, String> {
    s.strip_prefix("0x")
        .map_or_else(|| s.parse(), |h| u32::from_str_radix(h, 16))
        .map_err(|_| format!("{s:?} is not a number"))
}

#[derive(Default)]
struct Secrets {
    ap_psk: Option<String>,
    wifi_psk: Option<String>,
    installer_pin: Option<String>,
    mqtt_password: Option<String>,
}

impl Secrets {
    /// Errors never quote a line: it may be a secret.
    fn read(source: &str, stdin: &mut dyn Read) -> Result<Secrets, String> {
        let mut text = String::new();
        let reader: &mut dyn Read = if source == "-" {
            stdin
        } else {
            &mut std::fs::File::open(source).map_err(|e| format!("{source}: {e}"))?
        };
        reader
            .take(SECRETS_MAX)
            .read_to_string(&mut text)
            .map_err(|e| format!("reading the secrets: {e}"))?;
        let mut out = Secrets::default();
        for (n, line) in text.lines().enumerate().filter(|(_, l)| !l.is_empty()) {
            let (key, value) = line
                .split_once('=')
                .ok_or(format!("secrets line {}: expected key=value", n + 1))?;
            let slot = match key {
                "ap_psk" => &mut out.ap_psk,
                "wifi_psk" => &mut out.wifi_psk,
                "installer_pin" => &mut out.installer_pin,
                // A broker password is typed or piped, never left in a file.
                "mqtt_password" if source == "-" => &mut out.mqtt_password,
                "mqtt_password" => {
                    return Err(format!(
                        "secrets line {}: mqtt_password is read from stdin only (--secrets -)",
                        n + 1
                    ))
                }
                _ => return Err(format!("secrets line {}: unknown key", n + 1)),
            };
            *slot = Some(value.to_string());
        }
        Ok(out)
    }
}
