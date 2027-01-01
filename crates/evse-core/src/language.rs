//! The languages of the web page that Nova can keep beside English (change `m6-language-packs`,
//! design D1). The screen has its own, [`crate::screen::Language`].

/// A pack is the locale file of the page, compressed, and no larger than this.
pub const PACK_MAX_BYTES: u32 = 28_608;
/// How many Nova keeps.
pub const PACKS_KEPT: usize = 3;

/// In the order of the number that a pack has on the flash: append only.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PackCode {
    Fr,
    Es,
    De,
    Cs,
    Nl,
    It,
    Pt,
    Zh,
    Ja,
    Ko,
}

impl PackCode {
    pub const ALL: [PackCode; 10] = [
        PackCode::Fr,
        PackCode::Es,
        PackCode::De,
        PackCode::Cs,
        PackCode::Nl,
        PackCode::It,
        PackCode::Pt,
        PackCode::Zh,
        PackCode::Ja,
        PackCode::Ko,
    ];

    pub fn code(self) -> &'static str {
        // Not a `match`: the ESP32 linker script would keep its table in RAM.
        static CODES: [&str; PackCode::ALL.len()] =
            ["fr", "es", "de", "cs", "nl", "it", "pt", "zh", "ja", "ko"];
        CODES[self as usize]
    }

    pub fn parse(code: &[u8]) -> Option<PackCode> {
        PackCode::ALL
            .into_iter()
            .find(|pack| pack.code().as_bytes() == code)
    }

    pub fn number(self) -> u8 {
        self as u8
    }

    pub fn from_number(number: u8) -> Option<PackCode> {
        PackCode::ALL.get(usize::from(number)).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ten_codes_keep_their_numbers() {
        let codes = ["fr", "es", "de", "cs", "nl", "it", "pt", "zh", "ja", "ko"];
        for (number, code) in (0..).zip(codes) {
            let pack = PackCode::parse(code.as_bytes()).unwrap();
            assert_eq!((pack.number(), pack.code()), (number, code));
            assert_eq!(PackCode::from_number(number), Some(pack));
        }
        for other in [&b"en"[..], b"xx", b"", b"FR"] {
            assert_eq!(PackCode::parse(other), None);
        }
        assert_eq!(PackCode::from_number(10), None);
    }
}
