fn main() {
    // linkall.x last (esp-hal template).
    println!("cargo:rustc-link-arg=-Tlinkall.x");
    // Build-time Wi-Fi credentials (build.sh exports them from .local/bench.env): rebuild on change.
    println!("cargo:rerun-if-env-changed=NOVA_WIFI_SSID");
    println!("cargo:rerun-if-env-changed=NOVA_WIFI_PSK");
}
