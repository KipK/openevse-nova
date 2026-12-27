//! OpenEVSE RAPI codec and link: `no_std`, no allocator, bounded buffers.
//!
//! The codec has three independent parts, pure and stateless apart from the line buffer:
//! - [`encode`]: `Command` + `SeqId` -> checksummed [`Frame`];
//! - [`LineReader`]: bytes -> complete `$...^XK` lines ([`RxGate`] in front of it when the
//!   receive path can lose bytes);
//! - [`decode`]: line -> [`Inbound`] (reply or async event), then [`typed`] parsers
//!   for the payload of each reply.
//!
//! Link management (one command in flight, timeouts, resync, heartbeat, the controller
//! snapshot and target reconciliation) is the stateful, sans-IO [`link`] module, built on
//! these parts.
// Cargo `[lints]` do not reach doctests (design D13).
#![doc(test(attr(deny(unsafe_code))))]
#![no_std]

// The unit tests of the installer path include the integration tests' harness, written for a
// std crate that names this one `rapi`.
#[cfg(test)]
extern crate self as rapi;
#[cfg(test)]
#[macro_use]
extern crate std;

mod command;
mod console;
mod decode;
mod frame;
mod gate;
mod installer;
pub mod link;
mod reader;
pub mod typed;

pub use command::{Command, Feature};
pub use console::{ConsoleCommand, ConsoleHint, ConsoleRead, ConsoleRefusal};
pub use decode::{
    correlate, decode, BootEvent, Correlation, DecodeError, Event, Inbound, Reply, ReplyKind,
    StateEvent,
};
pub use frame::{checksum, encode, EncodeError, Frame, SeqId, MAX_FRAME_LEN, MAX_FRAME_TOKENS};
pub use gate::{GateReport, RxGate};
pub use installer::{DisplayType, InstallerCommand, InstallerGrant, ServiceLevel};
pub use reader::{LineReader, LINE_CAP};
