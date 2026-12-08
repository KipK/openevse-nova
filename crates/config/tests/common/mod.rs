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

/// System payload for the v1 schema.
pub fn system_payload(mv: u32, host: &str, ssid: &str, psk: &str, sntp: &str) -> Vec<u8> {
    let mut p = varint(u64::from(mv));
    for s in [host, ssid, psk, sntp] {
        p.extend(string(s));
    }
    p
}
