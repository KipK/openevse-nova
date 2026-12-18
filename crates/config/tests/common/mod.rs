#![allow(dead_code)]
//! Test helpers: an independent CRC-32 and postcard builders, so tests can forge
//! envelopes with a valid check without using the crate's own encoder.

pub fn crc32(data: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

pub fn envelope(key: u8, version: u8, payload: &[u8]) -> Vec<u8> {
    let mut v = vec![key, version];
    v.extend_from_slice(payload);
    let crc = crc32(&v);
    v.extend_from_slice(&crc.to_le_bytes());
    v
}

pub fn varint(mut n: u64) -> Vec<u8> {
    let mut out = Vec::new();
    loop {
        let b = (n & 0x7f) as u8;
        n >>= 7;
        if n == 0 {
            out.push(b);
            return out;
        }
        out.push(b | 0x80);
    }
}

pub fn string(s: &str) -> Vec<u8> {
    let mut v = varint(s.len() as u64);
    v.extend_from_slice(s.as_bytes());
    v
}

pub fn golden(name: &str) -> Vec<u8> {
    let path = format!("{}/tests/golden/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

/// v1 user record: `off` selects mode Off; `temporary` is (limit, set_at, until).
pub fn user_bytes(off: bool, permanent_ma: u32, temporary: Option<(u32, u64, u64)>) -> Vec<u8> {
    let mut p = varint(u64::from(off));
    p.extend(varint(u64::from(permanent_ma)));
    match temporary {
        None => p.push(0),
        Some((limit, set_at, until)) => {
            p.push(1);
            p.extend(varint(u64::from(limit)));
            p.extend(varint(set_at));
            p.extend(varint(until));
        }
    }
    envelope(1, 1, &p)
}

pub fn installer_bytes(max_ma: u32) -> Vec<u8> {
    envelope(2, 1, &varint(u64::from(max_ma)))
}

/// v2 installer record (m2-phases-energy-meter D9): the maximum, then the phase count as one
/// byte (postcard `u8`).
pub fn installer_v2_bytes(max_ma: u32, phases: u8) -> Vec<u8> {
    let mut p = varint(u64::from(max_ma));
    p.push(phases);
    envelope(2, 2, &p)
}

/// v1 credentials record: alg 1, 10000 iterations, the given salt and hash bytes.
pub fn credentials_bytes(salt: u8, hash: u8) -> Vec<u8> {
    let mut p = vec![1u8];
    p.extend(varint(10_000));
    p.extend([salt; 16]);
    p.extend([hash; 32]);
    envelope(4, 1, &p)
}

/// System payload for the v1 schema, with no extra host names.
pub fn system_payload(mv: u32, host: &str, ssid: &str, psk: &str, sntp: &str) -> Vec<u8> {
    system_payload_with(mv, host, ssid, psk, sntp, &[])
}

/// System payload for the v1 schema with a list of extra host names (postcard: a varint
/// count, then each name as a length-prefixed string).
pub fn system_payload_with(
    mv: u32,
    host: &str,
    ssid: &str,
    psk: &str,
    sntp: &str,
    extra: &[&str],
) -> Vec<u8> {
    let mut p = varint(u64::from(mv));
    for s in [host, ssid, psk, sntp] {
        p.extend(string(s));
    }
    p.extend(varint(extra.len() as u64));
    for n in extra {
        p.extend(string(n));
    }
    p
}

/// v1 provisioning record: the AP password as a postcard string.
pub fn provisioning_bytes(ap_psk: &str) -> Vec<u8> {
    envelope(5, 1, &string(ap_psk))
}
