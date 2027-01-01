use std::format;
use std::string::{String, ToString};
use std::vec;
use std::vec::Vec;

use proptest::prelude::*;

use super::*;

const TOTAL: u32 = 1_500_000;
const SECTOR_LEN: usize = SECTOR as usize;

fn version(text: &str) -> Version {
    Version::parse(text.as_bytes()).unwrap()
}

// ---- version and address --------------------------------------------------------------------

/// The same names as in `tools/release-test.sh`.
#[test]
fn a_version_has_one_of_three_forms() {
    for text in [
        "v1.2.0",
        "v0.0.0",
        "v10.20.30",
        "v99999.99999.99999",
        "v1.3.0-beta.1",
        "v1.3.0-beta.10",
        "v99999.99999.99999-beta.99",
        "1a2b3c4",
        "0000000",
        "abcdef0",
    ] {
        assert!(Version::parse(text.as_bytes()).is_some(), "{text}");
    }
    for text in [
        "",
        "v",
        "1.2.0",
        "V1.2.0",
        "v1.2",
        "v1.2.",
        "v1..0",
        "v1.2.0.",
        "v1.2.0.4",
        "v01.2.0",
        "v1.02.0",
        "v1.2.00",
        "v+1.2.0",
        "v1.-2.0",
        "v1.2.0 ",
        " v1.2.0",
        "v1.2.0-rc1",
        "v1.2.100000",
        "v1.2.0\r\n",
        "v1.2.0\n",
        "v1.2.٣",
        "../v1.2.0",
        "https://example.org/a.bin",
        "v1.2.0-beta",
        "v1.2.0-beta.",
        "v1.2.0-beta.0",
        "v1.2.0-beta.01",
        "v1.2.0-beta.100",
        "v1.2.0-beta1",
        "v1.2.0-Beta.1",
        "v1.2.0-beta.1 ",
        "v1.2-beta.1",
        "1a2b3c",
        "1a2b3c4d",
        "1A2B3C4",
        "1a2b3cg",
        "1a2b3c4/x",
    ] {
        assert!(Version::parse(text.as_bytes()).is_none(), "{text}");
    }
}

#[test]
fn the_request_names_the_host_the_file_and_the_range() {
    let first = Range::FIRST.request(&version("v1.2.0"), Chip::Esp32);
    assert_eq!(
        core::str::from_utf8(&first).unwrap(),
        "GET /openevse-nova/firmware/v1.2.0/nova-esp32.bin HTTP/1.1\r\n\
         Host: kipk.github.io\r\nRange: bytes=0-4095\r\n\r\n"
    );
    let next = Range::after(8192, TOTAL).request(&version("v1.2.0"), Chip::Esp32s3);
    let next = core::str::from_utf8(&next).unwrap();
    assert!(next.contains("/v1.2.0/nova-esp32s3.bin "), "{next}");
    assert!(
        next.ends_with("\r\nRange: bytes=8192-12287\r\n\r\n"),
        "{next}"
    );
}

#[test]
fn the_longest_request_is_whole() {
    let longest = Range::after(u32::MAX - 1, u32::MAX)
        .request(&version("v99999.99999.99999-beta.99"), Chip::Esp32s3);
    assert!(longest.ends_with(b"\r\nRange: bytes=4294967294-4294967294\r\n\r\n"));
    assert_eq!(longest.len(), REQUEST_MAX);
}

/// The numbers, written again, give the same text: no sign, zero or other character got in.
fn is_a_version(text: &str) -> bool {
    let Some(numbered) = text.strip_prefix('v') else {
        return text.len() == 7 && text.chars().all(|c| "0123456789abcdef".contains(c));
    };
    let (release, beta) = match numbered.split_once("-beta.") {
        Some((release, n)) => (release, Some(n)),
        None => (numbered, None),
    };
    let beta_ok = beta
        .is_none_or(|text| matches!(text.parse::<u32>(), Ok(n @ 1..=99) if n.to_string() == text));
    let numbers: Option<Vec<u32>> = release.split('.').map(|n| n.parse().ok()).collect();
    beta_ok
        && matches!(numbers.as_deref(), Some([x, y, z])
            if [x, y, z].iter().all(|&&n| n <= 99_999) && format!("{x}.{y}.{z}") == release)
}

proptest! {
    #[test]
    fn no_text_gives_another_host_or_path(
        text in prop_oneof![
            any::<String>(),
            "v?[0-9]{1,6}(\\.[0-9]{1,6}){1,3}",
            "v[0-9]{1,6}(\\.[0-9]{1,6}){2}-beta\\.?[0-9]{0,3}",
            "[0-9a-fA-F/.]{6,8}",
            "[v0-9./%\\r\\n +-]{0,20}",
        ],
    ) {
        let parsed = Version::parse(text.as_bytes());
        prop_assert_eq!(parsed.is_some(), is_a_version(&text), "{:?}", text);
        if let Some(version) = parsed {
            let request = Range::FIRST.request(&version, Chip::Esp32);
            prop_assert_eq!(
                core::str::from_utf8(&request).unwrap(),
                format!(
                    "GET /openevse-nova/firmware/{text}/nova-esp32.bin HTTP/1.1\r\n\
                     Host: kipk.github.io\r\nRange: bytes=0-4095\r\n\r\n"
                )
            );
        }
    }
}

// ---- the image is the one asked for ---------------------------------------------------------

const OTHER_IMAGE: Result<(), ApiError> = Err(ApiError::InvalidImage { reason: "version" });

#[test]
fn scenario_version_asked_for() {
    assert_eq!(version("v1.2.0").check_image(true, b"0.0.0+v1.2.0"), Ok(()));
}

#[test]
fn scenario_beta_or_development_version_asked_for() {
    for asked in ["v1.3.0-beta.2", "1a2b3c4", "v99999.99999.99999-beta.99"] {
        let image = format!("0.0.0+{asked}");
        assert_eq!(
            version(asked).check_image(true, image.as_bytes()),
            Ok(()),
            "{asked}"
        );
    }
    // The longest one fills the 32 bytes of the descriptor.
    assert_eq!("0.0.0+v99999.99999.99999-beta.99".len(), 32);
}

#[test]
fn scenario_stable_version_in_the_place_of_its_beta() {
    let checked = version("v1.3.0-beta.2").check_image(true, b"0.0.0+v1.3.0");
    assert_eq!(checked, OTHER_IMAGE);
}

#[test]
fn scenario_another_version_at_the_address() {
    for image in [
        "0.0.0+v1.1.0",
        "0.0.0+v1.2.01",
        "0.0.0+v1.2.",
        "0.0.0+1a2b3c4",
        "0.0.0+a+v1.2.0",
        "0.0.0+",
        "v1.2.0",
        "",
    ] {
        let checked = version("v1.2.0").check_image(true, image.as_bytes());
        assert_eq!(checked, OTHER_IMAGE, "{image}");
    }
}

#[test]
fn scenario_image_of_another_project() {
    let checked = version("v1.2.0").check_image(false, b"0.0.0+v1.2.0");
    assert_eq!(checked, OTHER_IMAGE);
}

// ---- the answers ----------------------------------------------------------------------------

/// The headers of a GitHub Pages answer, less those that a test gives.
const PAGES: &str = "Connection: keep-alive\r\n\
    Server: GitHub.com\r\n\
    Content-Type: application/octet-stream\r\n\
    x-origin-cache: HIT\r\n\
    Last-Modified: Thu, 31 Dec 2026 10:00:00 GMT\r\n\
    Access-Control-Allow-Origin: *\r\n\
    ETag: \"6954f1a0-16e360\"\r\n\
    expires: Thu, 31 Dec 2026 10:10:00 GMT\r\n\
    Cache-Control: max-age=600\r\n\
    x-proxy-cache: MISS\r\n\
    Accept-Ranges: bytes\r\n\
    Age: 0\r\n\
    Via: 1.1 varnish\r\n\
    Vary: Accept-Encoding\r\n";

fn head(status: &str, headers: &str) -> Vec<u8> {
    format!("HTTP/1.1 {status}\r\n{PAGES}{headers}\r\n").into_bytes()
}

/// The headers of the right answer to the range at `start`.
fn good_headers(start: u32, total: u32) -> String {
    let len = Range::after(start, total).len_in(total);
    let last = start + len - 1;
    format!("Content-Length: {len}\r\nContent-Range: bytes {start}-{last}/{total}\r\n")
}

fn good_head(start: u32, total: u32) -> Vec<u8> {
    head("206 Partial Content", &good_headers(start, total))
}

/// `bytes` at the start of the buffer of a sector, looked at.
fn answer(range: Range, bytes: &[u8]) -> Result<Option<Answer>, DownloadFailure> {
    let mut block = vec![0; SECTOR_LEN];
    block[..bytes.len()].copy_from_slice(bytes);
    range.answer(&mut block, bytes.len())
}

#[track_caller]
fn refused(headers: &str) {
    let bytes = head("206 Partial Content", headers);
    assert_eq!(
        answer(Range::FIRST, &bytes),
        Err(DownloadFailure::Http),
        "{headers}"
    );
}

/// The three ways that the site cuts its answer into records (fact B12), and one byte at a time.
#[test]
fn scenario_answer_in_pieces() {
    let range: Vec<u8> = (0..SECTOR_LEN).map(|i| i as u8).collect();
    let mut whole = good_head(0, TOTAL);
    let end_of_headers = whole.len();
    whole.extend_from_slice(&range);
    for pieces in [
        vec![end_of_headers, 4096],
        vec![end_of_headers, 1395, 1395, 1306],
        vec![end_of_headers + 1000, 3096],
        vec![1; whole.len()],
    ] {
        let mut block = vec![0; SECTOR_LEN];
        let (mut filled, mut sent) = (0, 0);
        let mut accepted: Option<Answer> = None;
        for piece in pieces {
            block[filled..filled + piece].copy_from_slice(&whole[sent..sent + piece]);
            filled += piece;
            sent += piece;
            if accepted.is_none() {
                accepted = Range::FIRST.answer(&mut block, filled).unwrap();
                assert_eq!(accepted.is_some(), sent >= end_of_headers);
                filled = accepted.map_or(filled, |a| a.received);
            }
        }
        let accepted = accepted.unwrap();
        assert_eq!((accepted.total, accepted.len), (TOTAL, SECTOR_LEN));
        assert_eq!(filled, accepted.len);
        assert!(block == range);
    }
}

#[test]
fn scenario_last_range() {
    let start = TOTAL - 1000;
    let last = Range::after(start, TOTAL);
    let request = last.request(&version("v1.2.0"), Chip::Esp32);
    assert!(request.ends_with(b"\r\nRange: bytes=1499000-1499999\r\n\r\n"));
    let accepted = answer(last, &good_head(start, TOTAL)).unwrap().unwrap();
    assert_eq!((accepted.total, accepted.len), (TOTAL, 1000));
}

/// The whole image in one range: its size is not known when it is asked for.
#[test]
fn a_file_smaller_than_the_first_range_is_accepted() {
    let accepted = answer(Range::FIRST, &good_head(0, 512)).unwrap().unwrap();
    assert_eq!((accepted.total, accepted.len), (512, 512));
}

/// Judged on the headers alone: the page that follows has 9,115 B.
#[test]
fn scenario_version_not_published() {
    let bytes = head("404 Not Found", "Content-Length: 9115\r\n");
    let status_line = &bytes[..24];
    for received in [&bytes[..], status_line] {
        assert_eq!(
            answer(Range::FIRST, received),
            Err(DownloadFailure::NotPublished)
        );
    }
}

#[test]
fn scenario_whole_image_in_the_answer() {
    let bytes = head("200 OK", "Content-Length: 1500000\r\n");
    assert_eq!(answer(Range::FIRST, &bytes), Err(DownloadFailure::Http));
}

#[test]
fn scenario_redirection() {
    let bytes = head(
        "301 Moved Permanently",
        "Location: https://example.org/a.bin\r\nContent-Length: 162\r\n",
    );
    assert_eq!(answer(Range::FIRST, &bytes), Err(DownloadFailure::Http));
}

#[test]
fn any_other_status_is_refused() {
    let range = good_headers(0, TOTAL);
    for status in [
        "416 Range Not Satisfiable",
        "429 Too Many Requests",
        "503 Service Unavailable",
        "100 Continue",
        "2060 Partial Content",
        "4040 Not Found",
        "20",
        "",
    ] {
        let answered = answer(Range::FIRST, &head(status, &range));
        assert_eq!(answered, Err(DownloadFailure::Http), "{status}");
    }
    assert!(answer(Range::FIRST, &head("206", &range))
        .unwrap()
        .is_some());
    // What a server sent after a range that it announced too short.
    let answered = answer(Range::FIRST, b"\xE9\x06\x02\x20\r\n");
    assert_eq!(answered, Err(DownloadFailure::Http));
}

#[test]
fn scenario_size_changed() {
    let next = Range::after(4096, TOTAL);
    assert!(answer(next, &good_head(4096, TOTAL)).unwrap().is_some());
    let changed = answer(next, &good_head(4096, TOTAL + 1));
    assert_eq!(changed, Err(DownloadFailure::Http));
}

#[test]
fn another_range_than_the_one_asked_for_is_refused() {
    refused("Content-Length: 4096\r\nContent-Range: bytes 4096-8191/1500000\r\n");
    refused("Content-Length: 4096\r\nContent-Range: bytes 0-4096/1500000\r\n");
    refused("Content-Length: 4095\r\nContent-Range: bytes 0-4094/1500000\r\n");
    refused("Content-Length: 4095\r\nContent-Range: bytes 0-4095/1500000\r\n");
    refused("Content-Length: 0\r\nContent-Range: bytes 0-0/0\r\n");
    refused("Content-Length: 4096\r\nContent-Range: bytes 4095-0/1500000\r\n");
    refused("Content-Length: 4096\r\nContent-Range: bytes 0-4095/*\r\n");
    refused("Content-Length: 4096\r\nContent-Range: bytes 0-4095\r\n");
    refused("Content-Length: 4096\r\nContent-Range: bytes -4095/1500000\r\n");
    refused("Content-Length: 4096\r\nContent-Range: 0-4095/1500000\r\n");
    refused("Content-Length: +4096\r\nContent-Range: bytes 0-4095/1500000\r\n");
    refused("Content-Length: 4096\r\n");
    refused("Content-Range: bytes 0-4095/1500000\r\n");
}

/// Refused as too large by the caller, not taken for a smaller one.
#[test]
fn a_size_over_32_bits_stays_too_large() {
    let headers = "Content-Length: 4096\r\nContent-Range: bytes 0-4095/4294967396\r\n";
    let accepted = answer(Range::FIRST, &head("206 Partial Content", headers));
    assert_eq!(accepted.unwrap().unwrap().total, u32::MAX);
}

#[test]
fn an_encoded_answer_is_refused() {
    let good = good_headers(0, TOTAL);
    refused(&format!("{good}Transfer-Encoding: chunked\r\n"));
    refused(&format!("{good}CONTENT-ENCODING: gzip\r\n"));
    refused(&format!("{good}Transfer-Encoding : chunked\r\n"));
}

#[test]
fn a_repeated_header_is_refused() {
    let good = good_headers(0, TOTAL);
    refused(&format!("{good}Content-Length: 4096\r\n"));
    refused(&format!("{good}content-length: 12\r\n"));
    refused(&format!("{good}Content-Range: bytes 0-4095/1500000\r\n"));
    refused("Content-Length: 4096, 4096\r\nContent-Range: bytes 0-4095/1500000\r\n");
}

#[test]
fn a_malformed_header_is_refused() {
    let good = good_headers(0, TOTAL);
    refused(&format!("{good}no colon\r\n"));
    refused(&format!("{good}: no name\r\n"));
    // Folded over two lines.
    refused(&format!("{good}X-Note: a\r\n b: c\r\n"));
}

#[test]
fn the_names_are_read_without_case() {
    let headers = "cOnTeNt-LeNgTh:4096\r\nCONTENT-RANGE: \t bytes 0-4095/1500000 \r\n";
    let accepted = answer(Range::FIRST, &head("206 Partial Content", headers));
    assert_eq!(accepted.unwrap().unwrap().total, TOTAL);
}

#[test]
fn the_headers_fit_in_the_sector() {
    let good = good_headers(0, TOTAL);
    let padded = |total: usize| {
        let without = head("206 Partial Content", &format!("{good}X-Pad: \r\n")).len();
        let pad = "a".repeat(total - without);
        head("206 Partial Content", &format!("{good}X-Pad: {pad}\r\n"))
    };
    let fits = padded(SECTOR_LEN);
    assert_eq!(fits.len(), SECTOR_LEN);
    let accepted = answer(Range::FIRST, &fits).unwrap().unwrap();
    assert_eq!(accepted.received, 0);
    // One byte more: the buffer is full, and the end of the headers is not there.
    let over = answer(Range::FIRST, &padded(SECTOR_LEN + 1)[..SECTOR_LEN]);
    assert_eq!(over, Err(DownloadFailure::Http));
}

#[test]
fn bytes_after_the_range_are_refused() {
    let start = TOTAL - 1000;
    let mut bytes = good_head(start, TOTAL);
    bytes.resize(bytes.len() + 1000, 7);
    let last = Range::after(start, TOTAL);
    assert_eq!(answer(last, &bytes).unwrap().unwrap().received, 1000);
    bytes.push(7);
    assert_eq!(answer(last, &bytes), Err(DownloadFailure::Http));
}

/// Pieces of an answer, good and bad, that reach every part of the reading.
fn piece() -> impl Strategy<Value = Vec<u8>> {
    let known = [
        "HTTP/1.1 206 Partial Content\r\n",
        "HTTP/1.1 404\r\n",
        "Content-Length: ",
        "content-range: bytes ",
        "Transfer-Encoding: chunked\r\n",
        "0-4095/1500000",
        "4096",
        "\r\n",
        "\r",
        ":",
        "99999999999999999999",
    ];
    prop_oneof![
        8 => proptest::sample::select(known.to_vec()).prop_map(|text| text.as_bytes().to_vec()),
        1 => proptest::collection::vec(any::<u8>(), 0..40),
    ]
}

proptest! {
    /// Whatever the bytes and the range: no panic, and what is accepted is a range that fits.
    #[test]
    fn no_answer_panics(
        opened in any::<bool>(),
        pieces in proptest::collection::vec(piece(), 0..20),
        start in any::<u32>(),
        total in proptest::option::of(any::<u32>()),
        size in 0usize..=SECTOR_LEN,
        more in 0usize..3,
    ) {
        let mut bytes = pieces.concat();
        if opened {
            bytes.splice(0..0, good_head(0, TOTAL));
        }
        let received = bytes.len().min(size) + more;
        bytes.resize(size, 0);
        for range in [Range::FIRST, Range { start, total }] {
            if let Ok(Some(accepted)) = range.answer(&mut bytes.clone(), received) {
                prop_assert!((1..=SECTOR_LEN).contains(&accepted.len));
                prop_assert!(accepted.received <= accepted.len);
                prop_assert!(range.start < accepted.total);
            }
        }
    }

    /// Every sector of an image of any size, in the order of a download.
    #[test]
    fn the_ranges_cover_the_image(total in 1u32..200_000) {
        let mut received = 0;
        let mut range = Range::FIRST;
        while received < total {
            let request = range.request(&version("v1.2.0"), Chip::Esp32);
            let accepted = answer(range, &good_head(received, total)).unwrap().unwrap();
            let asked = core::str::from_utf8(&request).unwrap();
            let from = ["bytes=", &received.to_string(), "-"].concat();
            prop_assert!(asked.contains(&from), "{}", asked);
            prop_assert_eq!(accepted.total, total);
            prop_assert_eq!(accepted.len as u32, (total - received).min(4096));
            received += accepted.len as u32;
            range = Range::after(received, total);
        }
        prop_assert_eq!(received, total);
    }
}
