fn main() {
    // Propagates esp-idf-sys cfgs (esp32, esp_idf_*) and the link args to this crate.
    embuild::espidf::sysenv::output();
    println!("cargo::rustc-check-cfg=cfg(esp32)");
    // Short git hash for /status `version` (omitted when git is unavailable).
    if let Ok(o) = std::process::Command::new("git")
        .args(["describe", "--always", "--dirty", "--abbrev=7"])
        .output()
    {
        if o.status.success() {
            let h = String::from_utf8_lossy(&o.stdout);
            println!("cargo::rustc-env=NOVA_GIT={}", h.trim());
        }
    }
    println!("cargo::rerun-if-changed=src");
    println!("cargo::rerun-if-changed=../../.git/logs/HEAD");
}
