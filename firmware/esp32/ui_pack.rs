// The UI's packing, in ONE source file (`m1-web-ui` design D13, task 3.4): `include!`d by `build.rs`
// (which embeds the result and fails a build over the budget) and by the workspace host test
// `crates/api/tests/ui_budget.rs` (the CI gate), so the two cannot disagree on the compressor, its
// options or what counts. It holds items only (no inner attributes, no `use`: every path is
// spelled out). Needs `zopfli` (`gzip`, `std`) on both sides.

/// All UI assets together, gzipped, at most this many bytes (124 KiB, owner, 2026-12-27, for the
/// settings by subject and those of the controller: change `m3-settings-by-subject` D12): a limit, not
/// a target.
pub const UI_BUDGET_BYTES: usize = 126_976;

/// Standard gzip, zopfli, default options: deterministic (the header carries no mtime and no file
/// name), readable by every browser.
#[allow(dead_code)]
pub fn gzip(raw: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    zopfli::compress(
        zopfli::Options::default(),
        zopfli::Format::Gzip,
        raw,
        &mut out,
    )
    .map_err(|e| e.to_string())?;
    Ok(out)
}

/// Every file under `dir`, hidden names skipped, in no particular order.
#[allow(dead_code)]
pub fn collect_files(
    dir: &std::path::Path,
    files: &mut Vec<std::path::PathBuf>,
) -> std::io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        let hidden = path
            .file_name()
            .is_some_and(|n| n.to_string_lossy().starts_with('.'));
        if hidden {
            continue;
        }
        if path.is_dir() {
            collect_files(&path, files)?;
        } else {
            files.push(path);
        }
    }
    Ok(())
}

/// The sum of the gzip sizes, or the refusal: `sizes` is `(name, gzip bytes)` per asset.
#[allow(dead_code)]
pub fn check_budget(sizes: &[(String, usize)]) -> Result<usize, String> {
    let total: usize = sizes.iter().map(|(_, n)| n).sum();
    if total <= UI_BUDGET_BYTES {
        return Ok(total);
    }
    let mut listing: Vec<_> = sizes.iter().collect();
    listing.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let listing: Vec<String> = listing
        .iter()
        .map(|(name, n)| format!("{name} {n} B"))
        .collect();
    Err(format!(
        "the UI is {total} B gzipped, over the budget of {UI_BUDGET_BYTES} B by {} B ({})",
        total - UI_BUDGET_BYTES,
        listing.join(", ")
    ))
}
