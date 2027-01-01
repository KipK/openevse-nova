//! The place for one flash call of the language packs (change `m6-language-packs`, design D7), on
//! the heap as the update's mailbox. Probe of task 3.1: the `config` task's side only, nothing puts
//! a call in it yet.

use alloc::boxed::Box;

use embassy_sync::blocking_mutex::raw::NoopRawMutex;
use embassy_sync::channel::Channel;
use embassy_sync::mutex::Mutex;
use embassy_sync::signal::Signal;
use nvs_map::{PackOp, Packs};

use crate::storage::Records;

/// Core 0 only.
pub struct Place {
    call: Channel<NoopRawMutex, PackOp, 1>,
    answer: Signal<NoopRawMutex, (PackOp, bool)>,
    /// `None` until the start has read them.
    list: Mutex<NoopRawMutex, Option<Packs>>,
}

pub fn init() -> &'static Place {
    Box::leak(Box::new(Place {
        call: Channel::new(),
        answer: Signal::new(),
        list: Mutex::new(None),
    }))
}

impl Place {
    /// The `config` task: makes the call that waits; `false` when none does.
    pub async fn perform(&self, map: Option<&mut Records>) -> bool {
        let Ok(mut op) = self.call.try_receive() else {
            return false;
        };
        let ok = match (map, self.list.lock().await.as_mut()) {
            (Some(map), Some(list)) => list.perform(&mut map.outside(), &mut op).await,
            _ => false,
        };
        self.answer.signal((op, ok));
        true
    }
}
