//! The first-boot rule for the `nvs` partition (design D8; spec `config-storage` "Foreign
//! data is formatted, Nova data never is"): what the boot does with what it finds.
use config::{classify_nvs, NvsContent};

use crate::map::holds_map_data;

/// What the boot does with the partition.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BootContent {
    /// Erased: the map opens as is.
    Blank,
    /// Upstream ESP-IDF NVS only (and erased sectors): format.
    Upstream,
    /// What a format of the partition (an erase in address order) cut short leaves: erased
    /// sectors, then one partly erased sector that holds no map page (an upstream page-state
    /// word has at most 3 zero bits, and an erase only sets bits), then upstream or erased
    /// sectors as before. Format again.
    FormatCut,
    /// Anything else, Nova's map above all: opened as the map, never formatted. What does
    /// not load is read-only until a physical erase.
    Map,
}

/// The rule, fed every sector of the partition in address order.
#[derive(Default)]
pub struct BootScan {
    upstream: bool,
    cut: bool,
    map: bool,
    /// A sector before this one was not erased.
    written: bool,
}

impl BootScan {
    pub fn add(&mut self, sector: &[u8]) {
        match classify_nvs([sector]) {
            NvsContent::Blank => return,
            NvsContent::Upstream => self.upstream = true,
            // Only the first sector not erased can be the one a cut format left.
            NvsContent::Other if self.written || holds_map_data(sector) => self.map = true,
            NvsContent::Other => self.cut = true,
        }
        self.written = true;
    }

    pub fn content(&self) -> BootContent {
        match (self.map, self.cut, self.upstream) {
            (true, _, _) => BootContent::Map,
            (false, true, _) => BootContent::FormatCut,
            (false, false, true) => BootContent::Upstream,
            (false, false, false) => BootContent::Blank,
        }
    }
}
