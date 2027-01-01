//! `minimq` over an encrypted connection, as the MQTT session of the firmware uses it: `poll()` is in a
//! `select` and dropped at any wait, in a read, and in the write and the flush of its PINGREQ
//! (`m6-mqtt-tls` 0.1, facts C3 and C4). The network moves one byte at a time.

mod common;

use std::cell::RefCell;
use std::collections::VecDeque;
use std::convert::Infallible;
use std::future::{poll_fn, Future};
use std::pin::pin;
use std::task::{Context, Poll, Waker};

use common::certificates::NOW;
use common::server::{records, Session as Tls, DATA};
use common::{block_on, same_random, Setup, HOST};
use embassy_time::{Duration, MockDriver};
use minimq::{ConfigBuilder, Connection, Protocol, Publication, Session, TopicFilter};
use tls_client::{authority, TlsConnection, Trust, Verifier};

const KEEPALIVE_S: u16 = 30;
/// Simulated time between two dropped calls.
const STEP: Duration = Duration::from_millis(10);

/// The broker and the network to it. It always has a message more to send.
struct Broker<'s> {
    setup: &'s Setup,
    v5: bool,
    tls: Option<Tls>,
    to_client: VecDeque<u8>,
    from_client: Vec<u8>,
    /// What the client said, decrypted, up to the last whole packet.
    said: Vec<u8>,
    subscribed: bool,
    sent: u32,
    published: Vec<Vec<u8>>,
    pings: u32,
    /// The call that waits. Each one does, once.
    waiting: Option<Call>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Call {
    Read,
    Write,
    Flush,
}

fn packet(kind: u8, body: &[u8]) -> Vec<u8> {
    assert!(body.len() < 128);
    [&[kind, body.len() as u8], body].concat()
}

impl Broker<'_> {
    fn say(&mut self, data: &[u8]) {
        let tls = self.tls.as_mut().unwrap();
        tls.seal(DATA, data);
        self.to_client.extend(tls.out.drain(..));
    }

    fn next(&mut self) -> Vec<u8> {
        self.sent += 1;
        let properties = if self.v5 { &[0][..] } else { &[] };
        let body = [b"\0\x02in", properties, &self.sent.to_be_bytes()].concat();
        packet(0x30, &body)
    }

    /// The next messages: one, two in a record, or one over two records.
    fn say_more(&mut self) {
        let mut data = self.next();
        match self.sent % 3 {
            0 => {}
            1 => data.extend(self.next()),
            _ => {
                let end = data.split_off(5);
                self.say(&data);
                data = end;
            }
        }
        self.say(&data);
    }

    fn receive(&mut self, bytes: &[u8]) {
        self.from_client.extend(bytes);
        for record in records(&self.from_client) {
            self.from_client.drain(..record.len());
            let Some(tls) = &mut self.tls else {
                let mut tls = Tls::new(&record[5..]);
                self.setup.answer(&mut tls);
                self.to_client.extend(tls.out.drain(..));
                self.tls = Some(tls);
                continue;
            };
            if let Some((kind, data)) = tls.read(&record) {
                assert_eq!(kind, DATA);
                self.said.extend(data);
            }
        }
        while self.said.len() >= 2 && self.said.len() >= 2 + usize::from(self.said[1]) {
            assert!(self.said[1] < 128);
            let rest = self.said.split_off(2 + usize::from(self.said[1]));
            let said = core::mem::replace(&mut self.said, rest);
            self.answer(said[0], &said[2..]);
        }
    }

    fn answer(&mut self, kind: u8, body: &[u8]) {
        let no_properties = if self.v5 { &[0][..] } else { &[] };
        match kind {
            0x10 => self.say(&packet(0x20, &[&[0, 0], no_properties].concat())),
            0x82 => {
                let granted = [&body[..2], no_properties, &[0]].concat();
                self.say(&packet(0x90, &granted));
                self.subscribed = true;
            }
            // A topic of three letters.
            0x30 => self
                .published
                .push(body[5 + no_properties.len()..].to_vec()),
            0xc0 => {
                self.pings += 1;
                self.say(&packet(0xd0, &[]));
            }
            _ => panic!("packet {kind:02x}"),
        }
    }
}

struct Socket<'b, 's>(&'b RefCell<Broker<'s>>);

impl Socket<'_, '_> {
    /// One wait for each call, also when the one before was dropped.
    async fn wait(&self, call: Call) {
        poll_fn(|_| {
            let mut broker = self.0.borrow_mut();
            if broker.waiting == Some(call) {
                broker.waiting = None;
                Poll::Ready(())
            } else {
                broker.waiting = Some(call);
                Poll::Pending
            }
        })
        .await;
    }
}

impl embedded_io_async::ErrorType for Socket<'_, '_> {
    type Error = Infallible;
}

impl embedded_io_async::Read for Socket<'_, '_> {
    async fn read(&mut self, buf: &mut [u8]) -> Result<usize, Infallible> {
        self.wait(Call::Read).await;
        let mut broker = self.0.borrow_mut();
        if broker.to_client.is_empty() {
            assert!(broker.subscribed, "nothing to answer");
            broker.say_more();
        }
        buf[0] = broker.to_client.pop_front().unwrap();
        Ok(1)
    }
}

impl embedded_io_async::Write for Socket<'_, '_> {
    async fn write(&mut self, buf: &[u8]) -> Result<usize, Infallible> {
        self.wait(Call::Write).await;
        self.0.borrow_mut().receive(&buf[..1]);
        Ok(1)
    }

    async fn flush(&mut self) -> Result<(), Infallible> {
        self.wait(Call::Flush).await;
        Ok(())
    }
}

fn session(protocol: Protocol) {
    let setup = Setup::good();
    let broker = RefCell::new(Broker {
        setup: &setup,
        v5: protocol == Protocol::V5,
        tls: None,
        to_client: VecDeque::new(),
        from_client: Vec::new(),
        said: Vec::new(),
        subscribed: false,
        sent: 0,
        published: Vec::new(),
        pings: 0,
        waiting: None,
    });
    let der = setup.authorities[0][..].into();
    let trust = Trust {
        authorities: &[authority(&der).unwrap()],
        certificate: None,
    };
    let mut verifier = Verifier::new(HOST, trust).unwrap();
    let (mut reception, mut emission) = ([0; 6144], [0; 1024]);
    let mut tls = TlsConnection::new(Socket(&broker), &mut reception, &mut emission);
    block_on(tls.open(&mut verifier, Some(NOW), same_random)).unwrap();

    let mut storage = [0; 1024];
    let config = ConfigBuilder::from_buffer(&mut storage, 512).unwrap();
    let config = config.client_id("nova").unwrap();
    let config = config.keepalive_interval(KEEPALIVE_S).protocol(protocol);
    let mut client = Session::new(config);
    let mut mqtt: Connection<'_, '_, _> = block_on(client.connect(tls)).unwrap();
    block_on(mqtt.subscribe(&[TopicFilter::new("in")], &[])).unwrap();

    let mut received = Vec::new();
    let mut dropped = Vec::new();
    // Publishes for a while, then none until the keepalive has gone out twice. Each time in between,
    // `poll()` is dropped at its first wait.
    let mut published = Vec::new();
    for step in 0..8000_u32 {
        let message = {
            let mut poll = pin!(mqtt.poll());
            poll.as_mut().poll(&mut Context::from_waker(Waker::noop()))
        };
        match message {
            Poll::Ready(Ok(Some(message))) => {
                assert_eq!(message.topic(), "in");
                let payload = message.payload().try_into().unwrap();
                received.push(u32::from_be_bytes(payload));
            }
            Poll::Ready(Ok(None)) => {}
            Poll::Ready(Err(error)) => panic!("step {step}: {error:?}"),
            Poll::Pending => dropped.extend(broker.borrow().waiting),
        }
        if step < 2000 && step % 7 == 0 {
            let payload = step.to_be_bytes().repeat(1 + step as usize % 9);
            block_on(mqtt.publish(Publication::new("out", &payload[..]))).unwrap();
            published.push(payload);
        }
        MockDriver::get().advance(STEP);
    }
    let broker = broker.borrow();
    assert!(received.len() > 50, "{}", received.len());
    assert!(received.iter().copied().eq(1..=received.len() as u32));
    // At most what was on its way.
    assert!(broker.sent - received.len() as u32 <= 3);
    assert_eq!(broker.published, published);
    assert_eq!(broker.pings, 2);
    let count = |call| dropped.iter().filter(|one| **one == call).count();
    assert!(count(Call::Read) > 1000);
    // Nothing here is acknowledged, so `poll()` writes the two PINGREQ alone: a record of 24 bytes each,
    // dropped at every byte, and at its flush.
    assert_eq!((count(Call::Write), count(Call::Flush)), (48, 2));
}

/// One test, since the simulated clock is the whole program's.
#[test]
fn polls_dropped_at_any_wait() {
    session(Protocol::V5);
    session(Protocol::V3_1_1 {
        clean_session: true,
    });
}
