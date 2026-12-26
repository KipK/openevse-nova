//! The mDNS responder's answers (change `own-mdns-responder`, design D1 to D4; spec `network` "mDNS
//! announces the hostname"): one host, `<hostname>.local`, and one `_http._tcp` service on port 80
//! named after it. Pure and total over arbitrary bytes, no allocator; the socket is the firmware's
//! (`firmware/esp32/src/mdns.rs`).
//!
//! It answers what `edge-mdns` 0.9.0 answered for the same host and service: a question selects
//! records by its name alone (its type, its class and the unicast-response bit are not read), the
//! known answers of a query are not read either, and every reply to port 5353 is multicast.
//!
//! Bounded: a query gets one reply at most, each of the five records is in it at most once, and a
//! datagram that is itself a response gets nothing, so two responders cannot answer each other.

/// The mDNS port. A query from any other port is a legacy one (RFC 6762 section 6.7): its reply
/// goes back to its sender alone.
pub const PORT: u16 = 5353;
/// TTL of the records. Short, so a unit that leaves the network is forgotten quickly.
const TTL_S: [u8; 4] = 60u32.to_be_bytes();

const HEADER: usize = 12;
/// A name in wire form, final zero included (RFC 1035 section 2.3.4).
const MAX_NAME: usize = 255;
const MAX_LABEL: usize = 63;
const LOCAL_ROOT: &[u8] = b"\x05local\0";

/// Where a reply goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Destination {
    /// 224.0.0.251, port 5353.
    Multicast,
    /// The address and port that the query came from.
    Sender,
}

/// The names of the records. Each is a few labels followed by its parent's name (`part`).
#[derive(Clone, Copy)]
enum Name {
    Local,
    Host,
    ServiceType,
    Instance,
    Enumeration,
}

impl Name {
    const COUNT: usize = 5;
}

#[derive(Clone, Copy)]
enum Data {
    Address,
    Server,
    Text,
    Pointer(Name),
}

struct Record {
    owner: Name,
    data: Data,
}

/// In the order of an announcement. A set of records is a bit mask over this table.
const RECORDS: [Record; 5] = [
    Record {
        owner: Name::Host,
        data: Data::Address,
    },
    Record {
        owner: Name::Instance,
        data: Data::Server,
    },
    Record {
        owner: Name::Instance,
        data: Data::Text,
    },
    Record {
        owner: Name::Enumeration,
        data: Data::Pointer(Name::ServiceType),
    },
    Record {
        owner: Name::ServiceType,
        data: Data::Pointer(Name::Instance),
    },
];
const ADDRESS: u8 = 1 << 0;
const SERVER: u8 = 1 << 1;
const TEXT: u8 = 1 << 2;
const SERVICE: u8 = 1 << 4;
const ALL: u8 = (1 << RECORDS.len()) - 1;

/// What the unit answers for: its hostname, as a wire label, and its address.
pub struct Responder {
    label: [u8; MAX_LABEL + 1],
    label_len: usize,
    address: [u8; 4],
}

impl Responder {
    /// `None` when `hostname` cannot be a DNS label (empty, or over 63 bytes).
    pub fn new(hostname: &str, address: [u8; 4]) -> Option<Self> {
        let len = hostname.len();
        if len == 0 || len > MAX_LABEL {
            return None;
        }
        let mut label = [0; MAX_LABEL + 1];
        label[0] = len as u8;
        label[1..=len].copy_from_slice(hostname.as_bytes());
        Some(Self {
            label,
            label_len: len + 1,
            address,
        })
    }

    /// Every record, to multicast once when the address is new. `None` when `out` is too short.
    pub fn announcement(&self, out: &mut [u8]) -> Option<usize> {
        self.message([0; 2], &[], 0, ALL, out)
    }

    /// The reply to one datagram received from `source_port`, written into `out`, or `None` when
    /// nothing is sent: not a query, one that does not parse, or one about other names.
    pub fn reply(
        &self,
        query: &[u8],
        source_port: u16,
        out: &mut [u8],
    ) -> Option<(usize, Destination)> {
        // QR and opcode, then rcode: a standard query has zeros. AA, TC, RD and the rest are free.
        if query.get(2)? & 0xf8 != 0 || query.get(3)? & 0x0f != 0 {
            return None;
        }
        let count = u16::from_be_bytes([*query.get(4)?, *query.get(5)?]);
        let mut answers = 0;
        let mut at = HEADER;
        let mut name = [0; MAX_NAME];
        for _ in 0..count {
            let (len, next) = read_name(query, at, &mut name)?;
            at = next + 4; // type and class
            if at > query.len() {
                return None;
            }
            let name = name.get(..len)?;
            for (i, record) in RECORDS.iter().enumerate() {
                if self.is(record.owner, name) {
                    answers |= 1 << i;
                }
            }
        }
        if answers == 0 {
            return None;
        }
        if source_port == PORT {
            let len = self.message([0; 2], &[], 0, answers, out)?;
            return Some((len, Destination::Multicast));
        }
        // A legacy querier matches the reply on its identifier and questions. The questions are
        // copied as they are: their compression pointers lead to the same offsets in the reply.
        let id = [*query.first()?, *query.get(1)?];
        let len = self.message(id, query.get(HEADER..at)?, count, answers, out)?;
        Some((len, Destination::Sender))
    }

    /// A reply with the records of `answers`, then the records a peer asks for next (RFC 6763
    /// section 12). Only a reply that repeats questions can lack room: it is then cut (TC), and
    /// `None` when not even one answer fits.
    fn message(
        &self,
        id: [u8; 2],
        questions: &[u8],
        question_count: u16,
        answers: u8,
        out: &mut [u8],
    ) -> Option<usize> {
        let mut additional = 0;
        if answers & SERVICE != 0 {
            additional |= SERVER | TEXT;
        }
        if (answers | additional) & SERVER != 0 {
            additional |= ADDRESS;
        }
        additional &= !answers;

        let legacy = question_count != 0;
        let mut w = Writer {
            out,
            len: 0,
            offsets: [0; Name::COUNT],
        };
        w.put(&[0; HEADER])?;
        w.put(questions)?;
        let answered = self.records(&mut w, answers, legacy);
        if answered == 0 {
            return None;
        }
        let cut = u32::from(answered) != answers.count_ones();
        let added = if cut {
            0
        } else {
            // In two steps, for the order SRV, TXT, A of `edge-mdns`.
            self.records(&mut w, additional & !ADDRESS, legacy)
                + self.records(&mut w, additional & ADDRESS, legacy)
        };
        let [qd, qd_low] = question_count.to_be_bytes();
        // QR and AA, and TC when cut.
        let flags = if cut { 0x86 } else { 0x84 };
        let header = [
            id[0], id[1], flags, 0, qd, qd_low, 0, answered, 0, 0, 0, added,
        ];
        w.out.get_mut(..HEADER)?.copy_from_slice(&header);
        Some(w.len)
    }

    /// Write the records of `set` until one does not fit; how many are written.
    fn records(&self, w: &mut Writer, set: u8, legacy: bool) -> u8 {
        let mut written = 0;
        for (i, record) in RECORDS.iter().enumerate() {
            if set & (1 << i) == 0 {
                continue;
            }
            let start = w.len;
            if self.record(w, record, legacy).is_none() {
                w.len = start;
                break;
            }
            written += 1;
        }
        written
    }

    fn record(&self, w: &mut Writer, record: &Record, legacy: bool) -> Option<()> {
        self.name(w, record.owner)?;
        let (kind, unique) = match record.data {
            Data::Address => (1, true),
            Data::Server => (33, true),
            Data::Text => (16, true),
            // Other units answer for the service type too.
            Data::Pointer(_) => (12, false),
        };
        // The cache-flush bit of a record that only this unit has; never in a legacy reply
        // (RFC 6762 section 10.2).
        let class = if unique && !legacy { 0x80 } else { 0 };
        w.put(&[0, kind, class, 1])?;
        w.put(&TTL_S)?;
        w.put(&[0; 2])?;
        let start = w.len;
        match record.data {
            Data::Address => w.put(&self.address)?,
            Data::Server => {
                // Priority 0, weight 0, port 80; the target is never compressed (RFC 2782).
                w.put(&[0, 0, 0, 0, 0, 80])?;
                w.put(self.label())?;
                w.put(LOCAL_ROOT)?;
            }
            Data::Text => w.put(b"\x06path=/")?,
            Data::Pointer(target) => self.name(w, target)?,
        }
        let len = (w.len - start) as u16;
        w.out
            .get_mut(start - 2..start)?
            .copy_from_slice(&len.to_be_bytes());
        Some(())
    }

    /// Write `name`, with a pointer to the longest ending that the message already has.
    fn name(&self, w: &mut Writer, name: Name) -> Option<()> {
        let mut next = Some(name);
        while let Some(name) = next {
            let offset = w.offsets.get_mut(name as usize)?;
            if *offset != 0 {
                let [high, low] = offset.to_be_bytes();
                return w.put(&[0xc0 | high, low]);
            }
            // A pointer holds 14 bits. A later name is then written in full.
            if w.len < 0x4000 {
                *offset = w.len as u16;
            }
            let (labels, parent) = self.part(name);
            w.put(labels)?;
            next = parent;
        }
        Some(())
    }

    /// Whether `wire`, a name in uncompressed wire form, is `name`, whatever the case.
    fn is(&self, name: Name, mut wire: &[u8]) -> bool {
        let mut next = Some(name);
        while let Some(name) = next {
            let (labels, parent) = self.part(name);
            match wire.split_at_checked(labels.len()) {
                // A length byte is at most 63, which is no letter.
                Some((head, tail)) if head.eq_ignore_ascii_case(labels) => wire = tail,
                _ => return false,
            }
            next = parent;
        }
        wire.is_empty()
    }

    fn part(&self, name: Name) -> (&[u8], Option<Name>) {
        match name {
            Name::Local => (LOCAL_ROOT, None),
            Name::Host => (self.label(), Some(Name::Local)),
            Name::ServiceType => (b"\x05_http\x04_tcp", Some(Name::Local)),
            Name::Instance => (self.label(), Some(Name::ServiceType)),
            Name::Enumeration => (b"\x09_services\x07_dns-sd\x04_udp", Some(Name::Local)),
        }
    }

    fn label(&self) -> &[u8] {
        self.label.get(..self.label_len).unwrap_or_default()
    }
}

/// The message under construction, and where it has each name (0: not yet).
struct Writer<'a> {
    out: &'a mut [u8],
    len: usize,
    offsets: [u16; Name::COUNT],
}

impl Writer<'_> {
    fn put(&mut self, bytes: &[u8]) -> Option<()> {
        let end = self.len + bytes.len();
        self.out.get_mut(self.len..end)?.copy_from_slice(bytes);
        self.len = end;
        Some(())
    }
}

/// Read the name at `at` into `name`, uncompressed: its length, and the offset after it in
/// `message`. A pointer must lead before everything read so far, so a loop is an error.
fn read_name(message: &[u8], mut at: usize, name: &mut [u8; MAX_NAME]) -> Option<(usize, usize)> {
    let mut len = 0;
    let mut after = None;
    let mut limit = at;
    loop {
        let size = *message.get(at)?;
        match size {
            0..=63 => {
                let label = message.get(at..at + 1 + usize::from(size))?;
                name.get_mut(len..len + label.len())?.copy_from_slice(label);
                len += label.len();
                at += label.len();
                if size == 0 {
                    return Some((len, after.unwrap_or(at)));
                }
            }
            0xc0.. => {
                let target = usize::from(size & 0x3f) << 8 | usize::from(*message.get(at + 1)?);
                if target < HEADER || target >= limit {
                    return None;
                }
                after = after.or(Some(at + 2));
                limit = target;
                at = target;
            }
            _ => return None,
        }
    }
}

#[cfg(test)]
mod tests;
