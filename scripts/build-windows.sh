#!/bin/bash
# Builds dist/NothingX.exe from macOS or Linux.
# Needs: rustup target add x86_64-pc-windows-gnu, and mingw-w64 (brew install mingw-w64).
set -euo pipefail
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
cargo build --release -p nothing-x --target x86_64-pc-windows-gnu
mkdir -p dist
cp target/x86_64-pc-windows-gnu/release/nothing-x.exe dist/NothingX.exe
ls -lh dist/NothingX.exe
