# Xtensa toolchain (pinned)

| Component | Version |
|---|---|
| espup | 0.19.0 |
| Xtensa Rust (`esp` channel) | 1.100.0.0 (`rustc 1.100.0-nightly (860c29730 2026-11-16)`) |
| xtensa-esp-elf GCC | esp-16.1.0_20260609 |
| Xtensa LLVM (esp-clang) | esp-22.1.4_20260825 (installed by espup with 1.100.0.0) |
| espflash | 4.7.0 |
| ldproxy | latest at install (2026-12-08) |

Install (reproducible):

```sh
cargo install espup@0.19.0 espflash@4.7.0 ldproxy --locked
espup install --targets esp32,esp32s3 --toolchain-version 1.100.0.0 \
  --crosstool-toolchain-version 16.1.0_20260609 --export-file ~/export-esp.sh
. ~/export-esp.sh   # every new shell, before building the firmware
```

`rustup` channel `esp` is the name espup gives the Xtensa toolchain; `rust-toolchain.toml`, in this folder,
selects it for the firmware. The host workspace (`crates/`) keeps the stable toolchain from the root
`rust-toolchain.toml` and never needs Xtensa.

Known risk: the Xtensa fork had ICE/miscompile bugs in 2026 — do not bump the version
without re-running the L2 suite and L3 smoke checks.

## Crates

The firmware uses esp-hal 1.3.0, esp-rtos 0.5.0, esp-radio 1.0.0-rc.0,
esp-alloc 0.12.0, esp-storage 0.11.0 and esp-bootloader-esp-idf 0.7.0,
which declare `rust-version = 1.100`: hence the 1.100.0.0 toolchain
above.
`build.sh` passes the unstable compiler option `-Zlocation-detail=none` for esp32: on a toolchain
upgrade, check that it still exists and that the image size has not jumped.
