//! The little DER that keys and signatures need. Strict: one encoding per value.

pub(crate) const SEQUENCE: u8 = 0x30;
const INTEGER: u8 = 0x02;

/// Takes one element with this tag from the front of `input` and returns its content.
pub(crate) fn read<'a>(input: &mut &'a [u8], tag: u8) -> Option<&'a [u8]> {
    let [t, first, rest @ ..] = *input else {
        return None;
    };
    if *t != tag {
        return None;
    }
    // A long form is only legal when the shorter one cannot hold the length.
    let (len, rest) = match (*first, rest) {
        (len @ 0..=0x7f, rest) => (usize::from(len), rest),
        (0x81, [len @ 0x80..=0xff, rest @ ..]) => (usize::from(*len), rest),
        (0x82, [high @ 1..=0xff, low, rest @ ..]) => {
            (usize::from(u16::from_be_bytes([*high, *low])), rest)
        }
        _ => return None,
    };
    let (content, after) = rest.split_at_checked(len)?;
    *input = after;
    Some(content)
}

/// An integer that is zero or positive, without its sign byte.
pub(crate) fn unsigned<'a>(input: &mut &'a [u8]) -> Option<&'a [u8]> {
    match read(input, INTEGER)? {
        [] => None,
        [0] => Some(&[]),
        // A leading zero is there only to clear the sign bit of the next byte.
        [0, rest @ ..] => (rest[0] >= 0x80).then_some(rest),
        content => (content[0] < 0x80).then_some(content),
    }
}
