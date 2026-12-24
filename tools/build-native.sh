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
# No program names a folder of the machine that built it: a panic's place is a path in the source,
# and the account's name stands in it. The later of two that match counts.
set -- --config "target.aarch64-linux-android.rustflags=[\"--remap-path-prefix=$HOME=/home\",\"--remap-path-prefix=$(pwd)=/grimoire\"]"
# The same for the C files, whose asserts name theirs (the cc crate adds TARGET_CFLAGS to its own).
export TARGET_CFLAGS="${TARGET_CFLAGS:-} -ffile-prefix-map=$HOME=/home -ffile-prefix-map=$(pwd)=/grimoire"
cargo ndk -t arm64-v8a --platform 30 build --release --offline -p inkchild -p grimoire-tablet -p grimoire-fetch "$@"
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
# Held to it: a flag of the environment (RUSTFLAGS) would switch the ones above off without a word.
for f in "$out/libgrimoire.so" "$out/libgrimoire_fetch.so" probe/src/main/jniLibs/arm64-v8a/libinkchild.so; do
  if LC_ALL=C grep -a -q -F "$HOME/" "$f"; then echo "$f names a folder under $HOME" >&2; exit 1; fi
done
