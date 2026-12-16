//! Task 3.2 of `m1-debug-console` and `m1-web-ui` D16: the console subscription on the event
//! stream (`api::ws`), L1. The session is driven with a virtual clock and a hand-made ring.
use std::string::String;
use std::vec::Vec;

use api::console::Cursor;
use api::error::ApiError;
use api::route::{dispatch, Call};
use api::ws::{
    client_frame, parse_subscription, ClientAction, Hub, Interface, Session, Subscription,
    CLOSE_TOO_BIG, FRAME_BUF, MAX_CLIENT_FRAME,
};
use proptest::prelude::*;

use crate::console::{decode, TestSource};
use crate::samples::{request, POLICY};
use crate::state::{context, info};
use crate::ws::{event, snapshot};

fn poll_all(
    s: &mut Session,
    src: &TestSource,
    now_ms: u64,
    snap: &api::state::Snapshot,
) -> Vec<String> {
    let ctx = context();
    let mut out = Vec::new();
    let mut buf = [0u8; FRAME_BUF];
    while let Some(n) = s
        .poll_with_console(now_ms, snap, &ctx, info, src, &mut buf)
        .expect("frame fits")
    {
        out.push(String::from_utf8(buf[..n].to_vec()).unwrap());
        assert!(out.len() < 64, "a poll loop must end");
    }
    out
}

fn kind(frame: &str) -> &str {
    let at = frame.find("\"type\":\"").unwrap() + 8;
    &frame[at..at + frame[at..].find('"').unwrap()]
}

fn kinds(frames: &[String]) -> Vec<&str> {
    frames.iter().map(|f| kind(f)).collect()
}

fn subscribe(s: &mut Session, frame: &str) {
    assert_eq!(
        s.on_client_frame(true, frame.as_bytes()),
        ClientAction::Ignore
    );
}

fn flood(src: &TestSource, n: usize) {
    for i in 0..n {
        src.write(&format!("{i:05} log: filler filler filler filler"));
    }
}

#[test]
fn the_three_forms_parse() {
    assert_eq!(
        parse_subscription(br#"{"console":{"after":42,"boot":"0a1b2c3d"}}"#),
        Some(Subscription::After {
            after: 42,
            boot: 0x0a1b_2c3d
        })
    );
    assert_eq!(
        parse_subscription(br#"{"console":{}}"#),
        Some(Subscription::Oldest)
    );
    assert_eq!(
        parse_subscription(br#"{"console":null}"#),
        Some(Subscription::Stop)
    );
    // White space between tokens, the two members in either order: what `json.dumps` writes.
    assert_eq!(
        parse_subscription(
            b"{ \"console\" : { \"boot\" : \"00000001\" , \"after\" : 4294967295 } }\n"
        ),
        Some(Subscription::After {
            after: u32::MAX,
            boot: 1
        })
    );
}

#[test]
fn everything_else_is_not_a_subscription() {
    let none: &[&[u8]] = &[
        b"",
        b"{}",
        b"null",
        br#"{"console":{"after":1}}"#,
        br#"{"console":{"boot":"0a1b2c3d"}}"#,
        br#"{"console":{"after":-1,"boot":"0a1b2c3d"}}"#,
        br#"{"console":{"after":4294967296,"boot":"0a1b2c3d"}}"#,
        br#"{"console":{"after":01,"boot":"0a1b2c3d"}}"#,
        br#"{"console":{"after":1.0,"boot":"0a1b2c3d"}}"#,
        br#"{"console":{"after":1e3,"boot":"0a1b2c3d"}}"#,
        br#"{"console":{"after":"1","boot":"0a1b2c3d"}}"#,
        br#"{"console":{"after":1,"boot":"0A1B2C3D"}}"#,
        br#"{"console":{"after":1,"boot":"0a1b2c3"}}"#,
        br#"{"console":{"after":1,"boot":"0a1b2c3d0"}}"#,
        br#"{"console":{"after":1,"boot":"0a1b2c3g"}}"#,
        br#"{"console":{"after":1,"boot":"0a1b 2c3"}}"#,
        br#"{"console":{"after":1,"after":2}}"#,
        br#"{"console":{"after":1,"boot":"0a1b2c3d","x":1}}"#,
        br#"{"console":{"after":1,"boot":"0a1b2c3d"},"x":1}"#,
        br#"{"console":true}"#,
        br#"{"console":[]}"#,
        br#"{"console":{},}"#,
        br#"{"console":{}} x"#,
        br#"{"Console":{}}"#,
        br#"{"console":{"after":1,"boot":"0a1b2c3d"}"#,
    ];
    for frame in none {
        assert_eq!(
            parse_subscription(frame),
            None,
            "{:?}",
            String::from_utf8_lossy(frame)
        );
    }
}

#[test]
fn scenario_read_without_a_token() {
    // The upgrade carries no `Authorization`: the router accepts it, and a subscription gets lines.
    let mut req = request("GET", "/api/v1/events", "");
    req.websocket_upgrade = true;
    assert!(req.authorization.is_none());
    let Ok(Call::Events) = dispatch(&POLICY, &req) else {
        panic!("the events route");
    };
    let hub = Hub::new();
    let client = hub.admit(Interface::Station).expect("a slot");
    let src = TestSource::new();
    src.write("0001 rapi: 1 TX $GG");
    src.write("0002 rapi: 1 RX $OK 1");
    let head_before = src.ring.borrow().head();
    assert_eq!(
        client.on_client_frame(true, br#"{"console":{}}"#),
        ClientAction::Ignore
    );
    let snap = snapshot(1, 16_000, 0);
    let ctx = context();
    let mut buf = [0u8; FRAME_BUF];
    let mut frames = Vec::new();
    while let Some(n) = client
        .poll_with_console(0, &snap, &ctx, info, &src, &mut buf)
        .unwrap()
    {
        frames.push(String::from_utf8(buf[..n].to_vec()).unwrap());
    }
    assert_eq!(kinds(&frames), ["state", "info", "console"]);
    let m = decode(frames[2].as_bytes());
    assert_eq!(m.text, "0001 rapi: 1 TX $GG\n0002 rapi: 1 RX $OK 1\n");
    assert!(m.restarted);
    // Subscribing and receiving wrote nothing to the ring.
    assert_eq!(src.ring.borrow().head(), head_before);
}

#[test]
fn scenario_foreign_origin() {
    let mut req = request("GET", "/api/v1/events", "");
    req.websocket_upgrade = true;
    req.origin = Some(b"http://evil.example");
    let e = dispatch(&POLICY, &req).expect_err("refused at the upgrade");
    assert_eq!((e.status(), e.code()), (403, "origin_rejected"));
    assert_eq!(e, ApiError::OriginRejected);
}

#[test]
fn a_new_subscription_replaces_the_cursor_and_null_stops_it() {
    let src = TestSource::new();
    flood(&src, 3);
    let snap = snapshot(1, 16_000, 0);
    let mut s = Session::new();
    assert_eq!(s.console_cursor(), None);
    subscribe(&mut s, r#"{"console":{"after":0,"boot":"0a1b2c3d"}}"#);
    assert_eq!(
        s.console_cursor(),
        Some(Cursor::After {
            after: 0,
            boot: 0x0a1b_2c3d
        })
    );
    subscribe(&mut s, r#"{"console":{}}"#);
    assert_eq!(s.console_cursor(), Some(Cursor::Oldest));
    let frames = poll_all(&mut s, &src, 0, &snap);
    assert_eq!(kinds(&frames), ["state", "info", "console"]);
    assert!(matches!(s.console_cursor(), Some(Cursor::Next(_))));
    subscribe(&mut s, r#"{"console":null}"#);
    assert_eq!(s.console_cursor(), None);
    flood(&src, 3);
    assert!(poll_all(&mut s, &src, 2000, &snap)
        .iter()
        .all(|f| kind(f) != "console"));
}

#[test]
fn a_subscription_is_replaced_by_a_resubscription_with_the_cursor() {
    // Subscribe, receive lines, subscribe again with the cursor of the last message.
    let src = TestSource::new();
    flood(&src, 5);
    let snap = snapshot(1, 16_000, 0);
    let mut s = Session::new();
    subscribe(&mut s, r#"{"console":{}}"#);
    let first = poll_all(&mut s, &src, 0, &snap);
    let m1 = decode(first[2].as_bytes());
    // Another connection reads on from there.
    let mut other = Session::new();
    flood(&src, 2);
    subscribe(
        &mut other,
        &format!(
            r#"{{"console":{{"after":{},"boot":"{}"}}}}"#,
            m1.next, m1.boot
        ),
    );
    let frames = poll_all(&mut other, &src, 0, &snap);
    let m2 = decode(frames.last().unwrap().as_bytes());
    assert!(!m2.restarted);
    assert_eq!(m2.text.lines().count(), 2);
    assert_eq!(
        m2.text.lines().next().unwrap(),
        "00000 log: filler filler filler filler"
    );
}

#[test]
fn the_existing_steps_keep_their_order_with_a_console_subscription() {
    // First state, first info, queued events, a due state, a due info, and only then a console
    // message (m1-web-ui D16).
    let src = TestSource::new();
    flood(&src, 4);
    let mut s = Session::new();
    subscribe(&mut s, r#"{"console":{}}"#);
    let snap = snapshot(1, 16_000, 0);
    assert_eq!(
        kinds(&poll_all(&mut s, &src, 0, &snap)),
        ["state", "info", "console"]
    );
    s.push_event(event(2, 100));
    s.push_event(event(3, 100));
    flood(&src, 2);
    // At 500 ms: two events first, then the console message; the state is not due yet.
    let frames = poll_all(&mut s, &src, 500, &snap);
    assert_eq!(kinds(&frames), ["event", "event", "console"]);
}

#[test]
fn scenario_state_due_while_a_console_message_is_sent() {
    let src = TestSource::new();
    let mut s = Session::new();
    subscribe(&mut s, r#"{"console":{}}"#);
    let snap = snapshot(1, 16_000, 0);
    flood(&src, 4);
    assert_eq!(
        kinds(&poll_all(&mut s, &src, 0, &snap)),
        ["state", "info", "console"]
    );
    // A change falls due at 1000 ms, with more lines held: the state goes first, then one
    // console message, never two, and not before the state.
    flood(&src, 4);
    let changed = snapshot(2, 10_000, 1000);
    let frames = poll_all(&mut s, &src, 1000, &changed);
    assert_eq!(kinds(&frames), ["state", "console"], "{frames:?}");
    // The state also leads when a console message is due and the state's time has come on a
    // later poll: no console message is sent between its due time and the state.
    flood(&src, 4);
    let changed = snapshot(3, 8000, 1600);
    let frames = poll_all(&mut s, &src, 2000, &changed);
    assert_eq!(kind(&frames[0]), "state");
    assert!(frames[1..].iter().all(|f| kind(f) == "console"));
}

#[test]
fn scenario_console_message_rate() {
    let src = TestSource::new();
    let mut s = Session::new();
    subscribe(&mut s, r#"{"console":{}}"#);
    let mut snap = snapshot(1, 16_000, 0);
    let mut sent: Vec<u64> = Vec::new();
    // A log burst keeps the ring full the whole time; the session is polled every 10 ms.
    for t in (0..5000).step_by(10) {
        flood(&src, 6);
        snap.read_at_ms = t;
        for f in poll_all(&mut s, &src, t, &snap) {
            if kind(&f) == "console" {
                sent.push(t);
            }
        }
    }
    assert!(sent.len() >= 9, "{sent:?}");
    assert!(
        sent.windows(2).all(|w| w[1] - w[0] >= 500),
        "at most one console message per 500 ms: {sent:?}"
    );
}

#[test]
fn a_console_message_is_sent_only_when_lines_are_held_past_the_cursor() {
    let src = TestSource::new();
    let mut s = Session::new();
    subscribe(&mut s, r#"{"console":{}}"#);
    let snap = snapshot(1, 16_000, 0);
    // An empty ring: nothing, however long the session waits.
    assert_eq!(kinds(&poll_all(&mut s, &src, 0, &snap)), ["state", "info"]);
    assert!(poll_all(&mut s, &src, 600, &snap)
        .iter()
        .all(|f| kind(f) != "console"));
    src.write("0001 first");
    let frames = poll_all(&mut s, &src, 700, &snap);
    assert_eq!(kinds(&frames), ["console"]);
    assert!(
        poll_all(&mut s, &src, 1300, &snap)
            .iter()
            .all(|f| kind(f) != "console"),
        "nothing newer"
    );
}

#[test]
fn scenario_console_toggle_is_in_every_message() {
    let src = TestSource::new();
    let mut s = Session::new();
    subscribe(&mut s, r#"{"console":{}}"#);
    let snap = snapshot(1, 16_000, 0);
    src.write("0001 console: rapi_console on (installer)");
    src.rapi.set(true);
    let frames = poll_all(&mut s, &src, 0, &snap);
    assert!(decode(frames[2].as_bytes()).rapi_console);
    src.rapi.set(false);
    src.write("0002 console: rapi_console off (last session ended)");
    let frames = poll_all(&mut s, &src, 600, &snap);
    assert!(!decode(frames[0].as_bytes()).rapi_console);
}

#[test]
fn a_client_frame_over_125_bytes_closes_with_1009() {
    let mut s = Session::new();
    subscribe(&mut s, r#"{"console":{}}"#);
    let before = s.console_cursor();
    let mut big = br#"{"console":null}"#.to_vec();
    big.resize(MAX_CLIENT_FRAME + 1, b' ');
    assert_eq!(client_frame(big.len()), ClientAction::Close);
    for text in [true, false] {
        assert_eq!(s.on_client_frame(text, &big), ClientAction::Close);
        assert_eq!(
            s.console_cursor(),
            before,
            "a closing frame changes nothing"
        );
    }
    assert_eq!(CLOSE_TOO_BIG, 1009);
    // The same frame within the bound is a valid subscription.
    big.truncate(MAX_CLIENT_FRAME);
    assert_eq!(s.on_client_frame(true, &big), ClientAction::Ignore);
    assert_eq!(s.console_cursor(), None);
}

#[test]
fn a_frame_that_is_not_a_complete_text_frame_is_never_a_subscription() {
    let mut s = Session::new();
    assert_eq!(
        s.on_client_frame(false, br#"{"console":{}}"#),
        ClientAction::Ignore
    );
    assert_eq!(s.console_cursor(), None);
}

/// A frame of one of the three forms, with the members in either order and white space between
/// the tokens.
fn valid_frame() -> impl Strategy<Value = (Vec<u8>, Subscription)> {
    let ws = proptest::sample::select(vec!["", " ", "\t", "\n", "  ", "\r\n"]);
    (
        any::<u32>(),
        any::<u32>(),
        0u8..4,
        any::<bool>(),
        ws.clone(),
        ws,
    )
        .prop_map(|(after, boot, form, swap, w1, w2)| {
            let text = match form {
                0 => format!("{{{w1}\"console\"{w2}:{w1}null{w2}}}"),
                1 => format!("{{{w1}\"console\"{w2}:{w1}{{{w2}}}{w1}}}"),
                _ => {
                    let a = format!("\"after\"{w1}:{w2}{after}");
                    let b = format!("\"boot\"{w2}:{w1}\"{boot:08x}\"");
                    let (x, y) = if swap { (b, a) } else { (a, b) };
                    format!("{{{w1}\"console\"{w2}:{w1}{{{w2}{x}{w1},{w2}{y}{w1}}}{w2}}}{w1}")
                }
            };
            let sub = match form {
                0 => Subscription::Stop,
                1 => Subscription::Oldest,
                _ => Subscription::After { after, boot },
            };
            (text.into_bytes(), sub)
        })
}

/// The frame with the white space outside strings removed.
fn compact(frame: &[u8]) -> Vec<u8> {
    let mut in_string = false;
    let mut out = Vec::new();
    for &b in frame {
        if b == b'"' {
            in_string = !in_string;
        }
        if in_string || !matches!(b, b' ' | b'\t' | b'\n' | b'\r') {
            out.push(b);
        }
    }
    out
}

fn canonical(sub: Subscription, swap: bool) -> Vec<u8> {
    match sub {
        Subscription::Stop => br#"{"console":null}"#.to_vec(),
        Subscription::Oldest => br#"{"console":{}}"#.to_vec(),
        Subscription::After { after, boot } => {
            let a = format!("\"after\":{after}");
            let b = format!("\"boot\":\"{boot:08x}\"");
            let (x, y) = if swap { (b, a) } else { (a, b) };
            format!("{{\"console\":{{{x},{y}}}}}").into_bytes()
        }
    }
}

fn mutated() -> impl Strategy<Value = Vec<u8>> {
    (
        valid_frame(),
        proptest::collection::vec((any::<prop::sample::Index>(), any::<u8>(), 0u8..3), 0..4),
    )
        .prop_map(|((mut frame, _), edits)| {
            for (at, byte, op) in edits {
                if frame.is_empty() {
                    break;
                }
                let i = at.index(frame.len());
                match op {
                    0 => frame[i] = byte,
                    1 => frame.insert(i, byte),
                    _ => {
                        frame.remove(i);
                    }
                }
            }
            frame
        })
}

proptest! {
    /// F-I12: arbitrary frames of at most 125 B never panic and only the three forms are
    /// accepted; every other frame leaves the session's cursor unchanged; a frame over 125 B
    /// closes with 1009 and changes nothing.
    #[test]
    fn scenario_any_client_frame_is_safe(
        bytes in prop_oneof![
            proptest::collection::vec(any::<u8>(), 0..=MAX_CLIENT_FRAME),
            mutated(),
            valid_frame().prop_map(|(f, _)| f),
        ],
        is_text in any::<bool>(),
        long in 1usize..400,
        start in prop_oneof![Just(None), valid_frame().prop_map(|(f, _)| Some(f))],
    ) {
        let mut s = Session::new();
        if let Some(first) = &start {
            s.on_client_frame(true, first);
        }
        let before = s.console_cursor();
        let accepted = parse_subscription(&bytes);
        if bytes.len() <= MAX_CLIENT_FRAME {
            prop_assert_eq!(s.on_client_frame(is_text, &bytes), ClientAction::Ignore);
            match (is_text, accepted) {
                (true, Some(sub)) => {
                    // Only the three forms: the frame, white space aside, is a canonical one.
                    let c = compact(&bytes);
                    prop_assert!(
                        c == canonical(sub, false) || c == canonical(sub, true),
                        "{:?} accepted as {:?}", String::from_utf8_lossy(&bytes), sub
                    );
                    let after = s.console_cursor();
                    match sub {
                        Subscription::Stop => prop_assert_eq!(after, None),
                        Subscription::Oldest => prop_assert_eq!(after, Some(Cursor::Oldest)),
                        Subscription::After { after: a, boot } =>
                            prop_assert_eq!(after, Some(Cursor::After { after: a, boot })),
                    }
                }
                _ => prop_assert_eq!(s.console_cursor(), before, "an ignored frame changes nothing"),
            }
        }
        // Over the bound: closed, whatever the bytes, nothing changed.
        let kept = s.console_cursor();
        let mut big = bytes.clone();
        big.resize(MAX_CLIENT_FRAME + long, b' ');
        prop_assert_eq!(s.on_client_frame(is_text, &big), ClientAction::Close);
        prop_assert_eq!(s.console_cursor(), kept);
    }

    #[test]
    fn every_valid_frame_is_accepted_with_its_values((frame, sub) in valid_frame()) {
        prop_assert_eq!(parse_subscription(&frame), Some(sub));
    }

    /// The parser is total over arbitrary bytes (any length).
    #[test]
    fn the_parser_never_panics(bytes in proptest::collection::vec(any::<u8>(), 0..300)) {
        let _ = parse_subscription(&bytes);
    }
}
