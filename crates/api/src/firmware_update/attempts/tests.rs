use std::vec::Vec;

use super::*;

const DNS: ApiError = ApiError::DownloadFailed {
    reason: DownloadFailure::Dns,
};
const TCP: ApiError = ApiError::DownloadFailed {
    reason: DownloadFailure::Tcp,
};
const TIMEOUT: ApiError = ApiError::DownloadFailed {
    reason: DownloadFailure::Timeout,
};
const CERTIFICATE: ApiError = ApiError::DownloadFailed {
    reason: DownloadFailure::TlsCertificate,
};
const HANDSHAKE: ApiError = ApiError::DownloadFailed {
    reason: DownloadFailure::TlsHandshake,
};
const NOT_PUBLISHED: ApiError = ApiError::DownloadFailed {
    reason: DownloadFailure::NotPublished,
};
const HTTP: ApiError = ApiError::DownloadFailed {
    reason: DownloadFailure::Http,
};

/// Plays the glue: its clock, and what it reads before each step.
struct Glue {
    attempts: Attempts,
    now: Now,
    /// When each connection was opened.
    opened_ms: Vec<u64>,
}

impl Glue {
    fn new() -> Self {
        Self {
            attempts: Attempts::new(0),
            now: Now {
                now_ms: 0,
                has_address: true,
                user_write_waits: false,
                restart_asked: false,
            },
            opened_ms: Vec::new(),
        }
    }

    /// The first range is there.
    fn started() -> Self {
        let mut glue = Self::new();
        assert_eq!(glue.next(), Ok(Step::Open));
        assert_eq!(glue.next(), Ok(Step::Ask));
        glue.attempts.received();
        glue
    }

    fn next(&mut self) -> Result<Step, ApiError> {
        let step = self.attempts.next(&self.now);
        if step == Ok(Step::Open) {
            self.opened_ms.push(self.now.now_ms);
        }
        step
    }

    /// Waits as told, up to the next step that is not a wait.
    fn step(&mut self) -> Result<Step, ApiError> {
        loop {
            match self.next()? {
                Step::Wait { ms } => {
                    assert!((1..=250).contains(&ms));
                    self.now.now_ms += ms;
                }
                step => return Ok(step),
            }
        }
    }

    /// A store is due from now on; each step is a wait for `ms`.
    fn waits_for_a_store(&mut self, ms: u64) {
        let from_ms = self.now.now_ms;
        self.now.user_write_waits = true;
        for waited_ms in (0..=ms).step_by(100) {
            self.now.now_ms = from_ms + waited_ms;
            let step = self.next();
            assert!(
                matches!(step, Ok(Step::Wait { .. })),
                "{waited_ms} ms: {step:?}"
            );
        }
    }

    fn failed(&mut self, error: ApiError) -> Result<(), ApiError> {
        self.attempts.failed(&self.now, error)
    }
}

/// Each failure of the first opening, or of the first range, ends the update: `Charger without
/// Internet`.
#[test]
fn scenario_a_first_failure_ends_the_update() {
    for error in [
        DNS,
        TCP,
        TIMEOUT,
        HANDSHAKE,
        ApiError::Busy,
        HTTP,
        NOT_PUBLISHED,
    ] {
        let mut glue = Glue::new();
        glue.now.has_address = false;
        assert_eq!(glue.next(), Ok(Step::Open), "at once, to say why");
        assert_eq!(glue.failed(error), Err(error));

        let mut glue = Glue::new();
        glue.step().unwrap();
        assert_eq!(glue.next(), Ok(Step::Ask));
        assert_eq!(glue.failed(error), Err(error));
    }
}

#[test]
fn scenario_certificate_refused_at_a_reconnection() {
    let mut glue = Glue::started();
    glue.failed(TCP).unwrap();
    assert_eq!(glue.step(), Ok(Step::Open));
    assert_eq!(glue.failed(CERTIFICATE), Err(CERTIFICATE));
}

#[test]
fn what_is_not_a_failure_of_the_network_is_never_tried_again() {
    let image = ApiError::InvalidImage { reason: "chip" };
    for error in [HTTP, NOT_PUBLISHED, image, ApiError::StorageError] {
        assert_eq!(Glue::started().failed(error), Err(error));
    }
}

/// A cut in the middle of a sector: the same range is asked for again, on a new connection.
#[test]
fn scenario_short_cut() {
    for error in [DNS, TCP, TIMEOUT, HANDSHAKE, ApiError::Busy] {
        let mut glue = Glue::started();
        glue.now.now_ms = 60_000;
        assert_eq!(glue.next(), Ok(Step::Ask));
        assert_eq!(glue.failed(error), Ok(()));
        assert_eq!(glue.step(), Ok(Step::Open));
        assert_eq!(glue.now.now_ms, 60_000 + REOPEN_WAIT_MS);
        assert_eq!(glue.next(), Ok(Step::Ask));
        glue.attempts.received();
        assert_eq!(glue.next(), Ok(Step::Ask));
    }
}

/// Three openings that give no range, wherever each one failed; the reason is the last one.
#[test]
fn scenario_three_cuts() {
    let mut glue = Glue::started();
    glue.failed(TCP).unwrap();
    assert_eq!(glue.step(), Ok(Step::Open));
    glue.failed(DNS).unwrap();
    assert_eq!(glue.step(), Ok(Step::Open));
    assert_eq!(glue.next(), Ok(Step::Ask));
    glue.failed(TIMEOUT).unwrap();
    assert_eq!(glue.step(), Ok(Step::Open));
    assert_eq!(glue.next(), Ok(Step::Ask));
    assert_eq!(glue.failed(TCP), Err(TCP));
    assert_eq!(glue.opened_ms, [0, 2_000, 4_000, 6_000]);
}

#[test]
fn no_memory_for_the_last_opening_is_busy() {
    let mut glue = Glue::started();
    glue.failed(TCP).unwrap();
    for _ in 0..2 {
        glue.step().unwrap();
        glue.failed(ApiError::Busy).unwrap();
    }
    glue.step().unwrap();
    assert_eq!(glue.failed(ApiError::Busy), Err(ApiError::Busy));
}

#[test]
fn a_range_starts_the_count_of_three_again() {
    let mut glue = Glue::started();
    glue.failed(TCP).unwrap();
    for _ in 0..2 {
        glue.step().unwrap();
        glue.failed(TCP).unwrap();
        glue.step().unwrap();
        glue.failed(TCP).unwrap();
        glue.step().unwrap();
        glue.attempts.received();
        glue.failed(TCP).unwrap();
    }
}

#[test]
fn scenario_site_that_closes_after_each_answer() {
    let mut glue = Glue::new();
    let ended = loop {
        assert_eq!(glue.step(), Ok(Step::Open));
        assert_eq!(glue.next(), Ok(Step::Ask));
        glue.attempts.received();
        if let Err(error) = glue.failed(TCP) {
            break error;
        }
    };
    assert_eq!(ended, TCP);
    assert_eq!(glue.opened_ms.len(), 10);
    assert!(glue
        .opened_ms
        .windows(2)
        .all(|two| two[1] - two[0] >= 2_000));
}

/// The tenth connection may still finish the image.
#[test]
fn the_tenth_connection_is_used_until_its_cut() {
    let mut glue = Glue::started();
    for _ in 0..9 {
        glue.failed(TCP).unwrap();
        assert_eq!(glue.step(), Ok(Step::Open));
        glue.attempts.received();
    }
    for _ in 0..100 {
        assert_eq!(glue.next(), Ok(Step::Ask));
        glue.attempts.received();
    }
    assert_eq!(glue.failed(TCP), Err(TCP));
}

/// 40 s without an address cost no opening.
#[test]
fn scenario_wifi_lost_for_a_while() {
    let mut glue = Glue::started();
    glue.failed(TIMEOUT).unwrap();
    glue.now.has_address = false;
    while glue.now.now_ms < 40_000 {
        let Ok(Step::Wait { ms }) = glue.next() else {
            panic!("an opening without an address");
        };
        glue.now.now_ms += ms;
    }
    glue.now.has_address = true;
    assert_eq!(glue.next(), Ok(Step::Open));
    assert_eq!(glue.opened_ms.len(), 2);
}

#[test]
fn no_address_until_the_end_is_a_timeout() {
    let mut glue = Glue::started();
    glue.failed(TCP).unwrap();
    glue.now.has_address = false;
    assert_eq!(glue.step(), Err(TIMEOUT));
    assert_eq!(glue.now.now_ms, DOWNLOAD_MAX_MS);
}

/// An Off is stored before any opening, the first one included; it does not hold a range back.
#[test]
fn no_opening_while_an_off_waits_to_be_stored() {
    let mut first = Glue::new();
    let mut second = Glue::started();
    second.now.user_write_waits = true;
    assert_eq!(second.next(), Ok(Step::Ask));
    second.failed(TCP).unwrap();
    second.now.now_ms = REOPEN_WAIT_MS;
    for glue in [&mut first, &mut second] {
        glue.now.user_write_waits = true;
        for _ in 0..8 {
            let Ok(Step::Wait { ms }) = glue.next() else {
                panic!("an opening delays the Off");
            };
            glue.now.now_ms += ms;
        }
        glue.now.user_write_waits = false;
        assert_eq!(glue.next(), Ok(Step::Open));
    }
}

/// Before the first range as after it. A store that ends just in time lets the opening go on, and the next
/// one may wait as long.
#[test]
fn a_store_that_does_not_end_ends_the_update_after_10_s() {
    let after_a_cut = || {
        let mut glue = Glue::started();
        glue.now.now_ms = 60_000;
        glue.failed(TCP).unwrap();
        glue.now.now_ms += REOPEN_WAIT_MS;
        glue
    };
    let starts: [fn() -> Glue; 2] = [Glue::new, after_a_cut];
    for start in starts {
        let mut glue = start();
        glue.waits_for_a_store(9_900);
        glue.now.now_ms += 100;
        assert_eq!(glue.next(), Err(ApiError::Busy));

        let mut glue = start();
        glue.waits_for_a_store(9_900);
        glue.now.user_write_waits = false;
        assert_eq!(glue.next(), Ok(Step::Open));
        glue.attempts.received();
        glue.failed(TCP).unwrap();
        glue.waits_for_a_store(9_900);
        glue.now.now_ms += 100;
        assert_eq!(glue.next(), Err(ApiError::Busy));
    }
}

/// A minute of stores, each of them shorter than the limit.
#[test]
fn a_store_that_ends_starts_the_10_s_again() {
    let mut glue = Glue::started();
    glue.failed(TCP).unwrap();
    glue.now.has_address = false;
    for now_ms in (0..60_000).step_by(100) {
        glue.now.now_ms = now_ms;
        glue.now.user_write_waits = now_ms % 10_000 != 0;
        assert!(matches!(glue.next(), Ok(Step::Wait { .. })), "{now_ms} ms");
    }
}

/// `Restart and Off during a reconnection`, and `Factory reset during a download`: seen at each step
/// and within 250 ms of a wait, before the Off that waits too.
#[test]
fn scenario_a_restart_or_a_factory_reset_ends_the_download() {
    let before_the_first_opening = Glue::new();
    let before_a_range = Glue::started();
    let mut in_the_pause = Glue::started();
    in_the_pause.failed(TCP).unwrap();
    assert_eq!(in_the_pause.next(), Ok(Step::Wait { ms: 250 }));
    let mut before_an_opening = Glue::started();
    before_an_opening.failed(TCP).unwrap();
    before_an_opening.now.now_ms = REOPEN_WAIT_MS;
    let mut without_an_address = Glue::started();
    without_an_address.failed(TCP).unwrap();
    without_an_address.now.now_ms = 10_000;
    without_an_address.now.has_address = false;
    let mut behind_an_off = Glue::started();
    behind_an_off.failed(TCP).unwrap();
    behind_an_off.now.now_ms = 10_000;
    behind_an_off.now.user_write_waits = true;
    for mut glue in [
        before_the_first_opening,
        before_a_range,
        in_the_pause,
        before_an_opening,
        without_an_address,
        behind_an_off,
    ] {
        glue.now.restart_asked = true;
        assert_eq!(glue.next(), Err(ApiError::Busy));
    }
}

/// The restart is what the user is told, not the failure that it met.
#[test]
fn a_restart_asked_during_a_failing_opening_is_busy() {
    for mut glue in [Glue::new(), Glue::started()] {
        glue.now.restart_asked = true;
        for error in [DNS, CERTIFICATE] {
            assert_eq!(glue.failed(error), Err(ApiError::Busy));
        }
    }
}

#[test]
fn a_restart_comes_before_the_end_of_the_time() {
    for now_ms in [300_000, 400_000] {
        let mut glue = Glue::started();
        glue.now.now_ms = now_ms;
        glue.now.restart_asked = true;
        assert_eq!(glue.next(), Err(ApiError::Busy));
        assert_eq!(glue.failed(TCP), Err(ApiError::Busy));
    }
}

#[test]
fn the_end_of_the_time_comes_before_the_third_opening() {
    for now_ms in [300_000, 400_000] {
        let mut glue = Glue::started();
        glue.failed(TCP).unwrap();
        for _ in 0..2 {
            glue.step().unwrap();
            glue.failed(TCP).unwrap();
        }
        assert_eq!(glue.step(), Ok(Step::Open));
        glue.now.now_ms = now_ms;
        assert_eq!(glue.failed(TCP), Err(TIMEOUT));
    }
}

/// The time counts the flash calls between the ranges, not only the waits of the network.
#[test]
fn slow_flash_calls_end_at_300_s() {
    let mut glue = Glue::started();
    let mut sectors = 1;
    let ended = loop {
        glue.now.now_ms += 7_000;
        match glue.next() {
            Ok(step) => assert_eq!(step, Step::Ask),
            Err(error) => break error,
        }
        glue.attempts.received();
        sectors += 1;
    };
    assert_eq!(ended, TIMEOUT);
    assert_eq!(sectors, 43, "the last one asked for at 294 s");
}

#[test]
fn a_reopening_at_299_s_has_one_second() {
    let mut glue = Glue::started();
    glue.now.now_ms = 297_000;
    glue.failed(TCP).unwrap();
    assert_eq!(glue.step(), Ok(Step::Open));
    assert_eq!(glue.now.now_ms, 299_000);
    assert_eq!(glue.attempts.at_most(10_000, 299_000), 1_000);
    glue.now.now_ms = 300_000;
    // The time is over, whatever the connection was doing.
    assert_eq!(glue.failed(HANDSHAKE), Err(TIMEOUT));
}

#[test]
fn each_wait_is_cut_at_what_is_left() {
    let mut glue = Glue::started();
    assert_eq!(glue.attempts.at_most(10_000, 0), 10_000);
    assert_eq!(glue.attempts.at_most(10_000, 290_000), 10_000);
    assert_eq!(glue.attempts.at_most(10_000, 290_001), 9_999);
    assert_eq!(glue.attempts.at_most(10_000, 300_000), 0);
    assert_eq!(glue.attempts.at_most(10_000, 400_000), 0);
    // The pause before an opening too.
    glue.now.now_ms = 299_900;
    glue.failed(TCP).unwrap();
    assert_eq!(glue.next(), Ok(Step::Wait { ms: 100 }));
}

/// `Internet lost`: with the longest waits, still within the time.
#[test]
fn scenario_internet_lost() {
    let mut glue = Glue::started();
    glue.now.now_ms = 100_000;
    glue.failed(TIMEOUT).unwrap();
    let ended = loop {
        assert_eq!(glue.step(), Ok(Step::Open));
        glue.now.now_ms += glue.attempts.at_most(10_000, glue.now.now_ms);
        if let Err(error) = glue.failed(DNS) {
            break error;
        }
    };
    assert_eq!(ended, DNS);
    assert!(glue.now.now_ms < DOWNLOAD_MAX_MS);
}
