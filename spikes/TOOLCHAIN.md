# Spike toolchain (pinned)

| Component | Version |
|---|---|
| espup | 0.19.0 |
| Xtensa Rust (`esp` channel) | 1.97.0.0 (`rustc 1.97.0-nightly (8ea53bcd7 2026-07-08)`) |
| xtensa-esp-elf GCC | esp-16.1.0_20260609 |
| Xtensa LLVM (esp-clang) | esp-21.1.3_20260408 |
| espflash | 4.7.0 |
| ldproxy | latest at install (2026-12-08) |

Install (reproducible):

```sh
cargo install espup@0.19.0 espflash@4.7.0 ldproxy --locked
espup install --toolchain-version 1.97.0.0 --export-file ~/export-esp.sh
. ~/export-esp.sh   # every new shell, before building a spike
```

`rustup` channel `esp` is the name espup gives the Xtensa toolchain; `spikes/rust-toolchain.toml`
selects it for everything under `spikes/`. The host workspace (`crates/`) keeps the stable
toolchain from the root `rust-toolchain.toml` and never needs Xtensa.

Known risk (design): the Xtensa fork had ICE/miscompile bugs in 2026 — do not bump the version
without re-running the spikes and L3 smoke checks.
