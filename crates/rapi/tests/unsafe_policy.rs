//! Workspace policy for the unsafe-code lint (change `m1-api-v1`, design D13, task 5.2).
//!
//! `InstallerGrant::new` is `unsafe` so that the compiler confines who can create an
//! installer grant. These tests check that the confinement holds:
//! - the `[lints]` tables: every member inherits the workspace `forbid`, except `rapi`, `api` and
//!   `tls-drivers`, which `deny` and otherwise copy the workspace table;
//! - every line of every `.rs` file of every member (code, comments, attributes, macros,
//!   doc comments, in `src/`, `tests/`, `examples/`, `benches/` and build scripts) that names
//!   the lint must be one of an exact allowlist of `(file, previous line, line, next line)`:
//!   the three D13 `allow` sites, the one of `tls-drivers`, and one `doc(test(attr(..)))` line
//!   per member, because Cargo `[lints]` do not reach doctests. **Any other mention of the lint
//!   name fails**, including prose in a comment; the lists are compared with their multiplicity;
//! - no Cargo config, CI workflow, build script or shell script lowers the lint;
//! - no crate outside the workspace that depends on `rapi` or `api` (spikes, a future
//!   `firmware/`) names `InstallerGrant`;
//! - scenario "Grant created elsewhere": `unsafe { InstallerGrant::new(0) }` fails to build
//!   in a rapi example, a rapi integration test and an `api` module outside `auth`.
//!
//! It lives in `rapi`, which defines the grant, and reads the whole repository. The lint name
//! is never spelled out in this file, so the scan covers it like any other.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};
use toml_edit::{DocumentMut, Item, Value};

const LINT: &str = concat!("unsafe", "_code");

/// The line above each member's doctest attribute.
const DOCTEST_COMMENT: &str = "// Cargo `[lints]` do not reach doctests (design D13).";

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

/// The members that hold an allow site deny the lint; every other member forbids it.
fn level(name: &str) -> &'static str {
    if matches!(name, "rapi" | "api" | "tls-drivers") {
        "deny"
    } else {
        "forbid"
    }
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
fn lint_tables_forbid_everywhere_but_where_it_is_allowed() {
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
        if level(&name) == "deny" {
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
    assert_eq!(deny_members, ["api", "rapi", "tls-drivers"]);
}

/// Spec "Normal commands" in any build configuration: `rapi` has no cargo features.
#[test]
fn rapi_has_no_cargo_features() {
    let doc = manifest(&Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml"));
    assert!(doc.get("features").is_none());
}

/// `(file, previous line, line, next line)`, trimmed.
type Mention = (String, String, String, String);

fn mention(file: &str, prev: &str, line: &str, next: &str) -> Mention {
    (file.into(), prev.into(), line.into(), next.into())
}

/// Every line of `text` that names the lint, case-insensitively.
fn mentions(file: &str, text: &str) -> Vec<Mention> {
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    let mut out = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        if line.to_ascii_lowercase().contains(LINT) {
            let prev = if i == 0 { "" } else { lines[i - 1] };
            let next = lines.get(i + 1).copied().unwrap_or("");
            out.push(mention(file, prev, line, next));
        }
    }
    out
}

/// True when the mentions in `files` are exactly `allowed`, counting duplicates.
fn conforms(files: &[(String, String)], allowed: &[Mention]) -> Result<(), String> {
    let mut found: Vec<Mention> = files.iter().flat_map(|(f, t)| mentions(f, t)).collect();
    let mut allowed = allowed.to_vec();
    found.sort();
    allowed.sort();
    if found == allowed {
        Ok(())
    } else {
        let extra: Vec<_> = found.iter().filter(|m| !allowed.contains(m)).collect();
        let missing: Vec<_> = allowed.iter().filter(|m| !found.contains(m)).collect();
        Err(format!(
            "unexpected: {extra:#?}\nmissing: {missing:#?}\n(duplicates count too)"
        ))
    }
}

fn allow() -> String {
    format!("{}[allow({LINT})]", '#')
}

/// The three D13 sites.
fn d13_sites() -> Vec<Mention> {
    vec![
        mention(
            "crates/api/src/auth.rs",
            "/// after `now_ms`, the time of that check.",
            &allow(),
            "pub(crate) fn new(",
        ),
        mention(
            "crates/rapi/src/installer.rs",
            "/// that the unsafe-code lint confines the call sites (design D13).",
            &allow(),
            "pub unsafe fn new(expires_ms: u64) -> Self {",
        ),
        mention(
            "crates/rapi/src/installer.rs",
            &format!("{}[cfg(test)]", '#'),
            &allow(),
            "pub(crate) fn test_grant(expires_ms: u64) -> InstallerGrant {",
        ),
    ]
}

/// The functions that `tls-drivers` exports under fixed names, for `embedded-tls` (change
/// `m6-tls-client`, design D1). No `unsafe` block, and nothing of the grant.
fn exported_drivers() -> Mention {
    mention(
        "crates/tls-drivers/src/lib.rs",
        "/// Each macro exports its functions under the names that `embassy-crypto` calls.",
        &allow(),
        "mod exported {",
    )
}

/// One doctest line per member, at its own level.
fn doctest_line(root: &Path, dir: &Path) -> Mention {
    let level = level(&package_name(dir));
    mention(
        &rel(root, &dir.join("src/lib.rs")),
        DOCTEST_COMMENT,
        &format!("{}![doc(test(attr({level}({LINT}))))]", '#'),
        &format!("{}![no_std]", '#'),
    )
}

/// Every `.rs` file under `dir`, except the crate's own `target/`.
fn rust_files(dir: &Path) -> Vec<PathBuf> {
    fn walk(dir: &Path, skip: &Path, out: &mut Vec<PathBuf>) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                if path != skip {
                    walk(&path, skip, out);
                }
            } else if path.extension().is_some_and(|e| e == "rs") {
                out.push(path);
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, &dir.join("target"), &mut out);
    out
}

#[test]
fn only_allowlisted_lines_name_the_lint() {
    let root = root();
    let mut files = Vec::new();
    let mut allowed = d13_sites();
    allowed.push(exported_drivers());
    for dir in members(&root) {
        allowed.push(doctest_line(&root, &dir));
        for file in rust_files(&dir) {
            files.push((rel(&root, &file), fs::read_to_string(&file).unwrap()));
        }
    }
    if let Err(e) = conforms(&files, &allowed) {
        panic!("{e}");
    }
}

/// The scanner itself, on in-memory sources around the `auth.rs` site.
#[test]
fn scanner_refuses_every_other_mention() {
    let file = "crates/api/src/auth.rs";
    let site = format!(
        "impl GrantedCommand {{\n    /// after `now_ms`, the time of that check.\n    {}\n    pub(crate) fn new(\n",
        allow()
    );
    let allowed = [d13_sites().remove(0)];
    let check = |extra: &str| conforms(&[(file.into(), format!("{site}{extra}"))], &allowed);
    assert_eq!(check(""), Ok(()));
    let refused = [
        format!("{}\nfn fourth() {{}}\n", allow()),
        format!("{}[expect({LINT})]\nfn f() {{}}\n", '#'),
        format!("{}[cfg_attr(test, allow({LINT}))]\nfn f() {{}}\n", '#'),
        format!("{}[allow(/* deny( */ {LINT})]\nfn f() {{}}\n", '#'),
        format!("{}[allow(\n    {LINT}\n)]\nfn f() {{}}\n", '#'),
        format!("// {LINT} named in prose\n"),
        format!(
            "macro_rules! m {{ ($l:ident) => {{ {}[$l({LINT})] fn f() {{}} }} }}\n",
            '#'
        ),
        // The same site twice: duplicates count.
        site.clone(),
        format!("{}![doc(test(attr(allow({LINT}))))]\n", '#'),
    ];
    for extra in refused {
        assert!(check(&extra).is_err(), "accepted:\n{extra}");
    }
    // An upper-case spelling is a mention too.
    let upper = format!("{}[allow({})]\n", '#', LINT.to_ascii_uppercase());
    assert!(check(&upper).is_err());
    // The test helper loses its `cfg(test)`.
    let helper = d13_sites().remove(2);
    let text = format!("\n{}\n{}\n", helper.2, helper.3);
    let check = conforms(&[(helper.0.clone(), text)], &[helper]);
    assert!(check.is_err());
}

/// Where `scenario_grant_created_elsewhere` puts its copies of the workspace and its builds.
fn probe_base() -> PathBuf {
    Path::new(env!("CARGO_TARGET_TMPDIR")).join("unsafe-policy")
}

/// Directories never walked: VCS data, virtual envs, ESP-IDF build trees (`.embuild`), the
/// unversioned private `.local/`, other worktrees, Cargo target dirs (marked by `CACHEDIR.TAG`)
/// and [`probe_base`], whose probes name what is looked for while another test runs (a target dir
/// that existed before Cargo has no tag).
fn skipped(dir: &Path) -> bool {
    let name = dir.file_name().unwrap_or_default().to_string_lossy();
    matches!(
        name.as_ref(),
        ".git" | ".venv" | "node_modules" | ".embuild" | ".local"
    ) || dir.ends_with(".claude/worktrees")
        || dir.join("CACHEDIR.TAG").is_file()
        || probe_base().canonicalize().is_ok_and(|base| base == dir)
}

/// Every file under `dir` that `keep` selects, outside [`skipped`] directories.
fn files_under(dir: &Path, keep: &dyn Fn(&Path) -> bool) -> Vec<PathBuf> {
    fn walk(dir: &Path, keep: &dyn Fn(&Path) -> bool, out: &mut Vec<PathBuf>) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for entry in entries {
            let path = entry.unwrap().path();
            if path.is_dir() {
                if !skipped(&path) {
                    walk(&path, keep, out);
                }
            } else if keep(&path) {
                out.push(path);
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, keep, &mut out);
    out.sort();
    out
}

fn file_name(path: &Path) -> String {
    path.file_name().unwrap().to_string_lossy().into_owned()
}

/// Cargo configs, CI workflows, build scripts and shell scripts anywhere in the repository
/// (spikes included) never name the lint or `--cap-lints`, so none lowers it through
/// `RUSTFLAGS`, `rustflags` or a flag.
#[test]
fn no_config_or_script_lowers_the_lint() {
    let root = root();
    let in_dir = |path: &Path, dir: &str| {
        path.parent()
            .is_some_and(|p| p.file_name().is_some_and(|n| n == dir))
    };
    let files = files_under(&root, &|path| {
        let name = file_name(path);
        (in_dir(path, ".cargo") && name.starts_with("config"))
            || (in_dir(path, "workflows") && (name.ends_with(".yml") || name.ends_with(".yaml")))
            || name == "build.rs"
            || name.ends_with(".sh")
    });
    assert!(files.iter().any(|f| file_name(f) == "ci.yml"), "{files:?}");
    let dashed = LINT.replace('_', "-");
    for file in &files {
        let text = fs::read_to_string(file).unwrap().to_ascii_lowercase();
        for needle in [LINT, dashed.as_str(), "cap-lints"] {
            assert!(
                !text.contains(needle),
                "{} names {needle}",
                rel(&root, file)
            );
        }
    }
}

/// Whether a manifest depends on `rapi` or `api`, by key, `package` rename or path, in any
/// dependency table (target-specific ones included).
fn depends_on_rapi_or_api(doc: &DocumentMut) -> bool {
    let ours = |name: &str| matches!(name, "rapi" | "api");
    let mut tables: Vec<&Item> = Vec::new();
    for kind in ["dependencies", "dev-dependencies", "build-dependencies"] {
        tables.extend(doc.get(kind));
        if let Some(targets) = doc.get("target").and_then(Item::as_table_like) {
            tables.extend(targets.iter().filter_map(|(_, t)| t.get(kind)));
        }
    }
    tables
        .iter()
        .filter_map(|t| t.as_table_like())
        .flat_map(|t| t.iter())
        .any(|(key, dep)| {
            let package = dep.get("package").and_then(Item::as_str);
            let path = dep.get("path").and_then(Item::as_str);
            let path_name = path.and_then(|p| p.trim_end_matches('/').rsplit('/').next());
            ours(key) || package.is_some_and(ours) || path_name.is_some_and(ours)
        })
}

#[test]
fn dependency_detection() {
    let deps = |text: &str| depends_on_rapi_or_api(&text.parse().unwrap());
    assert!(deps(
        "[dependencies]\nrapi = { path = \"../../crates/rapi\" }"
    ));
    assert!(deps(
        "[dependencies]\nlink = { package = \"rapi\", path = \"x\" }"
    ));
    assert!(deps("[dependencies]\nlink = { path = \"../crates/api/\" }"));
    assert!(deps("[dependencies.rapi]\nworkspace = true"));
    assert!(deps("[target.'cfg(unix)'.dev-dependencies]\napi = \"0.1\""));
    assert!(!deps(
        "[dependencies]\nheapless = \"0.8\"\napi-types = \"1\""
    ));
}

/// Crates outside the host workspace may use `unsafe` (HAL, spikes): they are reviewed by
/// hand, and must never name `InstallerGrant`. Each one found is scanned (at least one `.rs`
/// file), and so is every file of `firmware/` when it exists, so the test cannot pass
/// vacuously.
#[test]
fn crates_outside_the_workspace_never_name_the_grant() {
    let root = root();
    let members = members(&root);
    let manifests = files_under(&root, &|p| file_name(p) == "Cargo.toml");
    let mut scanned = Vec::new();
    for path in manifests {
        let dir = path.parent().unwrap().to_path_buf();
        let doc = manifest(&path);
        if members.contains(&dir) || doc.get("package").is_none() || !depends_on_rapi_or_api(&doc) {
            continue;
        }
        let files = files_under(&dir, &|p| p.extension().is_some_and(|e| e == "rs"));
        assert!(
            !files.is_empty(),
            "{}: no .rs file scanned",
            rel(&root, &dir)
        );
        scanned.push((rel(&root, &dir), files));
    }
    if root.join("firmware").is_dir() {
        let files = files_under(&root.join("firmware"), &|_| true);
        assert!(!files.is_empty(), "firmware/: nothing scanned");
        scanned.push(("firmware".to_owned(), files));
    }
    for (dir, files) in &scanned {
        for file in files {
            let text = fs::read(file).unwrap();
            let named = text.windows(14).any(|w| w == b"InstallerGrant");
            assert!(!named, "{dir}: {} names InstallerGrant", rel(&root, file));
        }
    }
}

/// Copies `from` into `to`, except `from/target`.
fn copy_crate(from: &Path, to: &Path) {
    fn copy(from: &Path, to: &Path, skip: &Path) {
        fs::create_dir_all(to).unwrap();
        for entry in fs::read_dir(from).unwrap() {
            let path = entry.unwrap().path();
            let dest = to.join(path.file_name().unwrap());
            if path.is_dir() {
                if path != skip {
                    copy(&path, &dest, skip);
                }
            } else {
                fs::copy(&path, &dest).unwrap();
            }
        }
    }
    copy(from, to, &from.join("target"));
}

/// Removes the per-run workspace copy, also when the test fails.
struct RemoveOnDrop(PathBuf);

impl Drop for RemoveOnDrop {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Scenario "Grant created elsewhere": builds a copy of the workspace (manifests, lock,
/// toolchain and every member) with one probe per target kind, and expects each build to
/// fail on the unsafe block alone. The copy is per run; the probe target directory under
/// `CARGO_TARGET_TMPDIR` is shared between runs (Cargo locks it).
#[test]
fn scenario_grant_created_elsewhere() {
    let root = root();
    let base = probe_base();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let copy = base.join(format!("ws-{}-{nanos}", std::process::id()));
    let _cleanup = RemoveOnDrop(copy.clone());
    fs::create_dir_all(&copy).unwrap();
    for file in ["Cargo.toml", "Cargo.lock", "rust-toolchain.toml"] {
        if root.join(file).is_file() {
            fs::copy(root.join(file), copy.join(file)).unwrap();
        }
    }
    for dir in members(&root) {
        copy_crate(&dir, &copy.join(rel(&root, &dir)));
    }
    // Read by the build script of `evse-core`.
    let locales = "web-ui/src/locales";
    copy_crate(&root.join(locales), &copy.join(locales));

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
            .args(["check", "--locked", "--quiet"])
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
