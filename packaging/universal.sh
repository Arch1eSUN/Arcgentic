#!/bin/sh
# Build one program that runs on Apple silicon and on Intel Macs.
# Usage: packaging/universal.sh <output file>
set -eu

cd "$(dirname "$0")/.."
rustup target add aarch64-apple-darwin x86_64-apple-darwin
cargo build --release --locked --target aarch64-apple-darwin --target x86_64-apple-darwin
mkdir -p "$(dirname "$1")"
lipo -create -output "$1" \
  target/aarch64-apple-darwin/release/arcgentic \
  target/x86_64-apple-darwin/release/arcgentic
# The linker signs only the Apple silicon half; an ad-hoc signature covers both.
codesign --force --sign - "$1"
codesign --verify --strict --all-architectures "$1"
