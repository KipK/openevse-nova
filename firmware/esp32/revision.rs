// The source revision in `NOVA_VERSION`. Included by `build.rs` and by the host test
// `crates/api/tests/version_revision.rs`; `git` runs one command and gives its output, if it succeeded.

/// The tag `vX.Y.Z` of this very commit, annotated or not: the UI reads the online help of that tag
/// (`m2-online-help` D4). A pre-release tag is left out, else an annotated `v0.1.0-rc1` would win over
/// a lightweight `v0.1.0`. Any other commit gives its hash, never a tag name: `<tag>-<n>-g<hash>-dirty`
/// would not fit the 32 bytes of the app descriptor's version.
pub fn revision(git: impl Fn(&[&str]) -> Option<String>) -> Option<String> {
    let describe =
        |select: &[&str]| git(&[&["describe", "--dirty", "--abbrev=7"], select].concat());
    let tag = [
        "--exact-match",
        "--tags",
        "--match",
        "v[0-9]*",
        "--exclude",
        "*-*",
    ];
    describe(&tag).or_else(|| describe(&["--always", "--exclude", "*"]))
}
