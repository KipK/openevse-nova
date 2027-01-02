#!/usr/bin/env bash
# The pinned Xtensa toolchain, espflash and ldproxy, for the workflows that build the firmware. The versions come
# from the workflow's `env` (firmware/esp32/TOOLCHAIN.md); GITHUB_TOKEN spares espup the anonymous rate limit.
# Run it outside the repository: its rust-toolchain.toml would pull stable for cargo install.
set -euo pipefail
: "${ESPUP_VERSION:?}" "${XTENSA_RUST_VERSION:?}" "${XTENSA_GCC_VERSION:?}" "${ESPFLASH_VERSION:?}" "${LDPROXY_VERSION:?}"
mkdir -p ~/.cargo/bin
base=https://github.com/esp-rs
curl -fsSL --retry 5 --retry-all-errors -o ~/.cargo/bin/espup "$base/espup/releases/download/v${ESPUP_VERSION}/espup-x86_64-unknown-linux-gnu"
chmod +x ~/.cargo/bin/espup
tmp=$(mktemp -d)
curl -fsSL --retry 5 --retry-all-errors -o "$tmp/espflash.zip" "$base/espflash/releases/download/v${ESPFLASH_VERSION}/espflash-x86_64-unknown-linux-gnu.zip"
unzip -q "$tmp/espflash.zip" -d "$tmp"
install -m 0755 "$tmp/espflash" ~/.cargo/bin/espflash
cargo install ldproxy --version "$LDPROXY_VERSION" --locked
espup install --targets esp32,esp32s3 --toolchain-version "$XTENSA_RUST_VERSION" \
  --crosstool-toolchain-version "$XTENSA_GCC_VERSION" --export-file ~/export-esp.sh
