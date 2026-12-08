fn main() {
    // Propagates esp-idf-sys cfgs (esp32, esp_idf_*) and the link args to this crate.
    embuild::espidf::sysenv::output();
    println!("cargo::rustc-check-cfg=cfg(esp32)");
}
