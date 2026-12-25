//! Source scanning helpers shared by the structural tests (`mqtt_never_acts.rs`,
//! `grid_readings_built_by_dispatch.rs`). Integration test files cannot import each other, so each
//! includes this module with `mod scan;`.
#![allow(dead_code)] // each test file uses a subset

use std::path::{Path, PathBuf};

pub fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

/// The source with comments replaced by spaces (newlines kept, so line numbers hold).
pub fn strip_comments(src: &str) -> String {
    let b = src.as_bytes();
    let mut out = String::with_capacity(src.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'/' && b.get(i + 1) == Some(&b'/') {
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
        } else if b[i] == b'/' && b.get(i + 1) == Some(&b'*') {
            let mut depth = 0;
            while i < b.len() {
                if b[i] == b'/' && b.get(i + 1) == Some(&b'*') {
                    depth += 1;
                    i += 2;
                } else if b[i] == b'*' && b.get(i + 1) == Some(&b'/') {
                    depth -= 1;
                    i += 2;
                    if depth == 0 {
                        break;
                    }
                } else {
                    if b[i] == b'\n' {
                        out.push('\n');
                    }
                    i += 1;
                }
            }
        } else if b[i] == b'"' {
            // A string literal: copy it whole, `//` inside is not a comment.
            out.push('"');
            i += 1;
            while i < b.len() && b[i] != b'"' {
                if b[i] == b'\\' && i + 1 < b.len() {
                    out.push(b[i] as char);
                    i += 1;
                }
                out.push(b[i] as char);
                i += 1;
            }
            if i < b.len() {
                out.push('"');
                i += 1;
            }
        } else {
            let start = i;
            i += 1;
            while i < b.len() && (b[i] & 0xC0) == 0x80 {
                i += 1;
            }
            out.push_str(&src[start..i]);
        }
    }
    out
}

/// Words of an identifier: split on `_` and on a lower-to-upper case change, lowercased.
pub fn words(ident: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut prev_lower = false;
    for c in ident.chars() {
        if (c == '_' || (c.is_uppercase() && prev_lower)) && !cur.is_empty() {
            out.push(core::mem::take(&mut cur).to_lowercase());
        }
        if c != '_' {
            cur.push(c);
        }
        prev_lower = c.is_lowercase() || c.is_ascii_digit();
    }
    if !cur.is_empty() {
        out.push(cur.to_lowercase());
    }
    out
}

/// Skips spaces; returns the identifier at `*i` (empty if none) and moves past it.
pub fn ident(b: &[u8], i: &mut usize) -> String {
    while *i < b.len() && b[*i].is_ascii_whitespace() {
        *i += 1;
    }
    let start = *i;
    while *i < b.len() && (b[*i].is_ascii_alphanumeric() || b[*i] == b'_') {
        *i += 1;
    }
    String::from_utf8_lossy(&b[start..*i]).into_owned()
}

pub fn eat(b: &[u8], i: &mut usize, tok: &str) -> bool {
    while *i < b.len() && b[*i].is_ascii_whitespace() {
        *i += 1;
    }
    if b[*i..].starts_with(tok.as_bytes()) {
        *i += tok.len();
        true
    } else {
        false
    }
}

/// Leaf paths of the use tree or path at `*i`, below `prefix` (`self` names the prefix itself,
/// `as` renames are dropped).
pub fn tree(b: &[u8], i: &mut usize, prefix: &str, out: &mut Vec<String>) {
    let join = |p: &str, n: &str| {
        if p.is_empty() {
            n.to_owned()
        } else {
            format!("{p}::{n}")
        }
    };
    if eat(b, i, "{") {
        loop {
            if eat(b, i, "}") {
                return;
            }
            tree(b, i, prefix, out);
            eat(b, i, ",");
            if *i >= b.len() {
                return;
            }
        }
    }
    let name = ident(b, i);
    if name.is_empty() {
        out.push(join(prefix, "?"));
        return;
    }
    let path = if name == "self" {
        prefix.to_owned()
    } else {
        join(prefix, &name)
    };
    if eat(b, i, "::") {
        tree(b, i, &path, out);
    } else {
        let save = *i;
        if ident(b, i) == "as" {
            ident(b, i);
        } else {
            *i = save;
        }
        out.push(path);
    }
}

/// Every path of `src` under `root` (`crate::`, `api::`), without it, comments stripped.
pub fn paths_under(src: &str, root: &str) -> Vec<String> {
    let code = strip_comments(src);
    let b = code.as_bytes();
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(at) = code[from..].find(root) {
        let start = from + at;
        from = start + root.len();
        if start > 0 && (b[start - 1].is_ascii_alphanumeric() || b[start - 1] == b'_') {
            continue;
        }
        tree(b, &mut { from }, "", &mut out);
    }
    out
}

/// Every `crate::` path of `src` (comments stripped), and a `super::` entry for each `super::...`.
pub fn crate_paths(src: &str) -> Vec<String> {
    let mut out = paths_under(src, "crate::");
    out.extend(
        paths_under(src, "super::")
            .iter()
            .map(|_| "super::".to_owned()),
    );
    out
}
