//! Workspace policy for the unsafe-code lint (change `m1-api-v1`, design D13, task 5.2).
//!
//! `InstallerGrant::new` is `unsafe` so that the compiler confines who can create an
//! installer grant. These tests check that the confinement holds for the whole workspace:
//! - the `[lints]` tables: every member inherits the workspace `forbid`, except `rapi` and
//!   `api`, which `deny` and otherwise copy the workspace table;
//! - every `.rs` file of every member (`src/`, `tests/`, `examples/`, `benches/`, build
//!   scripts, doc comments): the lint is named only in `deny`/`forbid` attributes, or in an
//!   `allow` at one of the three D13 sites; any other level (`allow`, `expect`, `warn`, also
//!   inside `cfg_attr` or a macro) and any other mention fail;
//! - no Cargo config, CI workflow or build script lowers the lint;
//! - nothing under `firmware/` names `InstallerGrant`;
//! - scenario "Grant created elsewhere": `unsafe { InstallerGrant::new(0) }` fails to build
//!   in a rapi example, a rapi integration test and an `api` module outside `auth`.
//!
//! It lives in `rapi`, which defines the grant, and reads the whole workspace. The lint name
//! is never spelled out in this file, so the scan covers it like any other.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use toml_edit::{DocumentMut, Item, Value};

const LINT: &str = concat!("unsafe", "_code");

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

fn manifest(path: &Path) -> DocumentMut {
    let text = fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    text.parse()
        .unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// Member directories, expanding the `dir/*` patterns the workspace uses.
fn members(root: &Path) -> Vec<PathBuf> {
    let ws = manifest(&root.join("Cargo.toml"));
    let patterns = ws["workspace"]["members"]
        .as_array()
        .expect("workspace.members");
    let mut out = Vec::new();
    for pattern in patterns {
        let pattern = pattern.as_str().expect("member pattern");
        if let Some(dir) = pattern.strip_suffix("/*") {
            for entry in fs::read_dir(root.join(dir)).unwrap() {
                let path = entry.unwrap().path();
                if path.join("Cargo.toml").is_file() {
                    out.push(path);
                }
            }
        } else {
            assert!(
                !pattern.contains('*'),
                "unsupported member pattern {pattern}"
            );
            out.push(root.join(pattern));
        }
    }
    out.sort();
    assert!(out.len() >= 4, "members: {out:?}");
    out
}

fn package_name(dir: &Path) -> String {
    let doc = manifest(&dir.join("Cargo.toml"));
    doc["package"]["name"]
        .as_str()
        .expect("package.name")
        .to_owned()
}

fn rel(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap()
        .to_string_lossy()
        .replace('\\', "/")
}

/// `(dotted key, value)` pairs of a TOML table, inline tables included, sorted.
fn flatten(item: &Item) -> Vec<(String, String)> {
    fn walk(prefix: &str, item: &Item, out: &mut Vec<(String, String)>) {
        if let Some(table) = item.as_table_like() {
            for (key, value) in table.iter() {
                let key = if prefix.is_empty() {
                    key.to_owned()
                } else {
                    format!("{prefix}.{key}")
                };
                walk(&key, value, out);
            }
        } else if let Some(value) = item.as_value() {
            // Lint levels are strings or `{ level, priority }` tables; anything else is
            // compared by its debug form.
            let value = match value {
                Value::String(s) => format!("{:?}", s.value()),
                Value::Boolean(b) => b.value().to_string(),
                Value::Integer(i) => i.value().to_string(),
                other => format!("{other:?}"),
            };
            out.push((prefix.to_owned(), value));
        }
    }
    let mut out = Vec::new();
    walk("", item, &mut out);
    out.sort();
    out
}

fn lint_key() -> String {
    format!("rust.{LINT}")
}

#[test]
fn lint_tables_forbid_everywhere_but_rapi_and_api() {
    let root = root();
    let ws = manifest(&root.join("Cargo.toml"));
    let ws_lints = ws
        .get("workspace")
        .and_then(|w| w.get("lints"))
        .expect("[workspace.lints]");
    let mut ws_rest = flatten(ws_lints);
    let forbid = (lint_key(), "\"forbid\"".to_owned());
    assert!(ws_rest.contains(&forbid), "workspace: {ws_rest:?}");
    ws_rest.retain(|(k, _)| *k != lint_key());

    let mut deny_members = Vec::new();
    for dir in members(&root) {
        let name = package_name(&dir);
        let doc = manifest(&dir.join("Cargo.toml"));
        let lints = flatten(
            doc.get("lints")
                .unwrap_or_else(|| panic!("{name}: no [lints]")),
        );
        if matches!(name.as_str(), "rapi" | "api") {
            let deny = (lint_key(), "\"deny\"".to_owned());
            assert!(lints.contains(&deny), "{name}: {lints:?}");
            let rest: Vec<_> = lints
                .into_iter()
                .filter(|(k, _)| *k != lint_key())
                .collect();
            assert_eq!(
                rest, ws_rest,
                "{name}: other lints differ from the workspace"
            );
            deny_members.push(name);
        } else {
            let inherit = vec![("workspace".to_owned(), "true".to_owned())];
            assert_eq!(lints, inherit, "{name} must inherit [workspace.lints]");
        }
    }
    deny_members.sort();
    assert_eq!(deny_members, ["api", "rapi"]);
}

/// Spec "Normal commands" in any build configuration: `rapi` has no cargo features.
#[test]
fn rapi_has_no_cargo_features() {
    let doc = manifest(&Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml"));
    assert!(doc.get("features").is_none());
}

/// Every attribute (`#[..]`, `#![..]`) in `text`: byte span and text without whitespace.
fn attributes(text: &str) -> Vec<(usize, usize, String)> {
    let b = text.as_bytes();
    let skip_ws = |mut j: usize| {
        while b.get(j).is_some_and(u8::is_ascii_whitespace) {
            j += 1;
        }
        j
    };
    let mut out = Vec::new();
    for start in (0..b.len()).filter(|&i| b[i] == b'#') {
        let mut j = skip_ws(start + 1);
        if b.get(j) == Some(&b'!') {
            j = skip_ws(j + 1);
        }
        if b.get(j) != Some(&b'[') {
            continue;
        }
        let mut depth = 0usize;
        let mut end = b.len();
        for (k, &c) in b.iter().enumerate().skip(j) {
            match c {
                b'[' => depth += 1,
                b']' => {
                    depth -= 1;
                    if depth == 0 {
                        end = k + 1;
                        break;
                    }
                }
                _ => {}
            }
        }
        let attr = text[start..end].split_whitespace().collect::<String>();
        out.push((start, end, attr));
    }
    out
}

/// The name of the call whose parentheses directly enclose byte `at` (`allow` in
/// `cfg_attr(x,allow(<lint>))`).
fn enclosing_call(attr: &str, at: usize) -> &str {
    let b = attr.as_bytes();
    let mut depth = 0usize;
    for i in (0..at).rev() {
        match b[i] {
            b')' => depth += 1,
            b'(' if depth == 0 => {
                let name_start = attr[..i]
                    .rfind(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | ':' | '$')))
                    .map_or(0, |p| p + 1);
                return &attr[name_start..i];
            }
            b'(' => depth -= 1,
            _ => {}
        }
    }
    ""
}

/// The attribute lines around line `line` plus the item they apply to, joined by spaces.
fn site(text: &str, line: usize) -> String {
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    let mut first = line;
    while first > 0 && lines[first - 1].starts_with("#[") {
        first -= 1;
    }
    let mut last = line;
    while lines.get(last).is_some_and(|l| l.starts_with("#[")) {
        last += 1;
    }
    lines[first..=last.min(lines.len() - 1)].join(" ")
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy();
        if path.is_dir() {
            if !name.starts_with("target") {
                rust_files(&path, out);
            }
        } else if name.ends_with(".rs") {
            out.push(path);
        }
    }
}

/// Every lint attribute in the workspace that lowers the unsafe-code lint, as
/// `(file, site)`, and every other mention of the lint as an error.
fn lowering_sites(root: &Path) -> (Vec<(String, String)>, Vec<String>) {
    let mut sites = Vec::new();
    let mut errors = Vec::new();
    for dir in members(root) {
        let mut files = Vec::new();
        rust_files(&dir, &mut files);
        for file in files {
            let name = rel(root, &file);
            let text = fs::read_to_string(&file).unwrap();
            let attrs = attributes(&text);
            let lower = text.to_ascii_lowercase();
            // Every mention must sit in a parsed attribute, so the scan classifies each one;
            // comments, strings and odd syntax are refused.
            let in_attrs: usize = attrs
                .iter()
                .map(|(start, end, _)| lower[*start..*end].matches(LINT).count())
                .sum();
            if lower.matches(LINT).count() != in_attrs {
                errors.push(format!("{name}: {LINT} named outside a lint attribute"));
            }
            for (start, _, attr) in &attrs {
                let attr = attr.to_ascii_lowercase();
                for (at, _) in attr.match_indices(LINT) {
                    if !matches!(enclosing_call(&attr, at), "deny" | "forbid") {
                        let line = text[..*start].matches('\n').count();
                        sites.push((name.clone(), site(&text, line)));
                    }
                }
            }
        }
    }
    sites.sort();
    (sites, errors)
}

fn allowed_sites() -> Vec<(String, String)> {
    let allow = format!("{}[allow({LINT})]", '#');
    let cfg_test = format!("{}[cfg(test)]", '#');
    let mut v = vec![
        (
            "crates/api/src/auth.rs".to_owned(),
            format!("{allow} pub fn grant("),
        ),
        (
            "crates/rapi/src/installer.rs".to_owned(),
            format!("{allow} pub unsafe fn new(expires_ms: u64) -> Self {{"),
        ),
        (
            "crates/rapi/src/installer.rs".to_owned(),
            format!(
                "{cfg_test} {allow} pub(crate) fn test_grant(expires_ms: u64) -> InstallerGrant {{"
            ),
        ),
    ];
    v.sort();
    v
}

#[test]
fn only_the_three_d13_sites_lower_the_lint() {
    let (sites, errors) = lowering_sites(&root());
    assert!(errors.is_empty(), "{errors:#?}");
    assert_eq!(sites, allowed_sites());
}

/// Cargo `[lints]` do not reach doctests, so every crate root re-applies the level to them.
#[test]
fn doctests_get_the_crate_level() {
    let root = root();
    for dir in members(&root) {
        let name = package_name(&dir);
        let level = if matches!(name.as_str(), "rapi" | "api") {
            "deny"
        } else {
            "forbid"
        };
        let lib = fs::read_to_string(dir.join("src/lib.rs")).unwrap();
        let wanted = format!("{}![doc(test(attr({level}({LINT}))))]", '#');
        let found = attributes(&lib).iter().any(|(_, _, a)| *a == wanted);
        assert!(found, "{name}: src/lib.rs lacks {wanted}");
    }
}

fn files_with(dir: &Path, keep: &dyn Fn(&str) -> bool, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if path.is_dir() {
            let skipped = name.starts_with('.')
                || name.starts_with("target")
                || matches!(name.as_str(), "spikes" | "node_modules");
            if !skipped {
                files_with(&path, keep, out);
            }
        } else if keep(&name) {
            out.push(path);
        }
    }
}

/// Cargo configs, CI workflows, build scripts and shell scripts never lower the lint (via
/// `RUSTFLAGS`, `rustflags` or `--cap-lints`). Spikes are outside the host workspace.
#[test]
fn no_config_or_script_lowers_the_lint() {
    let root = root();
    let mut files = Vec::new();
    let mut cargo_dirs = vec![root.join(".cargo"), root.join("crates/.cargo")];
    for dir in members(&root) {
        cargo_dirs.push(dir.join(".cargo"));
        files.push(dir.join("build.rs"));
    }
    for dir in &cargo_dirs {
        files_with(dir, &|n| n.starts_with("config"), &mut files);
    }
    files_with(
        &root.join(".github/workflows"),
        &|n| n.ends_with(".yml") || n.ends_with(".yaml"),
        &mut files,
    );
    files_with(&root, &|n| n.ends_with(".sh"), &mut files);
    let workflows = files
        .iter()
        .filter(|f| f.extension().is_some_and(|e| e == "yml"));
    assert!(workflows.count() >= 1, "no CI workflow found");
    let dashed = LINT.replace('_', "-");
    for file in files.iter().filter(|f| f.is_file()) {
        let text = fs::read_to_string(file).unwrap().to_ascii_lowercase();
        for needle in [LINT, dashed.as_str(), "cap-lints"] {
            assert!(!text.contains(needle), "{} sets {needle}", rel(&root, file));
        }
    }
}

/// `firmware/` needs `unsafe` for the HAL and is outside the host workspace lint policy.
#[test]
fn firmware_never_names_the_grant() {
    let root = root();
    let mut files = Vec::new();
    files_with(&root.join("firmware"), &|_| true, &mut files);
    for file in files {
        let text = fs::read(&file).unwrap();
        let named = text.windows(14).any(|w| w == b"InstallerGrant");
        assert!(!named, "{} names InstallerGrant", rel(&root, &file));
    }
}

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let path = entry.unwrap().path();
        let dest = to.join(path.file_name().unwrap());
        if path.is_dir() {
            copy_dir(&path, &dest);
        } else {
            fs::copy(&path, &dest).unwrap();
        }
    }
}

/// Scenario "Grant created elsewhere": builds a copy of the workspace (manifests, lock,
/// toolchain and every `src/`) with one probe per target kind, and expects each build to
/// fail on the unsafe block alone. Uses its own target directory under
/// `CARGO_TARGET_TMPDIR`, kept between runs.
#[test]
fn scenario_grant_created_elsewhere() {
    let root = root();
    let base = Path::new(env!("CARGO_TARGET_TMPDIR")).join("unsafe-policy");
    let copy = base.join("workspace");
    let _ = fs::remove_dir_all(&copy);
    fs::create_dir_all(&copy).unwrap();
    for file in ["Cargo.toml", "Cargo.lock", "rust-toolchain.toml"] {
        if root.join(file).is_file() {
            fs::copy(root.join(file), copy.join(file)).unwrap();
        }
    }
    for dir in members(&root) {
        let dest = copy.join(rel(&root, &dir));
        copy_dir(&dir.join("src"), &dest.join("src"));
        fs::copy(dir.join("Cargo.toml"), dest.join("Cargo.toml")).unwrap();
    }

    let probe = "fn probe() -> rapi::InstallerGrant { unsafe { rapi::InstallerGrant::new(0) } }\n";
    let rapi = copy.join("crates/rapi");
    let api = copy.join("crates/api");
    fs::create_dir_all(rapi.join("examples")).unwrap();
    fs::create_dir_all(rapi.join("tests")).unwrap();
    let example = format!("{probe}fn main() {{ let _ = probe(); }}\n");
    fs::write(rapi.join("examples/grant_probe.rs"), example).unwrap();
    let test = format!("{probe}#[test]\nfn grant() {{ let _ = probe(); }}\n");
    fs::write(rapi.join("tests/grant_probe.rs"), test).unwrap();
    fs::write(api.join("src/grant_probe.rs"), format!("pub {probe}")).unwrap();
    let lib = fs::read_to_string(api.join("src/lib.rs")).unwrap();
    fs::write(api.join("src/lib.rs"), lib + "pub mod grant_probe;\n").unwrap();

    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let targets: [&[&str]; 3] = [
        &["-p", "rapi", "--example", "grant_probe"],
        &["-p", "rapi", "--test", "grant_probe"],
        &["-p", "api", "--lib"],
    ];
    for target in targets {
        let out = Command::new(&cargo)
            .current_dir(&copy)
            .env("CARGO_TARGET_DIR", base.join("target"))
            .env("CARGO_TERM_COLOR", "never")
            .args(["check", "--offline", "--locked", "--quiet"])
            .args(target)
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success(), "{target:?} built:\n{stderr}");
        let on_the_unsafe_block = stderr.contains("usage of an `unsafe` block")
            && stderr.contains("grant_probe.rs")
            && stderr.contains("due to 1 previous error");
        assert!(
            on_the_unsafe_block,
            "{target:?} failed otherwise:\n{stderr}"
        );
    }
}
