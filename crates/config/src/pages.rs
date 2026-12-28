//! The settings pages that the installer may open, so that they do not ask for the password (change
//! `m3-settings-by-subject`, D1, D5).

/// A set of settings pages. Access, Electrical installation and Safety have no bit: nothing that
/// holds a `Pages` can say that they are open, not even a damaged record.
///
/// The bits are part of the flash format: a bit is never given to another page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pages(u16);

impl Pages {
    pub const NONE: Pages = Pages(0);
    pub const SCHEDULE: Pages = Pages(1 << 0);
    pub const SOLAR: Pages = Pages(1 << 1);
    pub const SHEDDING: Pages = Pages(1 << 2);
    pub const VEHICLE: Pages = Pages(1 << 3);
    pub const NETWORK: Pages = Pages(1 << 4);
    pub const MQTT: Pages = Pages(1 << 5);
    pub const MEASUREMENTS: Pages = Pages(1 << 6);
    pub const ENERGY: Pages = Pages(1 << 7);
    pub const FIRMWARE: Pages = Pages(1 << 8);
    /// The page Light; the controller display will share it (`m4-status-led` D7).
    pub const DISPLAY: Pages = Pages(1 << 9);
    /// Every page that can be open.
    pub const ALL: Pages = Pages((1 << 10) - 1);
    /// What is open until the installer chooses.
    pub const DEFAULT: Pages = Pages::SCHEDULE;

    /// Each page with its name in the API, in the order of the bits.
    pub const NAMED: [(&'static str, Pages); 10] = [
        ("schedule", Pages::SCHEDULE),
        ("solar", Pages::SOLAR),
        ("shedding", Pages::SHEDDING),
        ("vehicle", Pages::VEHICLE),
        ("network", Pages::NETWORK),
        ("mqtt", Pages::MQTT),
        ("measurements", Pages::MEASUREMENTS),
        ("energy", Pages::ENERGY),
        ("firmware", Pages::FIRMWARE),
        ("display", Pages::DISPLAY),
    ];

    /// The pages of a stored choice. A bit without a page, as one of a later image, is ignored.
    pub(crate) const fn from_bits(bits: u16) -> Pages {
        Pages(bits & Pages::ALL.0)
    }

    pub(crate) const fn bits(self) -> u16 {
        self.0
    }

    /// The pages of both sets.
    pub const fn with(self, other: Pages) -> Pages {
        Pages(self.0 | other.0)
    }

    /// Whether a page is in both sets.
    pub const fn meets(self, other: Pages) -> bool {
        self.0 & other.0 != 0
    }

    /// The page that the API calls `name`.
    pub fn named(name: &str) -> Option<Pages> {
        let page = Pages::NAMED.iter().find(|(known, _)| *known == name);
        page.map(|(_, page)| *page)
    }

    /// The names of the pages, in the order of the bits.
    pub fn names(self) -> impl Iterator<Item = &'static str> {
        let pages = Pages::NAMED
            .iter()
            .filter(move |(_, page)| self.meets(*page));
        pages.map(|(name, _)| *name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The flash format: a change of this table opens other pages than the ones that were chosen.
    #[test]
    fn each_page_keeps_its_bit_and_its_name() {
        let stored = [
            ("schedule", 0x0001),
            ("solar", 0x0002),
            ("shedding", 0x0004),
            ("vehicle", 0x0008),
            ("network", 0x0010),
            ("mqtt", 0x0020),
            ("measurements", 0x0040),
            ("energy", 0x0080),
            ("firmware", 0x0100),
            ("display", 0x0200),
        ];
        assert_eq!(Pages::NAMED.map(|(name, page)| (name, page.bits())), stored);
        let all = Pages::NAMED
            .iter()
            .fold(Pages::NONE, |s, (_, p)| s.with(*p));
        assert_eq!(all, Pages::ALL);
        assert_eq!(Pages::DEFAULT, Pages::SCHEDULE);
    }

    #[test]
    fn only_the_known_bits_are_pages() {
        assert_eq!(Pages::from_bits(0xFFFF), Pages::ALL);
        assert_eq!(Pages::from_bits(0xFC00), Pages::NONE);
        for name in ["access", "electrical", "safety", "", "Schedule"] {
            assert_eq!(Pages::named(name), None, "{name}");
        }
        for (name, page) in Pages::NAMED {
            assert_eq!(Pages::named(name), Some(page));
            assert!(page.names().eq([name]));
        }
    }

    #[test]
    fn sets_meet_on_a_common_page_only() {
        let two = Pages::SOLAR.with(Pages::MQTT);
        assert!(two.meets(Pages::MQTT) && two.meets(two) && Pages::ALL.meets(two));
        assert!(!two.meets(Pages::NETWORK));
        for set in [Pages::NONE, two, Pages::ALL] {
            assert!(!Pages::NONE.meets(set) && !set.meets(Pages::NONE));
        }
    }
}
