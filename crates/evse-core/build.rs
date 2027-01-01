//! The words of the controller's two-line screen (change `m6-language-packs`, design D11), from
//! the `lcd.*` keys of the page's translation files: one table, a row per word and a column per
//! language. A word that is missing, not plain ASCII or too wide stops the build.

use std::path::Path;
use std::{env, fs};

/// In the order of `screen::Language`.
const LANGUAGES: [&str; 8] = ["en", "fr", "es", "de", "cs", "nl", "it", "pt"];

/// The keys and their columns, in the order of the rows that `screen.rs` reads: its states, its
/// prompts, then the labels of the second line. A figure follows a word of less than 16 columns.
const WORDS: [(&str, usize); 30] = [
    ("unknown", 16),
    ("ready", 11),
    ("pluggedIn", 11),
    ("charging", 9),
    ("hot", 11),
    ("off", 16),
    ("userPause", 16),
    ("updating", 16),
    ("seePage", 16),
    ("tapBadge", 16),
    ("unknownBadge", 16),
    ("rfidError", 16),
    ("addBadge", 16),
    ("badgeAdded", 16),
    ("badgeAlreadyStored", 16),
    ("badgeNotAdded", 16),
    ("pressStart", 16),
    ("limitReached", 16),
    ("scheduled", 16),
    ("waitingSun", 16),
    ("homePower", 16),
    ("tooLow", 16),
    ("starting", 16),
    ("disabled", 16),
    ("wifi", 16),
    ("reset", 16),
    ("confirm", 16),
    ("energy", 7),
    ("starts", 10),
    ("ends", 10),
];

fn main() {
    let locales = Path::new("../../web-ui/src/locales");
    let files = LANGUAGES.map(|code| {
        let path = locales.join(format!("{code}.json"));
        println!("cargo::rerun-if-changed={}", path.display());
        let text =
            fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
        serde_json::from_str::<serde_json::Value>(&text)
            .unwrap_or_else(|error| panic!("{}: {error}", path.display()))
    });
    let mut table = String::from("[\n");
    for (name, columns) in WORDS {
        let key = format!("lcd.{name}");
        let row: [&str; LANGUAGES.len()] = std::array::from_fn(|i| {
            let code = LANGUAGES[i];
            let Some(word) = files[i][&key].as_str().filter(|word| !word.is_empty()) else {
                panic!("{key} is missing in {code}.json");
            };
            assert!(
                word.bytes().all(|byte| (b' '..=b'~').contains(&byte)),
                "{key} in {code}.json is not plain ASCII: {word:?}"
            );
            assert!(
                word.len() <= columns,
                "{key} in {code}.json is {} characters, {columns} at most: {word:?}",
                word.len()
            );
            word
        });
        table.push_str(&format!("    {row:?},\n"));
    }
    table.push_str("]\n");
    let out = env::var("OUT_DIR").expect("cargo sets OUT_DIR");
    fs::write(Path::new(&out).join("lcd_words.rs"), table).expect("OUT_DIR is writable");
}
