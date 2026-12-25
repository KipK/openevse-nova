//! INV11 (change `m2-schedule-boost`, task 1.1): local time against `Intl` of the browser
//! engine, from the table written by `schedule_fixtures/generate.mjs`.

use evse_core::schedule::*;

fn parse_zone(line: &str) -> Zone {
    let mut words = line.split(' ');
    let name = words.next().unwrap();
    let n: Vec<i64> = words.map(|w| w.parse().unwrap()).collect();
    let change = |i: usize| Change {
        month: n[i] as u8,
        week: n[i + 1] as u8,
        weekday: n[i + 2] as u8,
        minute: n[i + 3] as u16,
    };
    let zone = Zone {
        name: ZoneName::new(name).unwrap(),
        offset_min: n[0] as i16,
        summer: (n.len() > 1).then(|| Summer {
            offset_min: n[1] as i16,
            start: change(2),
            end: change(6),
        }),
    };
    assert!(zone.is_valid(), "{line}");
    zone
}

#[test]
fn inv11_local_time_is_the_one_of_intl() {
    let table = include_str!("schedule_fixtures/instants.txt");
    let mut zone = None;
    let mut checked = 0;
    for line in table.lines().filter(|l| !l.starts_with('#')) {
        if let Some(rest) = line.strip_prefix("zone ") {
            zone = Some(parse_zone(rest));
            continue;
        }
        let zone = zone.expect("a zone line comes first");
        let n: Vec<i64> = line.split(' ').map(|w| w.parse().unwrap()).collect();
        let local = local_time(n[0] as u64, &zone);
        assert_eq!(
            (local.local_s, i64::from(local.weekday())),
            (n[1], n[2]),
            "{} at {}",
            zone.name.as_str(),
            n[0]
        );
        checked += 1;
    }
    assert!(checked >= 2000, "{checked}");
}
