use std::string::String;
use std::vec;
use std::vec::Vec;

use proptest::prelude::*;

use super::*;

const IP: [u8; 4] = [192, 168, 1, 50];
const LEGACY: u16 = 40_000;
const A: u16 = 1;
const PTR: u16 = 12;
const TXT: u16 = 16;
const SRV: u16 = 33;
const HOST: &str = "nova-a1b2c3.local";
const TYPE: &str = "_http._tcp.local";
const INSTANCE: &str = "nova-a1b2c3._http._tcp.local";
const ENUMERATION: &str = "_services._dns-sd._udp.local";

fn responder() -> Responder {
    Responder::new("nova-a1b2c3", IP).unwrap()
}

fn wire(name: &str) -> Vec<u8> {
    let mut out = Vec::new();
    for label in name.split('.') {
        out.push(label.len() as u8);
        out.extend_from_slice(label.as_bytes());
    }
    out.push(0);
    out
}

fn query(questions: &[(&str, u16, u16)]) -> Vec<u8> {
    let mut q = vec![0x12, 0x34, 0, 0, 0, questions.len() as u8, 0, 0, 0, 0, 0, 0];
    for (name, kind, class) in questions {
        q.extend(wire(name));
        q.extend(kind.to_be_bytes());
        q.extend(class.to_be_bytes());
    }
    q
}

fn reply(query: &[u8], port: u16) -> Option<(Vec<u8>, Destination)> {
    let mut out = [0; 1024];
    let (len, to) = responder().reply(query, port, &mut out)?;
    Some((out[..len].to_vec(), to))
}

/// A record read back: owner, type, class, and its data with any name in it spelled out.
type Read = (String, u16, u16, Vec<u8>);

fn text(name: &[u8]) -> String {
    let mut labels = Vec::new();
    let mut at = 0;
    while name[at] != 0 {
        let end = at + 1 + usize::from(name[at]);
        labels.push(std::str::from_utf8(&name[at + 1..end]).unwrap());
        at = end;
    }
    labels.join(".")
}

/// The answers and the additional records of a message that has nothing else after its questions.
fn read(message: &[u8]) -> (Vec<Read>, Vec<Read>) {
    let word = |at: usize| u16::from_be_bytes([message[at], message[at + 1]]);
    let mut name = [0; MAX_NAME];
    let mut at = HEADER;
    for _ in 0..word(4) {
        at = read_name(message, at, &mut name).unwrap().1 + 4;
    }
    assert_eq!(word(8), 0, "no authority record");
    let mut records = Vec::new();
    for _ in 0..word(6) + word(10) {
        let (len, next) = read_name(message, at, &mut name).unwrap();
        let owner = text(&name[..len]);
        assert_eq!(message[next + 4..next + 8], [0, 0, 0, 60], "TTL");
        let start = next + 10;
        at = start + usize::from(word(next + 8));
        let mut data = message[start..at].to_vec();
        let kind = word(next);
        let fixed = match kind {
            PTR => 0,
            SRV => 6,
            _ => data.len(),
        };
        if fixed < data.len() {
            let (len, end) = read_name(message, start + fixed, &mut name).unwrap();
            assert_eq!(end, at, "the name fills the record");
            data.truncate(fixed);
            data.extend_from_slice(&name[..len]);
        }
        records.push((owner, kind, word(next + 2), data));
    }
    assert_eq!(at, message.len(), "no byte after the records");
    let additional = records.split_off(usize::from(word(6)));
    (records, additional)
}

fn address(class: u16) -> Read {
    (HOST.into(), A, class, IP.to_vec())
}

fn server(class: u16) -> Read {
    let mut data = vec![0, 0, 0, 0, 0, 80];
    data.extend(wire(HOST));
    (INSTANCE.into(), SRV, class, data)
}

fn txt(class: u16) -> Read {
    (INSTANCE.into(), TXT, class, b"\x06path=/".to_vec())
}

fn pointer(owner: &str, target: &str) -> Read {
    (owner.into(), PTR, 1, wire(target))
}

// What `edge-mdns` 0.9.0 sent for this host and service (design D8), written by the library itself:
// the announcement, an A lookup, a service browse and the reply to a simple resolver.
const REFERENCE_ANNOUNCEMENT: &str = "\
    0000840000000005000000000b6e6f76612d613162326333056c6f63616c00000180010000003c0004c0a801320b6e6f\
    76612d613162326333055f68747470045f746370c018002180010000003c00190000000000500b6e6f76612d61316232\
    6333056c6f63616c00c02d001080010000003c000706706174683d2f095f7365727669636573075f646e732d7364045f\
    756470c018000c00010000003c0002c039c039000c00010000003c0002c02d";
const REFERENCE_LOOKUP: &str = "\
    0000840000000001000000000b6e6f76612d613162326333056c6f63616c00000180010000003c0004c0a80132";
const REFERENCE_BROWSE: &str = "\
    000084000000000100000003055f68747470045f746370056c6f63616c00000c00010000003c000e0b6e6f76612d6131\
    62326333c00cc028002180010000003c00190000000000500b6e6f76612d613162326333056c6f63616c00c028001080\
    010000003c000706706174683d2f0b6e6f76612d613162326333c017000180010000003c0004c0a80132";
const REFERENCE_RESOLVER: &str = "\
    1234840000010001000000000b6e6f76612d613162326333056c6f63616c0000010001c00c000100010000003c0004c0\
    a80132";

fn bytes(hex: &str) -> Vec<u8> {
    (0..hex.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap())
        .collect()
}

#[test]
fn sends_what_edge_mdns_sent() {
    let mut out = [0; 1024];
    let len = responder().announcement(&mut out).unwrap();
    assert_eq!(out[..len], bytes(REFERENCE_ANNOUNCEMENT));
    for (name, kind, expected) in [(HOST, A, REFERENCE_LOOKUP), (TYPE, PTR, REFERENCE_BROWSE)] {
        let (message, to) = reply(&query(&[(name, kind, 1)]), PORT).unwrap();
        assert_eq!((message, to), (bytes(expected), Destination::Multicast));
    }
    // A simple resolver: the same records, but `edge-mdns` pointed at the question for their names.
    let expected = bytes(REFERENCE_RESOLVER);
    let (message, to) = reply(&query(&[(HOST, A, 1)]), LEGACY).unwrap();
    assert_eq!(to, Destination::Sender);
    assert_eq!(message[..HEADER], expected[..HEADER]);
    assert_eq!(read(&message), read(&expected));
}

#[test]
fn announces_every_record_once() {
    let mut out = [0; 1024];
    let len = responder().announcement(&mut out).unwrap();
    assert_eq!(out[..4], [0, 0, 0x84, 0]);
    let expected = vec![
        address(0x8001),
        server(0x8001),
        txt(0x8001),
        pointer(ENUMERATION, TYPE),
        pointer(TYPE, INSTANCE),
    ];
    assert_eq!(read(&out[..len]), (expected, vec![]));
}

/// Whatever the case of the name.
#[test]
fn scenario_name_lookup() {
    let (message, to) = reply(&query(&[("NOVA-a1b2C3.Local", A, 1)]), PORT).unwrap();
    assert_eq!(to, Destination::Multicast);
    assert_eq!(message[..4], [0, 0, 0x84, 0], "no identifier in multicast");
    assert_eq!(message[4..6], [0, 0], "no question in multicast");
    assert_eq!(read(&message), (vec![address(0x8001)], vec![]));
    for other in [
        "nova-a1b2c.local",
        "nova-a1b2c3.home",
        "nova-a1b2c3.local.lan",
    ] {
        assert_eq!(reply(&query(&[(other, A, 1)]), PORT), None);
    }
}

/// With the records that a peer asks for next, and the service type in the enumeration.
#[test]
fn scenario_service_discovery() {
    let (message, _) = reply(&query(&[(TYPE, PTR, 1)]), PORT).unwrap();
    let additional = vec![server(0x8001), txt(0x8001), address(0x8001)];
    assert_eq!(read(&message), (vec![pointer(TYPE, INSTANCE)], additional));

    let (message, _) = reply(&query(&[(ENUMERATION, PTR, 1)]), PORT).unwrap();
    assert_eq!(read(&message), (vec![pointer(ENUMERATION, TYPE)], vec![]));
}

#[test]
fn several_questions_get_one_reply() {
    let questions = [
        (INSTANCE, SRV, 1),
        ("other.local", A, 1),
        (HOST, A, 1),
        (HOST, 28, 1),
    ];
    let (message, _) = reply(&query(&questions), PORT).unwrap();
    let answers = vec![address(0x8001), server(0x8001), txt(0x8001)];
    assert_eq!(read(&message), (answers, vec![]));
}

#[test]
fn scenario_simple_resolver() {
    let q = query(&[(HOST, A, 1)]);
    let (message, to) = reply(&q, LEGACY).unwrap();
    assert_eq!(to, Destination::Sender);
    assert_eq!(message[..4], [0x12, 0x34, 0x84, 0], "its identifier");
    assert_eq!(message[4..6], q[4..6]);
    assert_eq!(message[12..q.len()], q[12..], "its question");
    assert_eq!(read(&message), (vec![address(1)], vec![]), "no cache flush");
}

#[test]
fn legacy_reply_without_room_is_cut() {
    let mut q = query(&[(INSTANCE, SRV, 1), (HOST, A, 1)]);
    let whole = reply(&q, LEGACY).unwrap().0;
    let mut out = vec![0; whole.len() - 1];
    let (len, _) = responder().reply(&q, LEGACY, &mut out).unwrap();
    assert_eq!(out[2], 0x86, "TC");
    assert_eq!(read(&out[..len]).0, vec![address(1), server(1)]);
    // Not even one answer.
    let mut out = vec![0; q.len() + 5];
    assert_eq!(responder().reply(&q, LEGACY, &mut out), None);
    q[5] = 0;
    assert_eq!(reply(&q, LEGACY), None, "no question");
}

/// As with `edge-mdns` 0.9.0: the bit is not read, the reply is multicast.
#[test]
fn unicast_response_bit_still_gets_a_multicast_reply() {
    let plain = reply(&query(&[(TYPE, PTR, 1)]), PORT);
    assert_eq!(plain.as_ref().unwrap().1, Destination::Multicast);
    assert_eq!(reply(&query(&[(TYPE, PTR, 0x8001)]), PORT), plain);
}

/// As with `edge-mdns` 0.9.0: known answers are not read, the reply is not suppressed.
#[test]
fn known_answer_is_still_answered() {
    let mut q = query(&[(TYPE, PTR, 1)]);
    let plain = reply(&q, PORT);
    let known = wire(INSTANCE);
    q[7] = 1;
    q.extend([0xc0, 12, 0, 12, 0, 1, 0, 0, 0, 60, 0, known.len() as u8]);
    q.extend(known);
    assert_eq!(reply(&q, PORT), plain);
    assert!(plain.is_some());
}

#[test]
fn compressed_question_is_read() {
    let mut q = query(&[(TYPE, PTR, 1)]);
    q[5] = 2;
    q.extend(b"\x0bnova-a1b2c3\xc0\x0c\0\x21\0\x01");
    let (message, _) = reply(&q, LEGACY).unwrap();
    let answers = vec![server(1), txt(1), pointer(TYPE, INSTANCE)];
    assert_eq!(read(&message), (answers, vec![address(1)]));
}

#[test]
fn scenario_malformed_packet() {
    let good = query(&[(HOST, A, 1)]);
    for len in 0..good.len() {
        assert_eq!(reply(&good[..len], PORT), None, "cut at {len}");
    }
    let with = |at: usize, byte: u8| {
        let mut q = good.clone();
        q[at] = byte;
        reply(&q, PORT)
    };
    assert_eq!(with(2, 0x08), None, "another opcode");
    assert_eq!(with(3, 0x03), None, "an error");
    assert_eq!(with(5, 2), None, "a question that is not there");
    assert_eq!(with(12, 0x40), None, "a reserved label type");
    // A pointer leads backwards: this one leads forwards, to a name that would be answered.
    let mut q = good[..12].to_vec();
    q.extend([0xc0, 18, 0, 1, 0, 1]);
    q.extend(wire(HOST));
    assert_eq!(reply(&q, PORT), None, "a pointer forwards");
    for name in [
        &[0xc0, 12][..],
        &[0xc0, 14, 0xc0, 12],
        &[1, b'a', 0xc0, 12],
        &[0xc0, 0],
    ] {
        let mut q = good[..12].to_vec();
        q.extend_from_slice(name);
        q.extend([0, 1, 0, 1]);
        assert_eq!(reply(&q, PORT), None, "{name:?}");
    }
}

/// Nothing is sent to a response, even one that asks for our name, so two units cannot answer each
/// other.
#[test]
fn scenario_response_from_another_unit() {
    let mut q = query(&[(HOST, A, 1)]);
    q[2] = 0x84;
    assert_eq!(reply(&q, PORT), None);
    assert_eq!(reply(&q, LEGACY), None);
    let mut out = [0; 1024];
    let len = responder().announcement(&mut out).unwrap();
    assert_eq!(reply(&out[..len], PORT), None, "our own announcement");
}

#[test]
fn hostname_must_be_a_label() {
    assert!(Responder::new("", IP).is_none());
    assert!(Responder::new(&"a".repeat(64), IP).is_none());
    let mut out = [0; 512];
    let longest = Responder::new(&"a".repeat(63), IP).unwrap();
    assert!(longest.announcement(&mut out).is_some(), "fits any buffer");
}

/// A name, or a pointer to anywhere near the start.
fn piece() -> impl Strategy<Value = Vec<u8>> {
    prop_oneof![
        prop::sample::select(vec![HOST, TYPE, INSTANCE, ENUMERATION, "other.local"]).prop_map(wire),
        (0u8..60).prop_map(|to| vec![0xc0, to]),
        prop::collection::vec(any::<u8>(), 0..12),
    ]
}

proptest! {
    /// Any datagram gets no reply, or one that reads back, that is itself a response and that
    /// has each record at most once.
    #[test]
    fn any_datagram_gets_at_most_one_sound_reply(
        count in 0u8..5,
        body in prop::collection::vec((piece(), any::<[u8; 4]>()), 0..5),
        legacy: bool,
        room in 0usize..600,
    ) {
        let mut q = vec![0, 0, 0, 0, 0, count, 0, 0, 0, 0, 0, 0];
        for (name, rest) in body {
            q.extend(name);
            q.extend(rest);
        }
        let port = if legacy { LEGACY } else { PORT };
        let mut out = vec![0; room];
        if let Some((len, _)) = responder().reply(&q, port, &mut out) {
            let out = &out[..len];
            prop_assert_eq!(reply(out, port), None);
            let (answers, additional) = read(out);
            prop_assert!(!answers.is_empty());
            let all: Vec<_> = answers.iter().chain(&additional).collect();
            for (i, record) in all.iter().enumerate() {
                prop_assert!(!all[..i].contains(record));
            }
        }
    }

    #[test]
    fn arbitrary_bytes_never_panic(q in prop::collection::vec(any::<u8>(), 0..1100), port: u16) {
        let _ = reply(&q, port);
    }
}
