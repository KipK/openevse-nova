//! The language packs between the requests and the flash (change `m6-language-packs`, design D2, D7).
//! Core 0 only, everything on the heap.
//!
//! | State | Owner |
//! |---|---|
//! | The list | the `config` task, in its [`Keeper`]; a copy is published in the [`Place`] after the start's read and after each call, before the call is answered |
//! | One flash call | whoever holds the turn, from [`Place::call`] to its answer; the `config` task while it makes it |
//! | The buffer of a call | goes with the call by value and comes back with the answer |
//! | The additions of the last hour | the [`Place`], lost at a restart |
//!
//! The turn is for one call and given in the order it was asked: two readers and a download mix, and
//! each waits for one call of each other at most. A call is always waited for to its end, outside of any
//! `select` or time limit. Should its future be dropped all the same, the call is made, and its answer,
//! which has another number, reaches nobody.
//!
//! Reboot: the list is read again once the control loop runs, one read per turn of the `config` task.
//! Until then nothing is published, which is not "none".

use core::cell::{Cell, RefCell};
use core::sync::atomic::Ordering;

use alloc::boxed::Box;
use alloc::vec::Vec;
use api::languages::HourLimit;
use embassy_futures::{block_on, yield_now};
use embassy_sync::blocking_mutex::raw::NoopRawMutex;
use embassy_sync::channel::Channel;
use embassy_sync::semaphore::{FairSemaphore, Semaphore};
use embassy_sync::signal::Signal;
use evse_core::language::{PACKS_KEPT, PackCode};
use log::{info, warn};
use nvs_map::{
    Addition, FLASH_SECTOR, Pack, PackArea, PackOp, PackPlaces, PackRef, PackScan, PackSource,
    Packs,
};

use crate::config_task::{CONFIG_WAKE, OP_IN_FLIGHT, OPS_RUN};
use crate::http::{split_version, try_buffer};
use crate::net::{AP_HTTP_TASKS, STA_HTTP_TASKS};
use crate::shared::CORE1_ALIVE;
use crate::storage::Records;

/// What the requests see.
pub struct Place {
    /// The data partition can hold packs. Without, none is kept.
    pub storage: bool,
    pub additions: Cell<HourLimit>,
    listed: RefCell<Option<Packs>>,
    /// One permit. Every connection can wait for it.
    turn: FairSemaphore<NoopRawMutex, { STA_HTTP_TASKS + AP_HTTP_TASKS }>,
    number: Cell<u32>,
    call: Channel<NoopRawMutex, (u32, PackOp), 1>,
    answer: Signal<NoopRawMutex, (u32, PackOp, bool)>,
}

/// The side of the `config` task.
pub struct Keeper {
    place: &'static Place,
    state: State,
}

enum State {
    /// Not read yet; `None`: no place for packs, or no flash.
    Start(Option<PackArea>),
    Reading(PackScan, Vec<u8>),
    Kept(Packs),
}

/// `info.build` of this image.
pub fn build() -> &'static str {
    split_version(crate::NOVA_VERSION).1
}

pub fn init(area: Option<PackArea>) -> Box<Keeper> {
    let place = Box::leak(Box::new(Place {
        storage: area.is_some(),
        additions: Cell::default(),
        listed: RefCell::new(None),
        turn: FairSemaphore::new(1),
        number: Cell::new(0),
        call: Channel::new(),
        answer: Signal::new(),
    }));
    Box::new(Keeper {
        place,
        state: State::Start(area),
    })
}

impl Place {
    /// `each` of the packs kept; `None` until they were read.
    pub fn kept<T>(
        &self,
        each: impl Fn(PackRef, &Pack) -> T,
    ) -> Option<heapless::Vec<T, PACKS_KEPT>> {
        let listed = self.listed.borrow();
        if self.storage && listed.is_none() {
            return None;
        }
        let mut kept = heapless::Vec::new();
        for (at, pack) in listed.iter().flat_map(Packs::kept) {
            // Cannot fail: no more are listed.
            let _ = kept.push(each(at, pack));
        }
        Some(kept)
    }

    /// See [`Packs::addition`].
    pub fn addition(&self, code: PackCode, len: u32) -> Option<Addition> {
        let listed = self.listed.borrow();
        listed
            .as_ref()?
            .addition(code, build(), PackSource::Site, len)
    }

    /// See [`Packs::removal`].
    pub fn removal(&self, code: PackCode) -> PackPlaces {
        let listed = self.listed.borrow();
        listed
            .as_ref()
            .map(|packs| packs.removal(code))
            .unwrap_or_default()
    }

    /// One flash call, and whether it did what was asked (module doc).
    pub async fn call(&self, op: PackOp) -> (PackOp, bool) {
        let Ok(_turn) = self.turn.acquire(1).await else {
            return (op, false);
        };
        let number = self.number.get().wrapping_add(1);
        self.number.set(number);
        self.call.send((number, op)).await;
        CONFIG_WAKE.signal(());
        loop {
            let (answered, op, ok) = self.answer.wait().await;
            if answered == number {
                return (op, ok);
            }
        }
    }
}

impl Keeper {
    pub fn place(&self) -> &'static Place {
        self.place
    }

    /// One flash call, if the start has one to make or a request waits for one; `false` when not.
    pub async fn turn(&mut self, map: Option<&mut Records>) -> bool {
        if let State::Kept(packs) = &mut self.state {
            let Ok((number, mut op)) = self.place.call.try_receive() else {
                return false;
            };
            // For the restart wait, as a store.
            let changes = !matches!(op, PackOp::Read { .. } | PackOp::ReadBack { .. });
            if changes {
                OPS_RUN.fetch_add(1, Ordering::AcqRel);
                OP_IN_FLIGHT.store(true, Ordering::Release);
            }
            let ok = match map {
                Some(map) => packs.perform(&mut map.outside(), &mut op).await,
                None => false,
            };
            if changes {
                OP_IN_FLIGHT.store(false, Ordering::Release);
                // Before the answer: a pack said to be stored can be read.
                self.place.listed.replace(Some(packs.clone()));
                if !ok {
                    warn!("languages: a flash call failed");
                }
            }
            self.place.answer.signal((number, op, ok));
            return true;
        }
        let Some(map) = map.filter(|_| CORE1_ALIVE.load(Ordering::Acquire) != 0) else {
            return false;
        };
        let read = self.read(map);
        if read {
            // A read of the flash never waits, and they follow one another.
            yield_now().await;
        }
        read
    }

    /// One read of the start. Not awaited by the caller, whose future is static memory.
    #[inline(never)]
    fn read(&mut self, map: &mut Records) -> bool {
        match &mut self.state {
            State::Start(area) => {
                let Some(area) = *area else {
                    return false;
                };
                // Without memory: again at the next turn.
                let Some(block) = try_buffer(FLASH_SECTOR) else {
                    return false;
                };
                self.state = State::Reading(PackScan::new(area), block);
            }
            State::Reading(scan, block) => {
                if block_on(scan.step(&mut map.outside(), block)) != Ok(true) {
                    self.listed();
                }
            }
            State::Kept(_) => return false,
        }
        true
    }

    /// Everything was read.
    fn listed(&mut self) {
        let State::Reading(scan, _) = core::mem::replace(&mut self.state, State::Start(None))
        else {
            return;
        };
        let packs = scan.finish(build());
        info!("languages: {} kept", packs.kept().count());
        self.place.listed.replace(Some(packs.clone()));
        self.state = State::Kept(packs);
    }
}
