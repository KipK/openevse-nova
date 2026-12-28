//! PN532 normal information frames (NXP UM0701-02 §6.2.1), without the I2C status byte.
//!
//! `00 00 FF LEN LCS TFI PD0..PDn DCS 00`, where `LEN` counts `TFI` and the data, `LEN + LCS`
//! and `TFI + PD0 + .. + DCS` are 0 modulo 256. Extended frames (§6.2.1.2) are refused: no reply
//! to the commands used here needs one.

/// Preamble and start code.
const START: [u8; 3] = [0x00, 0x00, 0xFF];
/// §6.2.1.3, sent by the reader when it received a command frame.
pub(crate) const ACK: [u8; 6] = [0x00, 0x00, 0xFF, 0x00, 0xFF, 0x00];
const HOST_TO_READER: u8 = 0xD4;
const READER_TO_HOST: u8 = 0xD5;
/// Frame identifier of the application level error frame (§6.2.1.5).
const ERROR_TFI: u8 = 0x7F;
/// Bytes of a frame around the command code and its parameters.
pub(crate) const OVERHEAD: usize = 8;

/// Why a reply was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameError {
    /// No preamble and start code.
    Start,
    /// The length or its checksum is wrong, or the frame is longer than what was read.
    Length,
    /// Data checksum.
    Checksum,
    /// The application level error frame: the reader refused the command.
    Refused,
    /// Wrong direction byte or command code.
    Unexpected,
}

/// Writes the frame of `command` (command code and parameters) and returns it.
pub(crate) fn encode<'a>(command: &[u8], out: &'a mut [u8]) -> &'a [u8] {
    let len = command.len() as u8 + 1;
    let end = command.len() + OVERHEAD;
    out[..3].copy_from_slice(&START);
    out[3] = len;
    out[4] = len.wrapping_neg();
    out[5] = HOST_TO_READER;
    out[6..6 + command.len()].copy_from_slice(command);
    out[end - 2] = sum(&out[5..end - 2]).wrapping_neg();
    out[end - 1] = 0x00;
    &out[..end]
}

/// The data of the reply to `command_code`, after the direction byte and the echoed code.
/// Whatever follows the data checksum is ignored: a read is longer than most replies.
pub(crate) fn parse(read: &[u8], command_code: u8) -> Result<&[u8], FrameError> {
    let rest = read.strip_prefix(&START).ok_or(FrameError::Start)?;
    let [len, lcs, rest @ ..] = rest else {
        return Err(FrameError::Length);
    };
    if *len == 0 || len.wrapping_add(*lcs) != 0 {
        return Err(FrameError::Length);
    }
    let len = usize::from(*len);
    let (body, dcs) = match (rest.get(..len), rest.get(len)) {
        (Some(body), Some(dcs)) => (body, *dcs),
        _ => return Err(FrameError::Length),
    };
    if sum(body).wrapping_add(dcs) != 0 {
        return Err(FrameError::Checksum);
    }
    match body {
        [ERROR_TFI] => Err(FrameError::Refused),
        [READER_TO_HOST, code, data @ ..] if *code == command_code.wrapping_add(1) => Ok(data),
        _ => Err(FrameError::Unexpected),
    }
}

fn sum(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0, |sum, byte| sum.wrapping_add(*byte))
}

#[cfg(test)]
mod tests {
    extern crate std;

    use proptest::prelude::*;

    use super::*;

    #[test]
    fn frames_of_the_user_manual() {
        let mut out = [0; 16];
        // GetFirmwareVersion.
        assert_eq!(
            encode(&[0x02], &mut out),
            [0x00, 0x00, 0xFF, 0x02, 0xFE, 0xD4, 0x02, 0x2A, 0x00]
        );
        let reply = [
            0x00, 0x00, 0xFF, 0x06, 0xFA, 0xD5, 0x03, 0x32, 0x01, 0x06, 0x07, 0xE8, 0x00,
        ];
        assert_eq!(parse(&reply, 0x02), Ok(&[0x32, 0x01, 0x06, 0x07][..]));
        assert_eq!(parse(&reply, 0x14), Err(FrameError::Unexpected));
        let error = [0x00, 0x00, 0xFF, 0x01, 0xFF, 0x7F, 0x81, 0x00];
        assert_eq!(parse(&error, 0x02), Err(FrameError::Refused));
        assert_eq!(parse(&ACK, 0x02), Err(FrameError::Length));
        // The host's own direction byte.
        let echoed = [0x00, 0x00, 0xFF, 0x02, 0xFE, 0xD4, 0x03, 0x29, 0x00];
        assert_eq!(parse(&echoed, 0x02), Err(FrameError::Unexpected));
    }

    proptest! {
        #[test]
        fn any_bytes_are_accepted_or_refused(bytes in prop::collection::vec(any::<u8>(), 0..80), code: u8) {
            let _ = parse(&bytes, code);
        }

        /// Same, past the start code and the length checksum.
        #[test]
        fn any_body_is_accepted_or_refused(len: u8, rest in prop::collection::vec(any::<u8>(), 0..80)) {
            let mut bytes = std::vec![0x00, 0x00, 0xFF, len, len.wrapping_neg()];
            bytes.extend(rest);
            let _ = parse(&bytes, 0x4A);
        }
    }
}
