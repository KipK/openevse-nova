//! The revision in a firmware version (`m2-online-help` D4, task 1.6): `firmware/esp32/revision.rs`, the
//! one source file that `build.rs` includes too, run by the real `git` on a scratch repository. That the
//! build runs again after a tag, and the `help:` line of `build.sh`, are not covered here.

include!("../../../firmware/esp32/revision.rs");

use std::{path::PathBuf, process::Command};

struct Repo(PathBuf);

impl Repo {
    /// One commit, with one tracked file.
    fn new(name: &str) -> Self {
        let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("revision-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create the repository directory");
        let repo = Self(dir);
        repo.run(&["init", "-q"]);
        repo.write("one");
        repo.run(&["add", "file"]);
        repo.run(&["commit", "-qm", "one"]);
        repo
    }

    fn write(&self, content: &str) {
        std::fs::write(self.0.join("file"), content).expect("write the tracked file");
    }

    /// Without the user's configuration (signed tags, hooks) and the variables of a calling `git`.
    fn git(&self, args: &[&str]) -> Option<String> {
        let out = Command::new("git")
            .current_dir(&self.0)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env_remove("GIT_INDEX_FILE")
            .args(["-c", "user.name=test", "-c", "user.email=test@invalid"])
            .args(args)
            .output()
            .expect("run git");
        out.status
            .success()
            .then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
    }

    fn run(&self, args: &[&str]) {
        assert!(self.git(args).is_some(), "git {args:?}");
    }

    fn revision(&self) -> String {
        revision(|args| self.git(args)).expect("a revision")
    }

    fn hash(&self) -> String {
        self.git(&["rev-parse", "--short=7", "HEAD"])
            .expect("a commit")
    }
}

impl Drop for Repo {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn scenario_tag_added_after_a_build() {
    for annotated in [false, true] {
        let repo = Repo::new(if annotated { "annotated" } else { "light" });
        assert_eq!(repo.revision(), repo.hash());
        if annotated {
            repo.run(&["tag", "-a", "-m", "release", "v0.1.0"]);
        } else {
            repo.run(&["tag", "v0.1.0"]);
        }
        assert_eq!(repo.revision(), "v0.1.0");
        repo.run(&["pack-refs", "--all"]);
        assert_eq!(repo.revision(), "v0.1.0");
        repo.write("two");
        assert_eq!(repo.revision(), "v0.1.0-dirty");
    }
}

#[test]
fn scenario_release_without_its_tag() {
    let repo = Repo::new("without");
    repo.run(&["tag", "-a", "-m", "bench", "bench"]);
    repo.run(&["tag", "-a", "-m", "candidate", "v0.1.0-rc1"]);
    assert_eq!(repo.revision(), repo.hash());
    repo.write("two");
    assert_eq!(repo.revision(), format!("{}-dirty", repo.hash()));
    repo.run(&["commit", "-qam", "two"]);
    // A version tag further back does not enter the name.
    repo.run(&["tag", "-a", "-m", "release", "v0.0.9", "HEAD~1"]);
    assert_eq!(repo.revision(), repo.hash());
}

#[test]
fn a_pre_release_tag_does_not_hide_the_version_tag() {
    let repo = Repo::new("candidate");
    repo.run(&["tag", "-a", "-m", "candidate", "v0.1.0-rc1"]);
    repo.run(&["tag", "-a", "-m", "bench", "bench"]);
    repo.run(&["tag", "v0.1.0"]);
    assert_eq!(repo.revision(), "v0.1.0");
}

/// `m6-github-update` 1.5. The last part is "Stable tag on the commit of a beta".
#[test]
fn scenario_beta_tag() {
    for annotated in [false, true] {
        let repo = Repo::new(if annotated { "beta-a" } else { "beta-l" });
        repo.run(&["tag", "-a", "-m", "candidate", "v1.3.0-rc1"]);
        if annotated {
            repo.run(&["tag", "-a", "-m", "beta", "v1.3.0-beta.10"]);
        } else {
            repo.run(&["tag", "v1.3.0-beta.10"]);
        }
        assert_eq!(repo.revision(), "v1.3.0-beta.10");
        repo.write("two");
        assert_eq!(repo.revision(), "v1.3.0-beta.10-dirty");
        repo.write("one");
        // The stable version is its beta that did well, on the same commit.
        repo.run(&["tag", "v1.3.0"]);
        assert_eq!(repo.revision(), "v1.3.0");
        repo.write("two");
        assert_eq!(repo.revision(), "v1.3.0-dirty");
        repo.run(&["commit", "-qam", "two"]);
        assert_eq!(repo.revision(), repo.hash());
    }
}
