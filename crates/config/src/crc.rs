/// CRC-32/ISO-HDLC (zlib, reflected, polynomial 0xEDB88320). Bitwise: records are short
/// ([`MAX_RECORD_LEN`](crate::MAX_RECORD_LEN)) and written rarely, so a table would only cost flash.
/// Public for the rows of the session history (`nvs-map`).
pub fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

#[cfg(test)]
mod tests {
    use super::crc32;

    #[test]
    fn check_value() {
        // Standard CRC-32 check value.
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(crc32(b""), 0);
    }
}
