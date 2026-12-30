#!/bin/bash
# Builds Nightglass-Setup.exe on Linux, with MinGW, NSIS and Rust's x86_64-pc-windows-gnu target:
#   packaging/windows/build.sh <setup.exe>
# Where that target can't be downloaded, its library is built from Rust's own source: set BUILD_STD=1,
# with that source in the toolchain and rsbegin.o and rsend.o made from library/rtstartup.
set -eu
out=$(realpath -m "$1"); cd "$(dirname "$0")/../.."
target=x86_64-pc-windows-gnu; mingw=x86_64-w64-mingw32
export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=$mingw-gcc CC_x86_64_pc_windows_gnu=$mingw-gcc CXX_x86_64_pc_windows_gnu=$mingw-g++ AR_x86_64_pc_windows_gnu=$mingw-ar
std=(); if [ -n "${BUILD_STD:-}" ]; then export RUSTC_BOOTSTRAP=1; std=(-Zbuild-std=std,panic_abort,panic_unwind); fi
cargo build --release --target $target "${std[@]}"
app=$(mktemp -d); cp target/$target/release/nightglass.exe "$app"
cp "$(find target/$target/release -path '*x64/WebView2Loader.dll' | head -1)" "$app"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
(cd packaging/windows && makensis -V2 "-DAPP=$app" "-DVER=$version" "-DOUT=$out" setup.nsi)
echo "$out"
