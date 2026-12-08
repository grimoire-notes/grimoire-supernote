#!/bin/sh
# Builds the paper pack: Grimoire's papers as page templates for the tablet's own notes app, drawn by
# the core's paper code, for a release's assets (tools/paper-pack/README.md). From a clean checkout:
#
#   tools/paper-pack.sh [out-dir]
#
# Writes <out-dir>/<name>/ (the PNGs, the PDFs, contact-sheet.png, README.txt) and <out-dir>/<name>.zip.
# out-dir is build/paper-pack when absent; name is grimoire-papers-<today>, or $PAPER_PACK_NAME.
# A folder and zip of that name are replaced only when the folder is an earlier pack (it holds
# .made-by-paper-pack); anything else of that name is refused and left alone.
# A host build only: nothing here touches the tablet's build (tools/build-native.sh) or a device.
set -eu
here="$(pwd)"
cd "$(dirname "$0")/.."
case "${1:-}" in
"") out="$PWD/build/paper-pack" ;;
/*) out="$1" ;;
*) out="$here/$1" ;;
esac
name="${PAPER_PACK_NAME:-grimoire-papers-$(date +%Y-%m-%d)}"
# The papers are the core's drawing: the submodule must be checked out.
[ -f core/rust/src/paper.rs ] || git submodule update --init core
# Homebrew's rustc shadows rustup's on this Mac: put the pinned toolchain first.
RUST_BIN="$(dirname "$(rustup which --toolchain 1.97.1 rustc)")"
export PATH="$RUST_BIN:$HOME/.cargo/bin:$PATH"
mkdir -p "$out"
# The tool is its own workspace, with its own target folder.
CARGO_TARGET_DIR="$PWD/tools/paper-pack/target" \
	cargo run --release --locked --manifest-path tools/paper-pack/Cargo.toml -- "$out" "$name"
