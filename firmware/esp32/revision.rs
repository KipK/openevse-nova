// The source revision in `NOVA_VERSION`. Included by `build.rs` and by the host test
// `crates/api/tests/version_revision.rs`; `git` runs one command and gives its output, if it succeeded.

/// The tag `vX.Y.Z` of this very commit, annotated or not, else its tag `vX.Y.Z-beta.N`: the UI reads the
/// online help of that tag (`m2-online-help` D4, `m6-github-update` D1c). The version is looked for first
/// and alone, else an annotated `v0.1.0-beta.1` would win over a lightweight `v0.1.0`; another
/// pre-release tag (`v0.1.0-rc1`) is never taken. Any other commit gives its hash, never a tag name: `<tag>-<n>-g<hash>-dirty`
/// would not fit the 32 bytes of the app descriptor's version.
pub fn revision(git: impl Fn(&[&str]) -> Option<String>) -> Option<String> {
    let describe =
        |select: &[&str]| git(&[&["describe", "--dirty", "--abbrev=7"], select].concat());
    let tag = |select: &[&str]| describe(&[&["--exact-match", "--tags", "--match"], select].concat());
    tag(&["v[0-9]*", "--exclude", "*-*"])
        .or_else(|| tag(&["v[0-9]*-beta.[0-9]*"]))
        .or_else(|| describe(&["--always", "--exclude", "*"]))
}
