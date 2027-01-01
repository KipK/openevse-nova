//! The `ConfigManager` over a `BTreeMap` flash, for the tests of the installer record's jobs
//! (`shedding.rs`, `solar.rs`).
use std::collections::BTreeMap;

use config::{Completion, ConfigManager, Op, OpResult, RecordKey, StageError, Step};

use super::{credentials_bytes, user_bytes};

pub const DEVICE_ID: [u8; 3] = [1, 2, 3];

pub type Flash = BTreeMap<u8, Vec<u8>>;

pub fn load(flash: &Flash) -> ConfigManager {
    let keys: Vec<(RecordKey, &[u8])> = flash
        .iter()
        .map(|(k, b)| (RecordKey::from_u8(*k).expect("known key"), b.as_slice()))
        .collect();
    ConfigManager::load(&keys, DEVICE_ID)
}

/// A claimed unit, user Normal at 16000 mA, with this installer record.
pub fn unit(installer: &[u8]) -> Flash {
    Flash::from([
        (1, user_bytes(false, 16_000, None)),
        (2, installer.to_vec()),
        (4, credentials_bytes(1, 2)),
    ])
}

pub fn damaged(mut bytes: Vec<u8>) -> Vec<u8> {
    let mid = bytes.len() / 2;
    bytes[mid] ^= 1;
    bytes
}

/// The writer of the `config` task: performs each step on a `BTreeMap` flash.
pub struct Rig {
    pub flash: Flash,
    pub m: ConfigManager,
    pub now: u64,
    pub failing: bool,
    pub completions: Vec<Completion>,
    pub ops: Vec<RecordKey>,
}

impl Rig {
    pub fn boot(flash: Flash) -> Rig {
        Rig {
            m: load(&flash),
            flash,
            now: 0,
            failing: false,
            completions: Vec::new(),
            ops: Vec::new(),
        }
    }

    pub fn marked(flash: Flash) -> Rig {
        let mut r = Rig::boot(flash);
        r.m.image_confirmed();
        r
    }

    pub fn start(&mut self) -> Op {
        match self.m.poll_write(self.now) {
            Some(Step::Run(op)) => op,
            other => panic!("expected an operation, got {other:?}"),
        }
    }

    pub fn complete(&mut self, op: &Op) {
        let key = op.key();
        // Only the installer record fails.
        let ok = !(self.failing && key == RecordKey::Installer);
        if ok {
            match op {
                Op::Write { bytes, .. } => self.flash.insert(key as u8, bytes.to_vec()),
                Op::Erase { .. } => self.flash.remove(&(key as u8)),
            };
        }
        self.ops.push(key);
        self.completions
            .extend(self.m.done(self.now, key, OpResult::unlatched(ok)));
    }

    pub fn flush(&mut self) {
        for _ in 0..100 {
            match self.m.poll_write(self.now) {
                Some(Step::History(op)) => panic!("no history here: {op:?}"),
                Some(Step::Certificate(op)) => panic!("no certificate here: {op:?}"),
                None => return,
                Some(Step::Report(c)) => self.completions.push(c),
                Some(Step::Run(op)) => self.complete(&op),
            }
        }
        panic!("the writer loop did not settle");
    }

    pub fn stage_limits(&mut self, max_ma: u32, phases: u8) -> Result<(), StageError> {
        self.m.stage_installer(self.now, max_ma, phases).map(|_| ())
    }

    pub fn installer(&self) -> &[u8] {
        &self.flash[&2]
    }
}
