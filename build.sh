#!/bin/bash
# Copyright (c) 2026 PHRANK INDUSTRIES. Noncommercial use only: see LICENSE.md.
# Build gneh3 for the Pi, on a Linux PC or in WSL. Puts two static binaries in dist/,
# one for 64-bit Raspberry Pi OS and one for 32-bit, where install.sh looks for them.
#
# One-time setup (Rust from https://rustup.rs, zig from https://ziglang.org):
#     rustup target add aarch64-unknown-linux-musl armv7-unknown-linux-musleabihf
#     cargo install cargo-zigbuild
#
# zig is only here as a cross-linker. Nobody has to learn zig. Yet.
set -euo pipefail
cd "$(dirname "$0")"
mkdir -p dist
for pair in aarch64:aarch64-unknown-linux-musl armv7:armv7-unknown-linux-musleabihf; do
    arch="${pair%%:*}"
    target="${pair#*:}"
    echo "== $target"
    cargo zigbuild --release --target "$target"
    cp "${CARGO_TARGET_DIR:-target}/$target/release/gneh3" "dist/gneh3-$arch"
done
ls -l dist/
echo "Now copy this folder (dist/ and install.sh at least) to the Pi and run:  sudo bash install.sh"
