//! Secret call-site scan (change `m1-debug-console`, design D7 (3), task 1.3).
//!
//! The console log is readable on the LAN without a token, so no log line may carry a PIN,
//! a token, a request body or a Wi-Fi secret. This test tokenises every `.rs` file under
//! `crates/` and `firmware/` and fails when an argument of a `log` macro (`error! warn!
//! info! debug! trace!`, also as `log::info!`) or of `log_raw` names a secret-carrying
//! identifier, either as an expression or as an inline capture in the format string
//! (`"{pin}"`). An identifier is secret-carrying when one of its `_`-separated words, in
//! lower case (CamelCase split too, a plural `s` allowed), is in [`SECRET_WORDS`]; that covers `pin`, `new_pin`, `current_pin`, `token`,
//! `authorization`, `body`, `psk`, `wifi_psk`, `ap_psk`, `password`, `secret` as a path
//! segment or a field. A tripwire, not a proof: a raw buffer under an unrelated name is
//! caught only by review. A reviewed exception goes into [`ALLOWED`] with the reason; a
//! stale entry fails too.
//!
//! The tokenizer is not `syn`: it understands comments (nested), strings, raw strings, char
//! literals versus lifetimes, identifiers and brackets, which is all the scan needs and
//! adds no dependency.

use std::fs;
use std::path::{Path, PathBuf};

const LOG_MACROS: &[&str] = &["error", "warn", "info", "debug", "trace"];
const LOG_FUNCTIONS: &[&str] = &["log_raw"];
const SECRET_WORDS: &[&str] = &[
    "pin",
    "token",
    "authorization",
    "body",
    "psk",
    "password",
    "secret",
];

/// Reviewed exceptions: `(file relative to the repository root, flagged name, reason)`.
const ALLOWED: &[(&str, &str, &str)] = &[
    (
        "firmware/esp32/src/storage.rs",
        "pin_status",
        "`PinStatus` is a three-state enum (Unclaimed, Claimed, RecoveryRequired), no PIN",
    ),
    (
        "firmware/esp32/src/wifi.rs",
        "ap_password_is_default",
        "a bool: whether the AP password equals the shipped default, not the password",
    ),
];

#[derive(Debug, Clone, PartialEq, Eq)]
enum Tok {
    Ident(String),
    Str(String),
    Punct(char),
    Other,
}

struct Lexer {
    chars: Vec<char>,
    pos: usize,
    line: usize,
    out: Vec<(Tok, usize)>,
}

impl Lexer {
    fn peek(&self, ahead: usize) -> Option<char> {
        self.chars.get(self.pos + ahead).copied()
    }

    fn bump(&mut self) -> Option<char> {
        let c = self.chars.get(self.pos).copied()?;
        self.pos += 1;
        if c == '\n' {
            self.line += 1;
        }
        Some(c)
    }

    fn push(&mut self, tok: Tok, line: usize) {
        self.out.push((tok, line));
    }

    fn block_comment(&mut self) {
        let mut depth = 0usize;
        while let Some(c) = self.bump() {
            if c == '/' && self.peek(0) == Some('*') {
                self.bump();
                depth += 1;
            } else if c == '*' && self.peek(0) == Some('/') {
                self.bump();
                depth -= 1;
                if depth == 0 {
                    return;
                }
            }
        }
    }

    fn string(&mut self) -> String {
        let mut text = String::new();
        while let Some(c) = self.bump() {
            match c {
                '"' => break,
                '\\' => {
                    text.push(c);
                    if let Some(n) = self.bump() {
                        text.push(n);
                    }
                }
                _ => text.push(c),
            }
        }
        text
    }

    /// At `r`, `r#`, `br`: a raw string starts here when hashes then a quote follow.
    fn raw_string_start(&self) -> Option<(usize, usize)> {
        let mut ahead = 0;
        if self.peek(ahead) == Some('b') {
            ahead += 1;
        }
        if self.peek(ahead) != Some('r') {
            return None;
        }
        ahead += 1;
        let mut hashes = 0;
        while self.peek(ahead) == Some('#') {
            hashes += 1;
            ahead += 1;
        }
        (self.peek(ahead) == Some('"')).then_some((ahead + 1, hashes))
    }

    fn raw_string(&mut self, prefix: usize, hashes: usize) -> String {
        for _ in 0..prefix {
            self.bump();
        }
        let mut text = String::new();
        while let Some(c) = self.bump() {
            if c == '"' && (0..hashes).all(|i| self.peek(i) == Some('#')) {
                for _ in 0..hashes {
                    self.bump();
                }
                break;
            }
            text.push(c);
        }
        text
    }

    fn char_or_lifetime(&mut self) {
        self.bump(); // the quote
        if self.peek(0) == Some('\\') {
            // Escaped char literal: up to the closing quote.
            self.bump();
            self.bump();
            while let Some(c) = self.bump() {
                if c == '\'' {
                    break;
                }
            }
        } else if self.peek(1) == Some('\'') {
            self.bump();
            self.bump();
        }
        // Otherwise a lifetime: the quote is gone, its name lexes as an identifier.
    }
}

fn lex(source: &str) -> Vec<(Tok, usize)> {
    let mut lx = Lexer {
        chars: source.chars().collect(),
        pos: 0,
        line: 1,
        out: Vec::new(),
    };
    while let Some(c) = lx.peek(0) {
        let line = lx.line;
        if c.is_whitespace() {
            lx.bump();
        } else if c == '/' && lx.peek(1) == Some('/') {
            while lx.peek(0).is_some_and(|c| c != '\n') {
                lx.bump();
            }
        } else if c == '/' && lx.peek(1) == Some('*') {
            lx.block_comment();
        } else if let Some((prefix, hashes)) = lx.raw_string_start() {
            let text = lx.raw_string(prefix, hashes);
            lx.push(Tok::Str(text), line);
        } else if c == '"' {
            lx.bump();
            let text = lx.string();
            lx.push(Tok::Str(text), line);
        } else if c == '\'' {
            lx.char_or_lifetime();
            lx.push(Tok::Other, line);
        } else if c.is_alphabetic() || c == '_' {
            let mut name = String::new();
            while let Some(c) = lx.peek(0).filter(|c| c.is_alphanumeric() || *c == '_') {
                name.push(c);
                lx.bump();
            }
            // A byte string `b"..."` lexes as the identifier `b` then the string.
            lx.push(Tok::Ident(name), line);
        } else if c.is_ascii_digit() {
            while lx.peek(0).is_some_and(|c| c.is_alphanumeric() || c == '_') {
                lx.bump();
            }
            lx.push(Tok::Other, line);
        } else {
            lx.bump();
            lx.push(Tok::Punct(c), line);
        }
    }
    lx.out
}

/// Words of an identifier: split on `_` and on lower-to-upper changes (`PinRecord`).
fn words(name: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut prev_lower = false;
    for c in name.chars() {
        if c == '_' || (c.is_uppercase() && prev_lower) {
            out.push(String::new());
        }
        if c != '_' {
            out.last_mut().unwrap().push(c.to_ascii_lowercase());
        }
        prev_lower = c.is_lowercase() || c.is_ascii_digit();
    }
    out
}

/// A word counts when it is a secret word or its plural (`tokens`, `pins`, `secrets`).
fn is_secret_name(name: &str) -> bool {
    words(name).iter().any(|word| {
        let singular = word.strip_suffix('s').unwrap_or(word);
        SECRET_WORDS.contains(&word.as_str()) || SECRET_WORDS.contains(&singular)
    })
}

/// Names captured inline in a format string: `{pin}`, `{pin:?}`, `{pin:>8}`; `{{` is a brace.
fn inline_captures(format: &str) -> Vec<String> {
    let chars: Vec<char> = format.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '{' && chars.get(i + 1) == Some(&'{') {
            i += 2;
        } else if chars[i] == '{' {
            let name: String = chars[i + 1..]
                .iter()
                .take_while(|c| c.is_alphanumeric() || **c == '_')
                .collect();
            if name.chars().next().is_some_and(|c| !c.is_ascii_digit()) {
                out.push(name);
            }
            i += 1;
        } else {
            i += 1;
        }
    }
    out
}

#[derive(Debug, PartialEq, Eq)]
struct Finding {
    line: usize,
    call: String,
    name: String,
}

/// Every secret-named argument of a log call in `source`.
fn scan(source: &str) -> Vec<Finding> {
    let toks = lex(source);
    let mut findings = Vec::new();
    for (i, (tok, _)) in toks.iter().enumerate() {
        let Tok::Ident(name) = tok else { continue };
        let next = toks.get(i + 1).map(|(t, _)| t);
        let after = toks.get(i + 2).map(|(t, _)| t);
        let is_macro = LOG_MACROS.contains(&name.as_str())
            && next == Some(&Tok::Punct('!'))
            && matches!(after, Some(Tok::Punct('(' | '[' | '{')));
        let is_function = LOG_FUNCTIONS.contains(&name.as_str())
            && next == Some(&Tok::Punct('('))
            && !matches!(i.checked_sub(1).map(|p| &toks[p].0), Some(Tok::Ident(k)) if k == "fn");
        if !is_macro && !is_function {
            continue;
        }
        let open = if is_macro { i + 2 } else { i + 1 };
        let mut depth = 0usize;
        for (arg, arg_line) in &toks[open..] {
            match arg {
                Tok::Punct('(' | '[' | '{') => depth += 1,
                Tok::Punct(')' | ']' | '}') => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                Tok::Ident(n) if is_secret_name(n) => findings.push(Finding {
                    line: *arg_line,
                    call: name.clone(),
                    name: n.clone(),
                }),
                Tok::Str(text) => {
                    for n in inline_captures(text)
                        .into_iter()
                        .filter(|n| is_secret_name(n))
                    {
                        findings.push(Finding {
                            line: *arg_line,
                            call: name.clone(),
                            name: n,
                        });
                    }
                }
                _ => {}
            }
        }
    }
    findings
}

fn root() -> PathBuf {
    // Read at run time so a moved build tree still finds the sources.
    let manifest_dir = std::env::var("CARGO_MANIFEST_DIR").expect("run by cargo");
    Path::new(&manifest_dir)
        .join("../..")
        .canonicalize()
        .unwrap()
}

/// Every `.rs` file under `dir`, skipping build output and hidden directories.
fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if path.is_dir() {
            if name != "target" && !name.starts_with('.') {
                rust_files(&path, out);
            }
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

#[test]
fn scenario_no_log_call_names_a_secret() {
    let root = root();
    let mut files = Vec::new();
    for dir in ["crates", "firmware"] {
        rust_files(&root.join(dir), &mut files);
    }
    files.sort();
    assert!(files.len() > 20, "scan found only {} files", files.len());
    // read_dir errors are skipped, so check the scan really reached the firmware.
    assert!(
        files.contains(&root.join("firmware/esp32/src/main.rs")),
        "firmware/esp32/src/main.rs not scanned"
    );

    let mut violations = Vec::new();
    let mut used = vec![false; ALLOWED.len()];
    for file in &files {
        let rel = file
            .strip_prefix(&root)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        let source = fs::read_to_string(file).unwrap_or_else(|e| panic!("{rel}: {e}"));
        for f in scan(&source) {
            let allowed = ALLOWED
                .iter()
                .position(|(path, name, _)| *path == rel && *name == f.name);
            match allowed {
                Some(k) => used[k] = true,
                None => violations.push(format!(
                    "{rel}:{}: `{}!` argument names `{}`",
                    f.line, f.call, f.name
                )),
            }
        }
    }
    assert!(
        violations.is_empty(),
        "log calls naming a secret-carrying identifier (design D7 (3)); fix the call or add a \
         reviewed entry to ALLOWED:\n{}",
        violations.join("\n")
    );
    for (k, (path, name, _)) in ALLOWED.iter().enumerate() {
        assert!(used[k], "stale ALLOWED entry: {path} `{name}`");
    }
}

fn names(source: &str) -> Vec<String> {
    scan(source).into_iter().map(|f| f.name).collect()
}

#[test]
fn planted_secret_arguments_are_found() {
    assert_eq!(names(r#"fn f() { info!("{}", pin); }"#), ["pin"]);
    assert_eq!(names(r#"fn f() { warn!("{:?}", body); }"#), ["body"]);
    assert_eq!(names(r#"fn f() { info!("{}", wifi_psk); }"#), ["wifi_psk"]);
    // Other spellings of the same leak.
    assert_eq!(
        names(r#"fn f() { log::info!("x {}", new_pin); }"#),
        ["new_pin"]
    );
    assert_eq!(names(r#"fn f() { debug!("{:?}", req.body); }"#), ["body"]);
    assert_eq!(names(r#"fn f() { info!("pin is {pin}"); }"#), ["pin"]);
    assert_eq!(
        names(r#"fn f() { error!("{current_pin:?}"); }"#),
        ["current_pin"]
    );
    assert_eq!(
        names(r#"fn f() { trace!("{}", cfg.ap_psk.len()); }"#),
        ["ap_psk"]
    );
    assert_eq!(names(r#"fn f() { warn!("{}", Token::new()); }"#), ["Token"]);
    assert_eq!(
        names(r#"fn f() { info!("{}", authorization); }"#),
        ["authorization"]
    );
    assert_eq!(names(r#"fn f() { info!("{}", password); }"#), ["password"]);
    assert_eq!(names(r#"fn f() { info!("{}", secret); }"#), ["secret"]);
    assert_eq!(names(r#"fn f() { log_raw(body); }"#), ["body"]);
    assert_eq!(names(r#"fn f() { info!["{}", pin]; }"#), ["pin"]);
    assert_eq!(
        names(r#"fn f() { info!("{:?}", PinRecord::default()); }"#),
        ["PinRecord"]
    );
    assert_eq!(names(r#"fn f() { info!("{:?}", s.tokens); }"#), ["tokens"]);
    assert_eq!(names(r#"fn f() { info!("{secrets:?}"); }"#), ["secrets"]);
    // Nested in an argument, and over several lines.
    assert_eq!(
        names("fn f() {\n info!(\n  \"{}\",\n  hex(&pin[..2])\n );\n}"),
        ["pin"]
    );
    let found = scan("fn f() {\n\n  info!(\"{}\", pin);\n}");
    assert_eq!(found[0].line, 3);
}

#[test]
fn clean_code_is_not_flagged() {
    // Secret words outside log arguments, in comments, in plain message text, as format
    // escapes, in other macros, in the definition of `log_raw`, or inside longer words.
    let clean = r##"
        // info!("{}", pin);
        /* warn!("{}", body); /* nested */ info!("{}", psk); */
        fn log_raw(body: &[u8]) {}
        fn g(pin: u8, body: &str) {
            let s = r#"info!("{}", pin)"#;
            println!("{}", pin);
            assert_eq!(body, "x");
            info!("pin set, body ignored, token refused");
            info!("braces {{pin}} {}", count);
            info!("{}", pinned);
            info!("{}", spinning_wheel);
            info!("{}", 'p');
            let r: &'static str = "x";
            info!("{}", r);
            let info = 1; let _ = info;
        }
    "##;
    assert_eq!(names(clean), Vec::<String>::new());
}
