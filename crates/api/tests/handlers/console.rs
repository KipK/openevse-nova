//! Tasks 3.1 and 3.3 of `m1-debug-console`: the log ring, the reader that fills a console
//! message into the session buffer, and the redaction of the console's own output, L1.
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::string::String;
use std::vec::Vec;

use api::console::{
    render_message, ConsoleSource, Cursor, LogRing, Piece, Ring, Start, CONSOLE_LINE_MAX,
    ENVELOPE_MAX, PIECE, RING_BYTES, TEXT_MAX,
};
use api::ws::FRAME_BUF;
use proptest::prelude::*;

/// What a test can do to the ring between two of the reader's critical sections.
type Hook = Box<dyn FnMut(usize, &mut Ring)>;

pub struct TestSource {
    pub ring: RefCell<Ring>,
    pub boot: u32,
    pub rapi: Cell<bool>,
    calls: Cell<usize>,
    hook: RefCell<Option<Hook>>,
}

impl TestSource {
    pub fn new() -> Self {
        Self {
            ring: RefCell::new(Ring::new()),
            boot: 0x0a1b_2c3d,
            rapi: Cell::new(false),
            calls: Cell::new(0),
            hook: RefCell::new(None),
        }
    }

    pub fn write(&self, record: &str) {
        self.ring.borrow_mut().write_line(record.as_bytes());
    }

    /// Runs `hook(n, ring)` before the `n`-th (from 0) critical section of the reader.
    pub fn before_call(&self, hook: impl FnMut(usize, &mut Ring) + 'static) {
        self.calls.set(0);
        *self.hook.borrow_mut() = Some(Box::new(hook));
    }
}

impl ConsoleSource for TestSource {
    fn boot_id(&self) -> u32 {
        self.boot
    }

    fn rapi_console(&self) -> bool {
        self.rapi.get()
    }

    fn with_ring<R>(&self, f: impl FnOnce(&Ring) -> R) -> R {
        let n = self.calls.get();
        self.calls.set(n + 1);
        if let Some(hook) = self.hook.borrow_mut().as_mut() {
            hook(n, &mut self.ring.borrow_mut());
        }
        f(&self.ring.borrow())
    }
}

/// A console message, decoded.
#[derive(Debug, PartialEq, Eq)]
pub struct Msg {
    pub boot: String,
    pub next: u32,
    pub dropped: u32,
    pub restarted: bool,
    pub rapi_console: bool,
    pub text: String,
    pub len: usize,
}

fn field<'a>(json: &'a str, name: &str) -> &'a str {
    let key = format!("\"{name}\":");
    let at = json
        .find(&key)
        .unwrap_or_else(|| panic!("{name} in {json}"))
        + key.len();
    let rest = &json[at..];
    let end = rest.find([',', '}']).unwrap();
    &rest[..end]
}

/// Parses a console frame: the envelope fields, and the text with its JSON escapes undone.
pub fn decode(frame: &[u8]) -> Msg {
    let json = std::str::from_utf8(frame).expect("UTF-8");
    assert!(json.starts_with(r#"{"type":"console","boot":""#), "{json}");
    assert!(json.ends_with("\"}"), "{json}");
    let text_at = json.find(r#""text":""#).unwrap() + 8;
    let raw = &json[text_at..json.len() - 2];
    let mut text = String::new();
    let mut chars = raw.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next().expect("an escape") {
                'n' => text.push('\n'),
                e @ ('"' | '\\') => text.push(e),
                other => panic!("unexpected escape {other}"),
            }
        } else {
            assert!(c != '"', "unescaped quote in {json}");
            text.push(c);
        }
    }
    let head = &json[..text_at];
    Msg {
        boot: field(head, "boot").trim_matches('"').to_owned(),
        next: field(head, "next").parse().unwrap(),
        dropped: field(head, "dropped").parse().unwrap(),
        restarted: field(head, "restarted").parse().unwrap(),
        rapi_console: field(head, "rapi_console").parse().unwrap(),
        text,
        len: frame.len(),
    }
}

pub fn render(src: &TestSource, cursor: Cursor) -> Option<Msg> {
    let mut buf = [0u8; FRAME_BUF];
    let r = render_message(src, cursor, &mut buf).expect("the frame fits")?;
    let msg = decode(&buf[..r.len]);
    assert_eq!(msg.next, r.next);
    assert!(r.len <= FRAME_BUF, "F-I8: {} B", r.len);
    Some(msg)
}

fn boot(src: &TestSource) -> u32 {
    src.boot
}

#[test]
fn scenario_reading_on_from_a_cursor() {
    let src = TestSource::new();
    for i in 0..5 {
        src.write(&format!("1000 rapi: {i} TX $GG"));
    }
    let first = render(&src, Cursor::Oldest).expect("lines");
    assert_eq!(first.text.lines().count(), 5);
    assert_eq!(first.next, src.ring.borrow().head());
    // Reconnect with the cursor and boot identifier of the last message.
    src.write("2000 rapi: 5 RX $OK");
    src.write("2001 wifi: scan");
    let again = render(
        &src,
        Cursor::After {
            after: first.next,
            boot: boot(&src),
        },
    )
    .expect("new lines");
    assert_eq!(again.text, "2000 rapi: 5 RX $OK\n2001 wifi: scan\n");
    assert!(!again.restarted);
    assert_eq!(again.dropped, 0);
    assert_eq!(again.boot, "0a1b2c3d");
    // Nothing newer: no message at all.
    assert!(render(&src, Cursor::Next(again.next)).is_none());
}

#[test]
fn scenario_replay_on_subscription() {
    let src = TestSource::new();
    // Enough to push the oldest lines out: the replay starts at the oldest line held.
    for i in 0..120 {
        src.write(&format!(
            "{i:04} rapi: TX $GG padding padding padding padding"
        ));
    }
    let tail = src.ring.borrow().tail();
    assert!(tail > 0, "the ring wrapped");
    let first = render(&src, Cursor::Oldest).expect("lines");
    assert!(first.restarted, "no cursor means a restart");
    assert_eq!(first.dropped, 0);
    let ring = src.ring.borrow();
    let mut held = [0u8; RING_BYTES];
    let Piece::Copied(n) = ring.copy_from(tail, &mut held) else {
        panic!("tail is held");
    };
    assert!(held[..n].starts_with(first.text.as_bytes()));
    drop(ring);
    // The replay goes on, one message per call, until the head; the cursor it ends on returns
    // only newer lines.
    let mut cursor = Cursor::Next(first.next);
    while let Some(m) = render(&src, cursor) {
        assert!(!m.restarted && m.dropped == 0);
        cursor = Cursor::Next(m.next);
    }
    assert_eq!(cursor, Cursor::Next(src.ring.borrow().head()));
    src.write("9999 rapi: newer");
    let m = render(&src, cursor).expect("the newer line");
    assert_eq!(m.text, "9999 rapi: newer\n");
}

#[test]
fn scenario_client_too_slow() {
    let src = TestSource::new();
    src.write("0001 first");
    let first = render(&src, Cursor::Oldest).unwrap();
    // More than the ring's size is logged before the next message.
    for i in 0..200 {
        src.write(&format!("{i:04} filler filler filler filler filler filler"));
    }
    let tail = src.ring.borrow().tail();
    let m = render(&src, Cursor::Next(first.next)).expect("lines");
    assert!(!m.restarted);
    assert_eq!(m.dropped, tail - first.next, "the gap is a byte count");
    assert!(m.text.starts_with(&format!(
        "{:04} filler",
        // The oldest line still held is where the message starts.
        std::str::from_utf8(&held_bytes(&src)).unwrap()[..4]
            .parse::<u32>()
            .unwrap()
    )));
}

fn held_bytes(src: &TestSource) -> Vec<u8> {
    let ring = src.ring.borrow();
    let mut out = vec![0u8; RING_BYTES];
    let Piece::Copied(n) = ring.copy_from(ring.tail(), &mut out) else {
        panic!("tail is held");
    };
    out.truncate(n);
    out
}

#[test]
fn scenario_nova_restarted_between_two_connections() {
    let src = TestSource::new();
    src.write("0001 booted");
    src.write("0002 up");
    let tail = src.ring.borrow().tail();
    let m = render(
        &src,
        Cursor::After {
            after: src.ring.borrow().head(),
            boot: boot(&src) ^ 1,
        },
    )
    .expect("lines");
    assert!(m.restarted, "another boot identifier");
    assert_eq!(m.text, "0001 booted\n0002 up\n", "from the oldest line");
    assert_eq!(m.next, src.ring.borrow().head());
    assert_eq!(tail, 0);
    // A cursor beyond the head reads the same way.
    let beyond = render(
        &src,
        Cursor::After {
            after: u32::MAX,
            boot: boot(&src),
        },
    )
    .unwrap();
    assert!(beyond.restarted);
    assert_eq!(beyond.dropped, 0);
}

#[test]
fn scenario_network_name_with_a_line_break() {
    let src = TestSource::new();
    src.write("4000 wifi: joined \"home\r\nrapi: 1 TX $FF G 0\u{e9}\"");
    let m = render(&src, Cursor::Oldest).unwrap();
    assert_eq!(m.text.matches('\n').count(), 1, "one record, one line");
    assert!(
        m.text.contains(r"\x0d\x0arapi: 1 TX $FF G 0\xc3\xa9"),
        "{}",
        m.text
    );
    // No line of the console starts like a frame line.
    assert!(m.text.lines().all(|l| !l.starts_with("rapi:")));
    assert!(m.text.is_ascii());
}

#[test]
fn a_record_is_cut_to_the_line_bound_and_never_inside_an_escape() {
    let mut ring = Ring::new();
    ring.write_line(&[b'a'; 2000]);
    assert_eq!(ring.len(), CONSOLE_LINE_MAX, "960 B with its newline");
    // 0x00 is four stored bytes: 239 of them are 956, the next would pass 959.
    let mut ring = Ring::new();
    ring.write_line(&[0u8; 2000]);
    assert_eq!(ring.len(), 239 * 4 + 1);
    let mut out = [0u8; 1000];
    let Piece::Copied(n) = ring.copy_from(ring.tail(), &mut out) else {
        panic!()
    };
    assert!(out[..n].starts_with(br"\x00\x00"));
    assert!(out[..n - 1].chunks(4).all(|c| c == br"\x00"));
}

#[test]
fn a_writer_overtaking_a_read_in_progress_is_reported_not_skipped() {
    // Four 900 B lines fill the ring. The writer overtakes the reader while it is still on the
    // first line (its second piece): the message starts at the new oldest line, and the bytes
    // lost, partial line included, are in `dropped`.
    let src = TestSource::new();
    let long = |c: char| c.to_string().repeat(900);
    for c in ['a', 'b', 'c', 'd'] {
        src.write(&long(c));
    }
    assert_eq!(src.ring.borrow().tail(), 0);
    src.before_call(|n, ring| {
        if n == 2 {
            ring.write_line("e".repeat(900).as_bytes());
            ring.write_line("f".repeat(900).as_bytes());
        }
    });
    let m = render(&src, Cursor::Oldest).expect("lines");
    let ring = src.ring.borrow();
    assert!(
        ring.tail() > 901,
        "the writer dropped more than the first line"
    );
    assert_eq!(
        m.dropped,
        ring.tail(),
        "everything before the new oldest line"
    );
    assert!(!m.text.contains('a') && !m.text.contains('b'));
    assert!(m.text.lines().all(|l| l.len() == 900), "whole lines only");
    assert_eq!(m.next, ring.head().min(m.next));
}

#[test]
fn a_writer_overtaking_after_whole_lines_ends_the_message_there() {
    let src = TestSource::new();
    for i in 0..30 {
        src.write(&format!("{i:03} {}", "x".repeat(120)));
    }
    src.before_call(|n, ring| {
        if n == 4 {
            // Fills the ring again: everything the reader has not reached is gone.
            for _ in 0..40 {
                ring.write_line("y".repeat(120).as_bytes());
            }
        }
    });
    let m = render(&src, Cursor::Oldest).expect("lines");
    assert!(m.text.ends_with('\n') && m.text.starts_with("000 "));
    assert!(
        m.text.lines().all(|l| l.starts_with("0")),
        "no line of the new writes"
    );
    // The next message reports the gap and goes on from the oldest line held.
    let ring_tail = src.ring.borrow().tail();
    let after = render(&src, Cursor::Next(m.next)).unwrap();
    assert_eq!(after.dropped, ring_tail - m.next);
    assert!(after.text.starts_with('y'));
}

/// A text made only of `"` and `\` doubles when JSON-escaped: it is the worst case of the frame
/// bound, here with the widest envelope (`next` and `dropped` of ten digits).
#[test]
fn the_frame_bound_holds_for_a_text_of_quotes_and_backslashes() {
    let src = TestSource::new();
    *src.ring.borrow_mut() = Ring::starting_at(4_294_960_000);
    for i in 0..6 {
        let c = if i % 2 == 0 { b'"' } else { b'\\' };
        src.ring.borrow_mut().write_line(&[c; 2000]);
    }
    let tail = src.ring.borrow().tail();
    assert!(tail > 4_000_000_000);
    // A cursor far behind the window.
    let m = render(
        &src,
        Cursor::After {
            after: 1,
            boot: boot(&src),
        },
    )
    .expect("lines");
    assert_eq!(m.dropped, tail - 1, "ten digits");
    assert!(!m.restarted);
    assert_eq!(
        m.text.lines().count(),
        1,
        "two 959 B lines would pass 1,988 B"
    );
    assert!(m.len <= 2128 && m.len > 2128 - 250, "{} B", m.len);
    // Every message of a full replay is within the bound, and no line is lost.
    let mut cursor = Cursor::Oldest;
    let mut lines = 0;
    while let Some(m) = render(&src, cursor) {
        assert!(m.len <= FRAME_BUF, "{} B", m.len);
        lines += m.text.lines().count();
        cursor = Cursor::Next(m.next);
    }
    assert_eq!(lines, 4, "the ring holds four 960 B lines");
}

#[test]
fn the_envelope_and_text_bounds_fit_the_frame() {
    const { assert!(2 * CONSOLE_LINE_MAX + ENVELOPE_MAX <= FRAME_BUF) };
    assert_eq!(TEXT_MAX, 1988);
    assert_eq!(FRAME_BUF, 3460);
}

#[test]
fn a_smaller_buffer_is_refused_without_touching_anything() {
    let src = TestSource::new();
    src.write("a line");
    let mut buf = [0u8; FRAME_BUF - 1];
    assert!(render_message(&src, Cursor::Oldest, &mut buf).is_err());
}

#[test]
fn the_reader_copies_at_most_one_piece_per_critical_section() {
    let src = TestSource::new();
    for _ in 0..20 {
        src.write(&"z".repeat(150));
    }
    let seen = std::rc::Rc::new(Cell::new(0usize));
    let calls = seen.clone();
    src.before_call(move |_, _| calls.set(calls.get() + 1));
    let m = render(&src, Cursor::Oldest).unwrap();
    // One for the cursor, then one piece of at most 256 B each.
    let pieces = seen.get() - 1;
    assert!(pieces >= m.text.len().div_ceil(PIECE));
}

// ---- the model -------------------------------------------------------------------------

/// The model of the ring: the lines held, as a queue, with positions as `u64` from `base`.
struct Model {
    n: usize,
    base: u32,
    lines: VecDeque<Vec<u8>>,
    /// Stream position (from `base`) of the oldest line.
    tail: u64,
}

impl Model {
    fn new(n: usize, base: u32) -> Self {
        Self {
            n,
            base,
            lines: VecDeque::new(),
            tail: 0,
        }
    }

    fn held(&self) -> usize {
        self.lines.iter().map(Vec::len).sum()
    }

    fn head(&self) -> u64 {
        self.tail + self.held() as u64
    }

    fn write(&mut self, record: &[u8]) {
        let limit = CONSOLE_LINE_MAX.min(self.n) - 1;
        let mut line = Vec::new();
        for &b in record {
            let unit: Vec<u8> = if (0x20..=0x7E).contains(&b) {
                vec![b]
            } else {
                format!("\\x{b:02x}").into_bytes()
            };
            if line.len() + unit.len() > limit {
                break;
            }
            line.extend(unit);
        }
        line.push(b'\n');
        while self.held() + line.len() > self.n {
            let dropped = self.lines.pop_front().unwrap();
            self.tail += dropped.len() as u64;
        }
        self.lines.push_back(line);
    }

    fn at32(&self, p: u64) -> u32 {
        (u64::from(self.base) + p) as u32
    }

    fn boundaries(&self) -> Vec<u64> {
        let mut p = self.tail;
        let mut out = vec![p];
        for l in &self.lines {
            p += l.len() as u64;
            out.push(p);
        }
        out
    }

    fn resolve(&self, after: Option<u32>, same_boot: bool) -> (u32, u32, bool) {
        let oldest = (self.at32(self.tail), 0, true);
        let (Some(c), true) = (after, same_boot) else {
            return oldest;
        };
        if self.boundaries().into_iter().any(|p| self.at32(p) == c) {
            return (c, 0, false);
        }
        // Inside the window but not on a boundary, or outside it.
        let inside = (self.tail..=self.head()).any(|p| self.at32(p) == c);
        let tail32 = self.at32(self.tail);
        if !inside && tail32 <= self.at32(self.head()) && c < tail32 {
            return (tail32, tail32 - c, false);
        }
        oldest
    }

    fn bytes(&self) -> Vec<u8> {
        self.lines.iter().flatten().copied().collect()
    }
}

fn check<const N: usize>(base: u32, records: &[Vec<u8>], cursors: &[(u32, bool)]) {
    let mut ring = LogRing::<N>::starting_at(base);
    let mut model = Model::new(N, base);
    for rec in records {
        ring.write_line(rec);
        model.write(rec);
        assert_eq!(ring.head(), model.at32(model.head()));
        assert_eq!(ring.tail(), model.at32(model.tail));
        assert_eq!(ring.len(), model.held());
        assert!(ring.len() <= N);
    }
    let mut out = vec![0u8; N + 8];
    let Piece::Copied(n) = ring.copy_from(ring.tail(), &mut out) else {
        panic!("tail is held");
    };
    assert_eq!(&out[..n], &model.bytes()[..]);
    assert!(model
        .bytes()
        .iter()
        .all(|b| *b == b'\n' || (0x20..=0x7E).contains(b)));
    assert!(model.bytes().is_empty() || model.bytes().ends_with(b"\n"));
    // Cursors: every boundary, the ends, and arbitrary values.
    let mut probes: Vec<(u32, bool)> = model
        .boundaries()
        .iter()
        .map(|p| (model.at32(*p), true))
        .collect();
    probes.extend_from_slice(cursors);
    for (c, same_boot) in probes {
        let got = ring.resolve(Some(c), same_boot);
        let (pos, dropped, restarted) = model.resolve(Some(c), same_boot);
        assert_eq!(
            (got.pos, got.dropped, got.restarted),
            (pos, dropped, restarted),
            "cursor {c} same_boot {same_boot}"
        );
        // Reading from a resolved position gives the bytes of the model from there.
        let Piece::Copied(n) = ring.copy_from(got.pos, &mut out) else {
            panic!("a resolved position is held");
        };
        let from = got.pos.wrapping_sub(ring.tail()) as usize;
        assert_eq!(&out[..n], &model.bytes()[from..]);
    }
    let none = ring.resolve(None, true);
    assert_eq!(
        none,
        Start {
            pos: ring.tail(),
            dropped: 0,
            restarted: true
        }
    );
    // A position the writer dropped is reported, not read.
    if ring.tail() != base {
        let mut b = [0u8; 4];
        assert_eq!(
            ring.copy_from(base, &mut b),
            Piece::Overtaken { tail: ring.tail() }
        );
    }
}

fn record() -> impl Strategy<Value = Vec<u8>> {
    prop_oneof![
        3 => proptest::collection::vec(any::<u8>(), 0..40),
        2 => proptest::collection::vec(0x20u8..0x7F, 0..120),
        1 => proptest::collection::vec(any::<u8>(), 0..1200),
    ]
}

fn wrap_base() -> impl Strategy<Value = u32> {
    prop_oneof![
        Just(0u32),
        Just(u32::MAX - 100),
        Just(u32::MAX),
        any::<u32>()
    ]
}

proptest! {
    #[test]
    fn the_ring_matches_a_vec_model_small(
        base in wrap_base(),
        records in proptest::collection::vec(record(), 0..30),
        cursors in proptest::collection::vec((any::<u32>(), any::<bool>()), 0..8),
    ) {
        check::<64>(base, &records, &cursors);
    }

    #[test]
    fn the_ring_matches_a_vec_model_full_size(
        base in wrap_base(),
        records in proptest::collection::vec(record(), 0..60),
        cursors in proptest::collection::vec((any::<u32>(), any::<bool>()), 0..8),
    ) {
        check::<RING_BYTES>(base, &records, &cursors);
    }

    /// Whatever the ring holds and wherever the cursor is, a message is whole lines of the
    /// model from the resolved position, within the frame bound, and `next` is on a boundary.
    #[test]
    fn a_message_is_whole_lines_within_the_bound(
        base in wrap_base(),
        records in proptest::collection::vec(record(), 1..60),
        after in any::<u32>(),
        pick in any::<prop::sample::Index>(),
        use_boundary in any::<bool>(),
        same_boot in any::<bool>(),
    ) {
        let src = TestSource::new();
        *src.ring.borrow_mut() = Ring::starting_at(base);
        let mut model = Model::new(RING_BYTES, base);
        for rec in &records {
            src.ring.borrow_mut().write_line(rec);
            model.write(rec);
        }
        let after = if use_boundary {
            let b = model.boundaries();
            model.at32(b[pick.index(b.len())])
        } else {
            after
        };
        let boot_id = if same_boot { src.boot } else { src.boot ^ 0x8000 };
        let (pos, dropped, restarted) = model.resolve(Some(after), same_boot);
        // The lines from `pos`, taken while their escaped text fits.
        let mut lines = model.lines.iter().skip_while({
            let mut at = model.at32(model.tail);
            move |l| {
                let skip = at != pos;
                at = at.wrapping_add(l.len() as u32);
                skip
            }
        });
        let mut want = String::new();
        let mut budget = 0usize;
        let mut next = pos;
        for l in lines.by_ref() {
            let width: usize = l.iter().map(|b| if matches!(b, b'"' | b'\\' | b'\n') { 2 } else { 1 }).sum();
            if budget + width > TEXT_MAX { break; }
            budget += width;
            want.push_str(std::str::from_utf8(l).unwrap());
            next = next.wrapping_add(l.len() as u32);
        }
        let got = render(&src, Cursor::After { after, boot: boot_id });
        if want.is_empty() {
            prop_assert!(got.is_none());
        } else {
            let m = got.expect("lines held past the cursor");
            prop_assert_eq!(m.text, want);
            prop_assert_eq!(m.next, next);
            prop_assert_eq!(m.dropped, dropped);
            prop_assert_eq!(m.restarted, restarted);
            prop_assert!(m.len <= FRAME_BUF);
        }
    }
}

// ---- the answers of the installer routes (3.2) ----------------------------------------------

mod answers {
    use api::console::{render_answer, render_toggle, Refusal};
    use api::error::ApiError;
    use api::render::{self, ERROR_BUF};
    use rapi::link::{ConsoleEffect, ConsoleOutcome, ConsoleRefused, ConsoleResult};
    use rapi::ConsoleCommand;

    use crate::samples::{exchange, write, Exchange};

    fn answer(text: &str, result: ConsoleResult, effect: ConsoleEffect) -> Exchange {
        let command = ConsoleCommand::parse(text.as_bytes()).unwrap();
        exchange(|b| {
            render_answer(
                &command,
                &ConsoleOutcome {
                    id: 7,
                    result,
                    effect,
                },
                b,
            )
        })
    }

    fn text(s: &str) -> heapless::String<64> {
        let mut out = heapless::String::new();
        out.push_str(s).unwrap();
        out
    }

    #[test]
    fn scenario_read_answered() {
        let ex = answer("ge", ConsoleResult::Ok(text("16 0x2")), ConsoleEffect::None);
        assert_eq!(ex.status, 200);
        assert_eq!(
            ex.body,
            r#"{"id":7,"command":"$GE","outcome":"ok","reply":"16 0x2","effect":"none"}"#
        );
        write("ConsoleAnswer", "ok", &ex);
        let ex = exchange(|b| render_toggle(true, b));
        assert_eq!(
            (ex.status, ex.body.as_str()),
            (200, r#"{"rapi_console":true}"#)
        );
        write("ConsoleToggle", "on", &ex);
    }

    #[test]
    fn every_outcome_and_effect_has_its_wire_name() {
        for (result, name) in [
            (ConsoleResult::Nk(text("")), "nk"),
            (ConsoleResult::Unconfirmed, "unconfirmed"),
            (ConsoleResult::LinkLost, "link_lost"),
            (ConsoleResult::Expired, "expired"),
        ] {
            let ex = answer("$SC 24 V", result, ConsoleEffect::Restored);
            assert_eq!(ex.status, 200);
            assert!(
                ex.body.contains(&format!(r#""outcome":"{name}""#)),
                "{}",
                ex.body
            );
            assert!(ex.body.contains(r#""command":"$SC 24 V""#));
            write("ConsoleAnswer", &format!("outcome_{name}"), &ex);
        }
        for (effect, name) in [
            (ConsoleEffect::None, "none"),
            (ConsoleEffect::Restored, "restored"),
            (ConsoleEffect::Kept, "kept"),
            (ConsoleEffect::NotUndone, "not_undone"),
        ] {
            let ex = answer("$FS", ConsoleResult::Ok(text("")), effect);
            assert!(
                ex.body.contains(&format!(r#""effect":"{name}""#)),
                "{}",
                ex.body
            );
            write("ConsoleAnswer", &format!("effect_{name}"), &ex);
        }
    }

    #[test]
    fn a_gi_style_reply_with_raw_bytes_is_rendered_escaped() {
        // `$GI` on an M328P prints six raw MCU-id bytes: controls, DEL and non-ASCII.
        let ex = answer(
            "$GI",
            ConsoleResult::Ok(text("\u{1}\u{0}\u{7f}\u{e9}\"\\ ok")),
            ConsoleEffect::None,
        );
        assert!(ex.body.is_ascii(), "{}", ex.body);
        assert!(
            ex.body
                .contains(r#""reply":"\\x01\\x00\\x7f\\xc3\\xa9\"\\ ok""#),
            "{}",
            ex.body
        );
        // The reply is cut to 48 bytes before escaping.
        let long = "a".repeat(60);
        let ex = answer("$GI", ConsoleResult::Ok(text(&long)), ConsoleEffect::None);
        assert!(
            ex.body
                .contains(&format!(r#""reply":"{}""#, "a".repeat(48))),
            "{}",
            ex.body
        );
        let worst = "\u{1}".repeat(48);
        let ex = answer("$GI", ConsoleResult::Ok(text(&worst)), ConsoleEffect::None);
        assert!(ex.body.len() < 400);
        write("ConsoleAnswer", "escaped_reply", &ex);
    }

    #[test]
    fn a_refusal_of_each_class_has_its_status_and_reason() {
        let cases: &[(ConsoleRefused, u16, &str, &str)] = &[
            (ConsoleRefused::LinkNotReady, 409, "link_not_ready", ""),
            (ConsoleRefused::Busy, 503, "busy", ""),
            (ConsoleRefused::Stale, 409, "command_refused", "stale"),
            (
                ConsoleRefused::AboveInstallerMax,
                422,
                "command_refused",
                "above_installer_max",
            ),
            (ConsoleRefused::Fault, 409, "command_refused", "fault"),
            (
                ConsoleRefused::TooSoon { retry_after_s: 50 },
                409,
                "command_refused",
                "too_soon",
            ),
            (
                ConsoleRefused::CapacityMismatch,
                409,
                "command_refused",
                "capacity_mismatch",
            ),
            (ConsoleRefused::Charging, 409, "command_refused", "charging"),
            (ConsoleRefused::Invalid, 422, "command_refused", "invalid"),
            (
                ConsoleRefused::FirmwareUpdate,
                409,
                "command_refused",
                "firmware_update",
            ),
            (ConsoleRefused::Rfid, 409, "command_refused", "rfid"),
        ];
        for (refused, status, code, reason) in cases {
            // As the answer to a command that the link refused at the pick, and as the error
            // the route returns at submit: the same.
            let ex = answer("$FE", ConsoleResult::Refused(*refused), ConsoleEffect::None);
            let e = ApiError::from(*refused);
            let direct = crate::samples::error_exchange(e);
            assert_eq!(ex, direct);
            assert_eq!((ex.status, e.code()), (*status, *code), "{refused:?}");
            if !reason.is_empty() {
                assert!(
                    ex.body.contains(&format!(r#""reason":"{reason}""#)),
                    "{}",
                    ex.body
                );
            }
            assert!(ex.body.len() < ERROR_BUF);
            write(
                "Error",
                &format!("console_{}", reason_or(code, reason)),
                &ex,
            );
        }
        let ex = crate::samples::error_exchange(ApiError::from(ConsoleRefused::TooSoon {
            retry_after_s: 50,
        }));
        assert!(ex.body.contains(r#""retry_after_s":50"#), "{}", ex.body);
        assert_eq!(ex.retry_after_s, None, "a header only for a 429");
        let ex = crate::samples::error_exchange(ApiError::ConsoleDisabled);
        assert_eq!(ex.status, 409);
        write("Error", "console_disabled", &ex);
    }

    fn reason_or<'a>(code: &'a str, reason: &'a str) -> &'a str {
        if reason.is_empty() {
            code
        } else {
            reason
        }
    }

    #[test]
    fn a_parse_refusal_has_its_status_reason_and_hint() {
        use rapi::ConsoleRefusal;
        for (input, status, reason) in [
            ("$FF G 0", 422, "forbidden"),
            ("$SC 16", 422, "forbidden"),
            ("$SV 230000", 422, "managed"),
            ("$S0 1", 422, "unmanaged"),
            ("$T0", 422, "unsupported"),
            ("$GE  x", 422, "invalid"),
        ] {
            let refusal = ConsoleCommand::parse(input.as_bytes()).unwrap_err();
            let e = ApiError::from(refusal);
            let ex = crate::samples::error_exchange(e);
            assert_eq!(ex.status, status, "{input}");
            assert!(
                ex.body.contains(&format!(r#""reason":"{reason}""#)),
                "{}",
                ex.body
            );
            write("Error", &format!("console_parse_{reason}"), &ex);
        }
        let refusal = ConsoleCommand::parse(b"$SC 16").unwrap_err();
        assert!(matches!(
            refusal,
            ConsoleRefusal::Forbidden { hint: Some(_) }
        ));
        let ex = crate::samples::error_exchange(refusal.into());
        assert!(
            ex.body.contains(r#""hint":"volatile only: `$SC 16 V`""#),
            "{}",
            ex.body
        );
        write("Error", "console_hint", &ex);
        // The widest error body fits.
        let widest = ApiError::CommandRefused(Refusal::Forbidden(Some(
            rapi::ConsoleHint::VolatileCurrent(255),
        )));
        let mut buf = [0u8; ERROR_BUF];
        render::error(widest, &mut buf).expect("fits");
    }
}
