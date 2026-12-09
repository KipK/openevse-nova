//! The contract read from `api/openapi.yaml` and `assert_declared`, shared by the handler suite
//! (`contract.rs` and every test that renders a body) and by `end_to_end.rs`, which includes this
//! file by `#[path]`. No test lives here, so none runs twice.
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use std::sync::OnceLock;

use crate::samples::Exchange;

pub type Op = (String, String);

/// What the contract says, read from `api/openapi.yaml` by indentation (the file is
/// machine-formatted and the linter keeps it so).
pub struct Contract {
    /// Every operation (any HTTP method) with its declared statuses and, for each status, the
    /// error codes of its responses (empty for a success).
    pub ops: BTreeMap<Op, BTreeMap<u16, BTreeSet<String>>>,
    /// Codes of the schemas listed in `Error.anyOf`.
    pub error_codes: BTreeSet<String>,
    /// Every schema named `Error<Something>`.
    pub error_schemas: BTreeSet<String>,
    /// The schemas listed in `Error.anyOf`.
    pub error_union: BTreeSet<String>,
}

fn indent(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

/// Entries of a two-level section: name (4 spaces) and its body lines.
fn entries<'a>(lines: &[&'a str]) -> Vec<(&'a str, Vec<&'a str>)> {
    let mut out: Vec<(&str, Vec<&str>)> = Vec::new();
    for line in lines {
        if indent(line) == 4 && line.trim_end().ends_with(':') {
            out.push((line.trim().trim_end_matches(':'), Vec::new()));
        } else if let Some((_, body)) = out.last_mut() {
            body.push(line);
        }
    }
    out
}

fn section<'a>(components: &'a str, name: &str) -> Vec<&'a str> {
    let header = format!("  {name}:");
    let mut lines = components.lines().skip_while(|l| *l != header);
    lines.next();
    lines
        .take_while(|l| indent(l) >= 4 || l.is_empty())
        .collect()
}

fn ref_name(line: &str, prefix: &str) -> Option<String> {
    let rest = line
        .trim()
        .trim_start_matches("- ")
        .strip_prefix("$ref: ")?;
    rest.trim_matches('"')
        .strip_prefix(prefix)
        .map(str::to_owned)
}

pub fn contract() -> Contract {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../api/openapi.yaml");
    let doc = fs::read_to_string(path).expect("api/openapi.yaml");
    let (paths, components) = doc.split_once("\ncomponents:").expect("components");

    let schemas = entries(&section(components, "schemas"));
    let mut code_of: BTreeMap<String, String> = BTreeMap::new();
    let mut error_schemas = BTreeSet::new();
    let mut error_union = BTreeSet::new();
    for (name, body) in &schemas {
        if *name == "Error" {
            error_union = body
                .iter()
                .filter_map(|l| ref_name(l, "#/components/schemas/"))
                .collect();
        } else if name.starts_with("Error") {
            error_schemas.insert((*name).to_owned());
            let code = body
                .iter()
                .find_map(|l| l.trim().strip_prefix("const: "))
                .unwrap_or_else(|| panic!("{name} has no code constant"));
            code_of.insert((*name).to_owned(), code.to_owned());
        }
    }
    let error_codes = error_union.iter().map(|n| code_of[n].clone()).collect();

    // Error codes of each reusable response, from the Error schemas its body refers to.
    let codes_in = |lines: &[&str]| -> BTreeSet<String> {
        lines
            .iter()
            .filter_map(|l| ref_name(l, "#/components/schemas/"))
            .filter_map(|n| code_of.get(&n).cloned())
            .collect()
    };
    let responses: BTreeMap<&str, BTreeSet<String>> = entries(&section(components, "responses"))
        .iter()
        .map(|(name, body)| (*name, codes_in(body)))
        .collect();

    let mut ops: BTreeMap<Op, BTreeMap<u16, BTreeSet<String>>> = BTreeMap::new();
    let (mut path, mut method, mut status): (Option<String>, Option<String>, Option<u16>) =
        (None, None, None);
    let mut in_responses = false;
    for line in paths.lines() {
        let trimmed = line.trim();
        match indent(line) {
            2 if trimmed.starts_with('/') => {
                path = Some(trimmed.trim_end_matches(':').to_owned());
                (method, status, in_responses) = (None, None, false);
            }
            4 if matches!(
                trimmed.trim_end_matches(':'),
                "get" | "put" | "post" | "delete" | "patch" | "head" | "options" | "trace"
            ) =>
            {
                let m = trimmed.trim_end_matches(':').to_uppercase();
                ops.entry((m.clone(), path.clone().expect("path")))
                    .or_default();
                (method, status, in_responses) = (Some(m), None, false);
            }
            6 if trimmed == "responses:" => in_responses = true,
            8 if in_responses => {
                let code: u16 = trimmed
                    .trim_end_matches(':')
                    .trim_matches(['"', '\''])
                    .parse()
                    .expect("a status code");
                status = Some(code);
                ops.get_mut(&(method.clone().unwrap(), path.clone().unwrap()))
                    .unwrap()
                    .entry(code)
                    .or_default();
            }
            n if n > 8 && in_responses => {
                let entry = ops
                    .get_mut(&(method.clone().unwrap(), path.clone().unwrap()))
                    .unwrap()
                    .get_mut(&status.unwrap())
                    .unwrap();
                if let Some(r) = ref_name(line, "#/components/responses/") {
                    entry.extend(responses[r.as_str()].iter().cloned());
                } else if let Some(n) = ref_name(line, "#/components/schemas/") {
                    entry.extend(code_of.get(&n).cloned());
                }
            }
            _ => {}
        }
        // A response given as a bare `$ref` sits at indent 10 under its status.
    }
    Contract {
        ops,
        error_codes,
        error_schemas,
        error_union,
    }
}

/// A rendered response must be one the contract declares for this operation: its status, and
/// for an error its code under that status.
pub fn assert_declared(method: &str, path: &str, ex: &Exchange) {
    // Parsed once: the installer proptest checks every response it renders.
    static CONTRACT: OnceLock<Contract> = OnceLock::new();
    let contract = CONTRACT.get_or_init(contract);
    let declared = contract
        .ops
        .get(&(method.to_owned(), path.to_owned()))
        .unwrap_or_else(|| panic!("{method} {path} is not in the contract"));
    let codes = declared.get(&ex.status).unwrap_or_else(|| {
        panic!(
            "{method} {path} does not declare {}: {}",
            ex.status, ex.body
        )
    });
    if ex.status >= 400 {
        let code = ex
            .body
            .split_once(r#""code":""#)
            .and_then(|(_, rest)| rest.split_once('"'))
            .map(|(code, _)| code)
            .expect("an error body has a code");
        assert!(
            codes.contains(code),
            "{method} {path} does not declare {code} under {}",
            ex.status
        );
    }
}
