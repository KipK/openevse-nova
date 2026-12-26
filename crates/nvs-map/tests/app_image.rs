//! `app_image::Parser` (change `m1-ota`, tasks 1.1 to 1.3, design D3, spec firmware-update).
//!
//! Fixture choice: images are generated here (a synthetic ESP-IDF layout, ~1 KB), not a committed
//! build, so no binary is stored and nothing of a bench unit (credentials) can leak into one. The
//! three real images of the design's Context table are parsed when present on this machine.

use nvs_map::{
    ChipTarget, ImageParser, ImageRefusal as R, VerifiedImage, CHIP_ESP32, CHIP_ESP32S3,
};
use proptest::prelude::*;
use sha2::{Digest, Sha256};

const ESP32_REV_3_0: ChipTarget = ChipTarget {
    chip_id: CHIP_ESP32,
    revision_full: 300,
};

#[derive(Clone, Debug)]
struct Spec {
    chip: u16,
    min_rev: u16,
    max_rev: u16,
    hash_appended: u8,
    project: Vec<u8>,
    version: Vec<u8>,
    /// Data of the segments after the first one (lengths multiples of 4 unless a test breaks it).
    extra: Vec<Vec<u8>>,
    /// Bytes after the descriptor in segment 0.
    filler: usize,
}

impl Spec {
    fn nova() -> Self {
        Spec {
            chip: CHIP_ESP32,
            min_rev: 100,
            max_rev: 399,
            hash_appended: 1,
            project: b"nova-esp32".to_vec(),
            version: b"0.0.0+test".to_vec(),
            extra: vec![(0..64u8).collect(), (0..128u8).rev().collect()],
            filler: 100,
        }
    }

    fn build(&self) -> Vec<u8> {
        let mut desc = vec![0u8; 256];
        desc[..4].copy_from_slice(&0xABCD_5432u32.to_le_bytes());
        desc[16..16 + self.version.len()].copy_from_slice(&self.version);
        desc[48..48 + self.project.len()].copy_from_slice(&self.project);
        desc.extend((0..self.filler).map(|i| (i * 7) as u8));
        let mut segments = vec![desc];
        segments.extend(self.extra.iter().cloned());

        let mut out = vec![0xE9, segments.len() as u8, 2, 0x20];
        out.extend(0x4008_0000u32.to_le_bytes());
        out.extend([0xEE, 0, 0, 0]);
        out.extend(self.chip.to_le_bytes());
        out.push(0);
        out.extend(self.min_rev.to_le_bytes());
        out.extend(self.max_rev.to_le_bytes());
        out.extend([0; 4]);
        out.push(self.hash_appended);
        let mut xor = 0xEFu8;
        for (i, seg) in segments.iter().enumerate() {
            out.extend((0x3F40_0000u32 + i as u32).to_le_bytes());
            out.extend((seg.len() as u32).to_le_bytes());
            out.extend(seg);
            xor = seg.iter().fold(xor, |a, b| a ^ b);
        }
        let end = (out.len() + 1 + 15) & !15;
        out.resize(end - 1, 0);
        out.push(xor);
        let digest = Sha256::digest(&out);
        out.extend(digest);
        out
    }
}

fn parse_split(image: &[u8], content_length: usize, cuts: &[usize]) -> Result<VerifiedImage, R> {
    let mut p = ImageParser::new(ESP32_REV_3_0, content_length as u32);
    let mut at = 0;
    for &cut in cuts {
        let to = (at + cut).min(image.len());
        p.feed(&image[at..to]).ok();
        at = to;
    }
    p.feed(&image[at..]).ok();
    p.finish()
}

fn parse(image: &[u8]) -> Result<VerifiedImage, R> {
    parse_split(image, image.len(), &[])
}

#[test]
fn valid_synthetic_image_parses_to_its_descriptor() {
    let image = Spec::nova().build();
    let v = parse(&image).expect("valid");
    assert_eq!(v.len as usize, image.len());
    assert_eq!(v.descriptor.project(), b"nova-esp32");
    assert_eq!(v.descriptor.version(), b"0.0.0+test");
    assert!(v.descriptor.is_nova());
}

/// The digest is Python's `hashlib.sha256` of the same bytes: the parser's running hash is checked against
/// a value that the hash library under test did not compute (change `update-dependencies` 1.4).
#[test]
fn the_digest_of_a_known_image_is_accepted() {
    let mut image = Spec::nova().build();
    let at = image.len() - 32;
    let want = 0x5038_52c5_2352_db8a_7056_4033_5b2c_27b7_u128.to_be_bytes();
    let want_tail = 0x19ca_4230_e5ff_2843_e98b_f85a_cd76_72f7_u128.to_be_bytes();
    image[at..at + 16].copy_from_slice(&want);
    image[at + 16..].copy_from_slice(&want_tail);
    for cuts in [&[][..], &[1, 63, 64, 65, 200]] {
        assert!(parse_split(&image, image.len(), cuts).is_ok(), "{cuts:?}");
    }
}

#[test]
fn foreign_project_is_not_nova() {
    let spec = Spec {
        project: b"arduino-lib-builder".to_vec(),
        ..Spec::nova()
    };
    assert!(!parse(&spec.build()).unwrap().descriptor.is_nova());
}

#[test]
fn scenario_image_for_another_chip() {
    let image = Spec {
        chip: CHIP_ESP32S3,
        ..Spec::nova()
    }
    .build();
    assert_eq!(parse(&image), Err(R::Chip));
}

#[test]
fn scenario_chip_revision_too_low() {
    let image = Spec {
        min_rev: 301,
        ..Spec::nova()
    }
    .build();
    assert_eq!(parse(&image), Err(R::ChipRevision));
}

#[test]
fn chip_revision_range_rules() {
    for (min, max, ok) in [
        (0, 0, true),
        (0, 0xFFFF, true),
        (100, 399, true),
        (300, 300, true),
        (0, 299, false),
        (0, 1, false),
    ] {
        let image = Spec {
            min_rev: min,
            max_rev: max,
            ..Spec::nova()
        }
        .build();
        assert_eq!(parse(&image).is_ok(), ok, "min {min} max {max}");
    }
}

#[test]
fn scenario_trailing_data_after_the_image() {
    let mut image = Spec::nova().build();
    image.extend([0xAA; 512]);
    assert_eq!(parse(&image), Err(R::Length));
}

#[test]
fn trailing_data_beyond_content_length_is_refused_too() {
    let mut image = Spec::nova().build();
    let len = image.len();
    image.extend([0xAA; 16]);
    assert_eq!(parse_split(&image, len, &[]), Err(R::Length));
}

#[test]
fn scenario_one_corrupted_byte() {
    let mut image = Spec::nova().build();
    image[200] ^= 0x01;
    assert_eq!(parse(&image), Err(R::Checksum));
    // Two flips that cancel in the XOR are still caught by the SHA-256.
    image[201] ^= 0x01;
    assert_eq!(parse(&image), Err(R::Sha256));
}

#[test]
fn scenario_truncated_image() {
    let image = Spec::nova().build();
    assert_eq!(
        parse_split(&image[..image.len() / 2], image.len(), &[]),
        Err(R::Length)
    );
}

#[test]
fn header_and_segment_rules() {
    let good = Spec::nova().build();
    let mut bad_magic = good.clone();
    bad_magic[0] = 0xE8;
    assert_eq!(parse(&bad_magic), Err(R::Magic));
    for count in [0u8, 17] {
        let mut b = good.clone();
        b[1] = count;
        assert_eq!(parse(&b), Err(R::SegmentCount));
    }
    let mut no_hash = good.clone();
    no_hash[23] = 0;
    assert_eq!(parse(&no_hash), Err(R::NoHash));
    let mut odd = good.clone();
    odd[28] = 0x03; // data_len of segment 0 no longer a multiple of 4
    assert_eq!(parse(&odd), Err(R::SegmentLength));
    let mut no_desc = good.clone();
    no_desc[32] ^= 0xFF;
    assert_eq!(parse(&no_desc), Err(R::NoAppDescriptor));
    // A first segment too small to hold a descriptor.
    let mut small = good;
    small[28..32].copy_from_slice(&64u32.to_le_bytes());
    assert_eq!(parse(&small), Err(R::NoAppDescriptor));
}

#[test]
fn every_single_byte_flip_of_the_fixture_is_refused() {
    let image = Spec::nova().build();
    for at in 0..image.len() {
        let mut b = image.clone();
        b[at] ^= 0x80;
        assert!(parse(&b).is_err(), "flip at {at} accepted");
    }
}

#[test]
fn every_truncation_of_the_fixture_is_refused() {
    let image = Spec::nova().build();
    for n in 0..image.len() {
        assert!(
            parse_split(&image[..n], image.len(), &[]).is_err(),
            "cut {n}"
        );
        assert!(
            parse_split(&image[..n], n, &[]).is_err(),
            "cut {n}, short length"
        );
    }
}

#[test]
fn refusal_is_sticky_and_names_a_reason() {
    let mut p = ImageParser::new(ESP32_REV_3_0, 1000);
    assert_eq!(p.feed(&[0u8; 24]), Err(R::Magic));
    assert_eq!(p.feed(&[0xE9]), Err(R::Magic));
    assert_eq!(p.finish(), Err(R::Magic));
    assert_eq!(R::Magic.as_str(), "magic");
}

fn dir_from(var: &str, default: &str) -> std::path::PathBuf {
    std::env::var_os(var)
        .map(Into::into)
        .unwrap_or_else(|| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(default))
}

/// The three images of the design's Context table. Skipped when absent: upstream binaries are
/// never committed (`NOVA_UPSTREAM_DIR`, `NOVA_TEST_IMAGE` override the default places).
#[test]
fn real_images_parse_to_the_recorded_fields() {
    let up = dir_from("NOVA_UPSTREAM_DIR", "../../.local/upstream/v6.0.0");
    let nova = dir_from(
        "NOVA_TEST_IMAGE",
        "../../firmware/esp32/dist/nova-test-esp32.bin",
    );
    let cases = [
        (nova, "nova-esp32", true),
        (
            up.join("openevse_wifi_v1.bin"),
            "arduino-lib-builder",
            false,
        ),
        (
            up.join("openevse_wifi_v1_16mb.bin"),
            "openevse_esp32_firmware",
            false,
        ),
    ];
    for (path, project, is_nova) in cases {
        let Ok(image) = std::fs::read(&path) else {
            eprintln!("skipped: {} absent", path.display());
            continue;
        };
        let v = parse(&image).unwrap_or_else(|r| panic!("{}: {r:?}", path.display()));
        assert_eq!(v.len as usize, image.len());
        assert_eq!(v.descriptor.project(), project.as_bytes());
        assert_eq!(v.descriptor.is_nova(), is_nova);
        // Split in odd pieces: same verdict.
        assert_eq!(
            parse_split(&image, image.len(), &[1, 23, 8, 4093, 1000, 7]),
            Ok(v)
        );
    }
}

fn arb_spec() -> impl Strategy<Value = Spec> {
    (
        prop::collection::vec(prop::collection::vec(any::<u8>(), 0..40usize), 0..4),
        0..200usize,
        prop::collection::vec(1..=255u8, 1..31),
    )
        .prop_map(|(extra, filler, project)| Spec {
            extra: extra
                .into_iter()
                .map(|mut s| {
                    s.truncate(s.len() / 4 * 4);
                    s
                })
                .collect(),
            filler: filler / 4 * 4,
            project,
            ..Spec::nova()
        })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(10_000))]

    #[test]
    fn arbitrary_bytes_never_panic(
        bytes in prop::collection::vec(any::<u8>(), 0..600),
        content_length in 0u32..2000,
        cuts in prop::collection::vec(1usize..64, 0..8),
    ) {
        let _ = parse_split(&bytes, content_length as usize, &cuts);
        // Bytes that look like an image up to the checksum.
        let mut shaped = Spec::nova().build();
        let n = bytes.len().min(shaped.len() - 24);
        shaped[24..24 + n].copy_from_slice(&bytes[..n]);
        let _ = parse_split(&shaped, content_length as usize, &cuts);
    }

    #[test]
    fn any_split_gives_the_verdict_of_one_feed(
        spec in arb_spec(),
        flip in prop::option::of((any::<prop::sample::Index>(), 1..=255u8)),
        cuts in prop::collection::vec(1usize..120, 0..12),
    ) {
        let mut image = spec.build();
        if let Some((at, x)) = flip {
            let i = at.index(image.len());
            image[i] ^= x;
        }
        prop_assert_eq!(parse_split(&image, image.len(), &cuts), parse(&image));
    }

    #[test]
    fn valid_images_parse(spec in arb_spec()) {
        let image = spec.build();
        let v = parse(&image).unwrap();
        prop_assert_eq!(v.len as usize, image.len());
        prop_assert_eq!(v.descriptor.project(), &spec.project[..]);
    }

    #[test]
    fn every_single_byte_flip_is_refused(
        spec in arb_spec(),
        at in any::<prop::sample::Index>(),
        x in 1..=255u8,
    ) {
        let mut image = spec.build();
        let i = at.index(image.len());
        image[i] ^= x;
        prop_assert!(parse(&image).is_err());
    }

    #[test]
    fn every_truncation_is_refused(spec in arb_spec(), keep in any::<prop::sample::Index>()) {
        let image = spec.build();
        let n = keep.index(image.len());
        prop_assert!(parse_split(&image[..n], image.len(), &[]).is_err());
        prop_assert!(parse_split(&image[..n], n, &[]).is_err());
    }

    /// The upload sends its first sector (at byte 4096, or at the end once `finish` passed) only
    /// after the foreign-image check, which needs the descriptor: it relies on this. Whatever the
    /// first 112 bytes and their split, once they are fed the image is refused or its descriptor
    /// is known.
    #[test]
    fn the_descriptor_is_known_by_byte_112_unless_refused(
        spec in arb_spec(),
        flips in prop::collection::vec((0usize..112, 1..=255u8), 0..3),
        cuts in prop::collection::vec(1usize..40, 0..8),
    ) {
        let mut image = spec.build();
        for (at, x) in flips {
            image[at] ^= x;
        }
        let mut p = ImageParser::new(ESP32_REV_3_0, image.len() as u32);
        let mut at = 0;
        for cut in cuts.into_iter().chain([112]) {
            let to = (at + cut).min(112);
            let _ = p.feed(&image[at..to]);
            at = to;
        }
        prop_assert!(p.refusal().is_some() || p.descriptor().is_some());
    }

    #[test]
    fn early_refusals_come_before_byte_4096(
        defect in 0..4usize,
        big in 4200..6000usize,
        junk in any::<u8>(),
    ) {
        let spec = Spec { filler: big / 4 * 4, ..Spec::nova() };
        let mut image = spec.build();
        let want = match defect {
            0 => { image[0] = 0xE9 ^ junk.max(1); R::Magic }
            1 => { image[12] = 1 + junk % 200; R::Chip }
            2 => { image[15..17].copy_from_slice(&(301 + u16::from(junk)).to_le_bytes()); R::ChipRevision }
            _ => { image[32] ^= junk.max(1); R::NoAppDescriptor }
        };
        prop_assert!(image.len() > 4096);
        let mut p = ImageParser::new(ESP32_REV_3_0, image.len() as u32);
        prop_assert_eq!(p.feed(&image[..4096]), Err(want));
    }
}
