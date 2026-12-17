#!/bin/sh
# Cross-build hint for a Linux machine that already has the GNU Windows target.
# The supported package is scripts/package-windows.ps1 on Windows.
set -eu
cd "$(dirname "$0")/.."
if ! rustup target list --installed | grep -q '^x86_64-pc-windows-gnu$'; then
  echo "Install the target first: rustup target add x86_64-pc-windows-gnu" >&2
  echo "The linker is mingw-w64 gcc (x86_64-w64-mingw32-gcc)." >&2
  exit 1
fi
cargo test --workspace
cargo build --release -p doogle-pro --target x86_64-pc-windows-gnu
echo "Binary: target/x86_64-pc-windows-gnu/release/DooglePro.exe"
echo "Zip it on Windows with scripts/package-windows.ps1, or copy the exe next to a portable marker."
