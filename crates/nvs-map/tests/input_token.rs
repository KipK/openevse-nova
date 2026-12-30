//! The verifier of the input token through the map (change `m3-http-inputs`, task 1.3, design D3,
//! I4): no cut of a store, no flipped bit and no later collection gives a retired token back. L1, on
//! `RamFlash`, with the manager of `config` as the writer and the reader.
use core::future::Future;
use core::pin::pin;
use core::task::{Context, Poll, Waker};

use config::{
    encode, Completion, ConfigManager, InputVerifier, PinStatus, Record, RecordKey, RecordStatus,
    Step, NVS_SECTOR_SIZE,
};
use embedded_storage_async::nor_flash::{ErrorType, MultiwriteNorFlash, NorFlash, ReadNorFlash};
use nvs_map::{map_code, RamFlash, RamFlashError, RecordMap};

const PAGE: usize = NVS_SECTOR_SIZE;
const LEN: usize = 5 * PAGE;
const TOKEN: RecordKey = RecordKey::InputToken;
const CREDENTIALS: &[u8] = include_bytes!("../../config/tests/golden/credentials_80.bin");

/// `RamFlash` that refuses every read once this many writes and erases were made (core 1 stopped
/// answering).
struct Refusing {
    ram: RamFlash<Vec<u8>>,
    reads_until: Option<u32>,
}

impl Refusing {
    fn calls(&self) -> u32 {
        self.ram.stats().writes + self.ram.stats().erases
    }
}

impl ErrorType for Refusing {
    type Error = RamFlashError;
}

impl ReadNorFlash for Refusing {
    const READ_SIZE: usize = <RamFlash<Vec<u8>> as ReadNorFlash>::READ_SIZE;

    async fn read(&mut self, offset: u32, bytes: &mut [u8]) -> Result<(), RamFlashError> {
        if self.reads_until.is_some_and(|calls| self.calls() >= calls) {
            return Err(RamFlashError::Injected);
        }
        self.ram.read(offset, bytes).await
    }

    fn capacity(&self) -> usize {
        self.ram.capacity()
    }
}

impl NorFlash for Refusing {
    const WRITE_SIZE: usize = <RamFlash<Vec<u8>> as NorFlash>::WRITE_SIZE;
    const ERASE_SIZE: usize = <RamFlash<Vec<u8>> as NorFlash>::ERASE_SIZE;

    async fn write(&mut self, offset: u32, bytes: &[u8]) -> Result<(), RamFlashError> {
        self.ram.write(offset, bytes).await
    }

    async fn erase(&mut self, from: u32, to: u32) -> Result<(), RamFlashError> {
        self.ram.erase(from, to).await
    }
}

impl MultiwriteNorFlash for Refusing {}

type Map = RecordMap<Refusing>;

fn block_on<F: Future>(f: F) -> F::Output {
    match pin!(f)
        .as_mut()
        .poll(&mut Context::from_waker(Waker::noop()))
    {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("RamFlash never pends"),
    }
}

/// An image that does not yet keep the token record, as every image before its mark.
fn trial(bytes: Vec<u8>) -> Map {
    let flash = Refusing {
        ram: RamFlash::new(bytes),
        reads_until: None,
    };
    RecordMap::new(flash, 0..LEN as u32).unwrap()
}

fn map_on(bytes: Vec<u8>) -> Map {
    let mut map = trial(bytes);
    map.keep_every_kind();
    map
}

fn image(map: &mut Map) -> Vec<u8> {
    map.flash().ram.bytes().to_vec()
}

fn erases(map: &mut Map) -> u32 {
    map.flash().ram.stats().erases
}

fn verifier(token: u8) -> InputVerifier {
    // Bytes that differ from each other, as those of a digest.
    let byte = |i: usize| token * 40 + i as u8 * 3;
    InputVerifier {
        digest: core::array::from_fn(byte),
    }
}

fn record(token: u8) -> Vec<u8> {
    let record = Record::InputToken(verifier(token));
    encode(&record).expect("fits").to_vec()
}

/// The manager that starts on `image`; `None` when the map does not load, and then the firmware
/// reads every record as unreadable.
fn manager(image: &[u8]) -> Option<ConfigManager> {
    let mut seen = Vec::new();
    block_on(map_on(image.to_vec()).load(|k, b| seen.push((k, b.to_vec())))).ok()?;
    let stored: Vec<(RecordKey, &[u8])> = seen.iter().map(|(k, b)| (*k, b.as_slice())).collect();
    let mut config = ConfigManager::load(&stored, [1, 2, 3]);
    config.image_confirmed();
    Some(config)
}

/// What a restart gives, for a report and for the installer.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Read {
    /// No record.
    Absent,
    /// The token of this number.
    Token(u8),
    /// The record of the token alone.
    Unreadable,
    /// No record at all can be read: recovery.
    Latched,
}

const RETIRED: Read = Read::Token(1);

fn reboot(image: &[u8]) -> Read {
    let Some(config) = manager(image) else {
        return Read::Latched;
    };
    let Some(accepted) = config.input_verifier() else {
        return match config.boot_status(TOKEN) {
            _ if config.pin_status() != PinStatus::Claimed => Read::Latched,
            RecordStatus::Absent => Read::Absent,
            _ => Read::Unreadable,
        };
    };
    let token = (1..=3).find(|t| verifier(*t).digest == accepted.digest);
    Read::Token(token.expect("one that was issued"))
}

/// Performs the next step of `config` as the `config` task of the firmware does.
fn perform(config: &mut ConfigManager, map: &mut Map) -> Completion {
    let Some(Step::Run(op)) = config.poll_write(0) else {
        panic!("no operation");
    };
    assert_eq!(op.key(), TOKEN);
    let was_read_only = map.is_read_only();
    let ok = block_on(map.perform(&op)).is_ok();
    if map.is_read_only() && !was_read_only {
        config.storage_turned_read_only();
    }
    config.done(0, TOKEN, ok).expect("a completion")
}

/// A change of the token by the installer.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Change {
    /// Token 2, over token 1 or over none.
    Issue,
    /// Of token 1.
    Revoke,
}

impl Change {
    fn after(self) -> Read {
        match self {
            Change::Issue => Read::Token(2),
            Change::Revoke => Read::Absent,
        }
    }

    /// The change on the unit of `map`, and its answer.
    fn run(self, map: &mut Map) -> Completion {
        let mut config = manager(&image(map)).expect("loads");
        self.stage(&mut config);
        perform(&mut config, map)
    }

    fn stage(self, config: &mut ConfigManager) {
        match self {
            Change::Issue => config.stage_input_token(verifier(2)),
            Change::Revoke => config.stage_input_token_revocation(),
        }
        .expect("allowed");
    }

    /// The bytes after it, on a unit of `before` whose flash works.
    fn done(self, before: &[u8]) -> Vec<u8> {
        let mut map = map_on(before.to_vec());
        assert_eq!(self.run(&mut map), Completion::InputTokenStored);
        assert_eq!(reboot(&image(&mut map)), self.after());
        image(&mut map)
    }
}

/// One more store of another record; the lengths vary, so that every fill of a page is met.
fn filler(map: &mut Map) {
    let n = map.flash().ram.stats().writes as usize;
    let body = vec![0x40 + (n % 7) as u8; 150 + n * 13 % 50];
    block_on(map.store(RecordKey::System, &body)).unwrap();
}

/// A claimed unit, with token 1 or none.
fn claimed(token: bool) -> Map {
    let mut map = map_on(vec![0xFF; LEN]);
    block_on(map.store(RecordKey::Credentials, CREDENTIALS)).unwrap();
    if token {
        block_on(map.store(TOKEN, &record(1))).unwrap();
    }
    map
}

/// Units on which `change` writes on the page of token 1, on another page, and collects a page.
fn units(change: Change, token: bool) -> [(&'static str, Vec<u8>); 3] {
    let mut map = claimed(token);
    let same_page = image(&mut map);
    while image(&mut map)[PAGE] == 0xFF {
        filler(&mut map);
    }
    let other_page = image(&mut map);
    let collects = loop {
        let before = image(&mut map);
        let mut probe = map_on(before.clone());
        change.run(&mut probe);
        if erases(&mut probe) > 0 {
            break before;
        }
        filler(&mut map);
    };
    [
        ("same page", same_page),
        ("other page", other_page),
        ("collects", collects),
    ]
}

/// Address ranges of the items of the token, oldest first.
fn items(image: &[u8]) -> Vec<core::ops::Range<usize>> {
    let mut found = Vec::new();
    for page in 0..LEN / PAGE {
        let (mut at, end) = (page * PAGE + 4, (page + 1) * PAGE);
        while at + 12 < end && image[at..at + 8] != [0xFF; 8] {
            let len = usize::from(u16::from_le_bytes([image[at + 4], image[at + 5]]));
            let next = at + 8 + len.next_multiple_of(4);
            assert!(next <= end);
            if image[at + 8] == map_code(TOKEN) {
                found.push(at..next);
            }
            at = next;
        }
    }
    found
}

fn flipped(image: &[u8], bit: usize) -> Vec<u8> {
    let mut damaged = image.to_vec();
    damaged[bit / 8] ^= 1 << (bit % 8);
    damaged
}

/// Config spec "Power loss at rotation", with the first issue and the revocation: the token of
/// before or what the change gives, and what was answered as stored is there.
#[test]
fn scenario_power_loss_at_every_byte_of_a_change() {
    for (change, token) in [
        (Change::Issue, false),
        (Change::Issue, true),
        (Change::Revoke, true),
    ] {
        let before = if token { RETIRED } else { Read::Absent };
        for (what, unit) in units(change, token) {
            let (mut old, mut new) = (0, 0);
            for cut in 0.. {
                let mut map = map_on(unit.clone());
                map.flash().ram.cut_after = Some(cut);
                let answer = change.run(&mut map);
                let read = reboot(&image(&mut map));
                let at = format!("{change:?}, {what}, cut after {cut} B: {read:?}");
                if read == before {
                    old += 1;
                } else {
                    assert_eq!(read, change.after(), "{at}");
                    new += 1;
                }
                if answer == Completion::InputTokenStored {
                    assert_eq!(read, change.after(), "{at}");
                    break;
                }
            }
            assert!(old > 0 && new > 0, "{change:?}, {what}");
        }
    }
}

/// Config spec "Damage after rotation", for a revocation too: one flipped bit anywhere.
#[test]
fn scenario_one_flipped_bit_never_gives_a_retired_token_back() {
    for change in [Change::Issue, Change::Revoke] {
        for (what, unit) in units(change, true) {
            let after = change.done(&unit);
            let newest = items(&after).pop().expect("the change");
            for bit in 0..LEN * 8 {
                if after[bit / 8] == 0xFF && !newest.contains(&(bit / 8)) {
                    continue;
                }
                let read = reboot(&flipped(&after, bit));
                assert_ne!(read, RETIRED, "{change:?}, {what}, {bit}");
            }
        }
    }
}

/// The data of the newest verifier: the installer can still log in, and no token works.
#[test]
fn scenario_damage_after_rotation_leaves_the_installer() {
    for (what, unit) in units(Change::Issue, true) {
        let after = Change::Issue.done(&unit);
        let new = record(2);
        let data = (after.windows(new.len()).rposition(|w| w == new)).expect("stored");
        for bit in data * 8..(data + new.len()) * 8 {
            assert_eq!(
                reboot(&flipped(&after, bit)),
                Read::Unreadable,
                "{what}, {bit}"
            );
        }
    }
}

/// The unit lives on after a change whose item got damaged, before its image is marked too: stores
/// of other records, collections, and a cut of one of them.
#[test]
fn a_damaged_change_stays_so_through_the_collections() {
    for change in [Change::Issue, Change::Revoke] {
        for (what, unit) in units(change, true) {
            let after = change.done(&unit);
            let newest = items(&after).pop().expect("the change");
            for bit in (newest.start * 8..newest.end * 8).step_by(7) {
                let damaged = flipped(&after, bit);
                if reboot(&damaged) == Read::Latched {
                    continue;
                }
                for mut map in [map_on(damaged.clone()), trial(damaged)] {
                    let before = erases(&mut map);
                    while erases(&mut map) < before + 6 {
                        for _ in 0..4 {
                            filler(&mut map);
                        }
                        let read = reboot(&image(&mut map));
                        assert_ne!(read, RETIRED, "{change:?}, {what}, {bit}");
                    }
                }
            }
        }
    }
}

/// The collection that drops the retired item and copies the newest one, cut at every byte.
#[test]
fn a_collection_cut_anywhere_keeps_the_change() {
    for change in [Change::Issue, Change::Revoke] {
        let mut map = map_on(change.done(&units(change, true)[0].1));
        let mut before = image(&mut map);
        while erases(&mut map) == 0 {
            before = image(&mut map);
            filler(&mut map);
        }
        for cut in 0.. {
            let mut map = map_on(before.clone());
            map.flash().ram.cut_after = Some(cut);
            let stored = block_on(map.store(RecordKey::System, &[0x33; 200])).is_ok();
            assert_eq!(reboot(&image(&mut map)), change.after(), "{change:?} {cut}");
            if stored {
                assert!(erases(&mut map) > 0);
                break;
            }
        }
    }
}

/// One write or erase that does nothing, or one refused call, during a change: what is answered as
/// stored is there.
#[test]
fn a_lost_or_refused_call_is_never_answered_as_stored() {
    for change in [Change::Issue, Change::Revoke] {
        for (what, unit) in units(change, true) {
            let mut map = map_on(unit.clone());
            change.run(&mut map);
            let stats = map.flash().ram.stats();
            let writes = stats.writes + stats.erases;
            let mut refused = 0;
            for call in 0..writes + stats.reads {
                for lost in [true, false] {
                    let mut map = map_on(unit.clone());
                    if lost {
                        map.flash().ram.drop_calls = call..call + 1;
                    } else {
                        map.flash().ram.fail_call = Some(call);
                    }
                    let answer = change.run(&mut map);
                    if answer == Completion::InputTokenStored {
                        let read = reboot(&image(&mut map));
                        assert_eq!(read, change.after(), "{change:?}, {what}, {call} {lost}");
                    } else {
                        refused += 1;
                    }
                }
            }
            assert!(refused > 0);
        }
    }
}

/// Config spec "Store that cannot be read back" (safety review H1): the map reports such a store as
/// done, written or not, and turns read-only. The manager answers that it failed, and accepts no
/// token until the restart, which may bring the old one back.
#[test]
fn scenario_store_that_cannot_be_read_back() {
    for change in [Change::Issue, Change::Revoke] {
        let [(_, unit), ..] = units(change, true);
        let mut map = map_on(unit.clone());
        change.run(&mut map);
        let writes = map.flash().calls();
        for lost in [false, true] {
            let mut map = map_on(unit.clone());
            map.flash().reads_until = Some(writes);
            if lost {
                map.flash().ram.drop_calls = 0..writes;
            }
            let mut config = manager(&unit).expect("loads");
            change.stage(&mut config);
            assert_eq!(
                perform(&mut config, &mut map),
                Completion::InputTokenRefused,
                "{change:?}, lost: {lost}"
            );
            assert!(map.is_read_only());
            assert!(config.input_verifier().is_none());
            assert!(config.input_token_configured());
            // Nothing is stored any more, and nothing gives a token back.
            config.stage_input_token(verifier(3)).expect("allowed");
            assert_eq!(
                perform(&mut config, &mut map),
                Completion::InputTokenRefused
            );
            assert!(config.input_verifier().is_none());
            let next = if lost { RETIRED } else { change.after() };
            assert_eq!(reboot(&image(&mut map)), next);
        }
    }
}

/// A map written by the image before this change: it reads without a token, a trial image adds no
/// item of the kind, and the first issue is cut anywhere.
#[test]
fn the_map_of_an_earlier_image_has_no_token() {
    let kinds = RecordKey::ALL.len() - 1;
    assert_eq!(RecordKey::ALL[kinds], TOKEN);
    let mut older = map_on(vec![0xFF; LEN]);
    older.as_older_image(&RecordKey::ALL[..kinds]);
    for i in 0..300 {
        let key = RecordKey::ALL[i % kinds];
        block_on(older.store(key, &[0x31 + (i % 50) as u8; 60])).unwrap();
    }
    block_on(older.store(RecordKey::Credentials, CREDENTIALS)).unwrap();
    let before = image(&mut older);
    assert!(erases(&mut older) > 0);
    assert_eq!(reboot(&before), Read::Absent);

    let mut map = trial(before.clone());
    block_on(map.erase(TOKEN)).unwrap();
    for _ in 0..100 {
        filler(&mut map);
    }
    assert_eq!(items(&image(&mut map)), []);

    for cut in 0.. {
        let mut map = map_on(before.clone());
        map.flash().ram.cut_after = Some(cut);
        let answer = Change::Issue.run(&mut map);
        let read = reboot(&image(&mut map));
        assert!(
            matches!(read, Read::Absent | Read::Token(2)),
            "{cut}: {read:?}"
        );
        if answer == Completion::InputTokenStored {
            assert_eq!(read, Read::Token(2));
            break;
        }
    }
}

/// Accepted residual (design D3): the trailer 0x00 of the last item written read as 0xFF is a cut
/// store, so the change before counts. Several bits at once, in one byte.
#[test]
fn residual_a_trailer_read_as_erased_gives_the_retired_token() {
    for change in [Change::Issue, Change::Revoke] {
        let mut after = change.done(&units(change, true)[0].1);
        let item = items(&after).pop().expect("the change").start;
        let trailer = item + 8 + usize::from(after[item + 4]) - 1;
        assert_eq!(after[trailer], 0x00);
        after[trailer] = 0xFF;
        assert_eq!(reboot(&after), RETIRED);
    }
}
