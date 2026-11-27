#!/bin/sh
# Builds the Rust programs for the tablet and puts them where the apps package them: named
# like libraries, because the app's library folder is the one place an app may start a program from.
set -eu
cd "$(dirname "$0")/.."
: "${ANDROID_NDK_HOME:=/opt/homebrew/share/android-commandlinetools/ndk/27.3.13750724}"
export ANDROID_NDK_HOME
# Homebrew's rustc shadows rustup's on this Mac: put the pinned toolchain first.
RUST_BIN="$(dirname "$(rustup which --toolchain 1.97.1 rustc)")"
export PATH="$RUST_BIN:$HOME/.cargo/bin:$PATH"
cargo ndk -t arm64-v8a --platform 30 build --release --offline -p inkchild -p grimoire-tablet -p grimoire-fetch
out=probe/src/main/jniLibs/arm64-v8a
mkdir -p "$out"
cp target/aarch64-linux-android/release/inkchild "$out/libinkchild.so"
ls -l "$out/libinkchild.so"
# Grimoire itself: the core with the tablet's platform, for the shell app.
out=app/src/main/jniLibs/arm64-v8a
mkdir -p "$out"
cp target/aarch64-linux-android/release/grimoire-tablet "$out/libgrimoire.so"
ls -l "$out/libgrimoire.so"
# The curl stand-in the core runs for widget packages and apps' HTTP requests (the tablet has no
# curl). The shell links
# filesDir/bin/curl to it at every start and puts that folder first on the core's PATH.
cp target/aarch64-linux-android/release/grimoire-fetch "$out/libgrimoire_fetch.so"
ls -l "$out/libgrimoire_fetch.so"
