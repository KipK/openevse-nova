//! `Snapshot::heard` (change `m6-reset-without-controller`, D1): a controller is there as soon as it
//! sends one whole line, whether the link can use it or not.
use rapi::link::{Health, Link, LinkConfig};

/// The link after 30 s, every command answered by `reply`, or by nothing when it is empty.
fn answered_by(reply: &[u8]) -> Link {
    let mut link = Link::new(LinkConfig::default());
    for now_ms in (0..30_000).step_by(10) {
        link.handle_tick(now_ms);
        while link.poll_transmit(now_ms).is_some() {
            link.handle_bytes(now_ms, reply);
        }
    }
    assert_eq!(link.health(), Health::Down);
    link
}

#[test]
fn silence_and_what_is_not_a_line_are_not_a_controller() {
    for noise in [&b""[..], b"\0\xff\r\n", b"0\r\n", b"$NK"] {
        assert!(!answered_by(noise).snapshot().heard, "{noise:?}");
    }
}

#[test]
fn any_line_is_a_controller() {
    for line in [
        &b"$NK^21\r"[..],
        b"$NK\r",
        b"$OK 8.2.3 5.1.0^00\r",
        b"$garbage\r",
    ] {
        let link = answered_by(line);
        assert!(link.snapshot().heard, "{line:?}");
        assert!(link.snapshot().version.is_none(), "{line:?}");
    }
}
