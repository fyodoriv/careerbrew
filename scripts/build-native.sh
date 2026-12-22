#!/usr/bin/env bash
# Build the native program from this checkout, or check it.
#
#   scripts/build-native.sh          build the crates of scripts/rust-shipped-crates.txt
#   scripts/build-native.sh --check  exit 0 when the program exists and is as new as the Rust sources
#
# Exit 0 done; 1 the build failed (or --check found a missing or old program); 3 the pinned Rust is missing.
# Cargo decides whether anything changed. It builds in target/native-build, because cargo removes and then
# writes its own output file: the finished program reaches target/release with one rename.
# rust-tooling: builds Rust on purpose; what it ships is on scripts/rust-shipped-crates.txt (xtask/tests/rust_layout.rs).
set -euo pipefail
cd "$(dirname "$0")/.."

program=target/release/careerbrew-native
# What the program is made of: the crates, plus each file outside them that a crate embeds
# (include_str!; tests/unit/test_native_build.py keeps this list complete).
sources=(crates Cargo.toml Cargo.lock rust-toolchain.toml pyproject.toml config/native-routes.txt
  src/careerbrew/agent-web-mirrors.txt src/careerbrew/tutor/exercises.py
  tests/fixtures/web tests/fixtures/pm-promise-outcomes)

fresh() { # fresh <program>
  [ -x "$1" ] && [ -z "$(find "${sources[@]}" -type f ! -name '.*' -newer "$1" -print -quit 2>/dev/null)" ]
}

if [ "${1:-}" = --check ]; then
  fresh "${CAREERBREW_NATIVE_BIN:-$program}" && exit 0
  exit 1
fi
[ -f Cargo.toml ] && [ -f scripts/rust-shipped-crates.txt ] || exit 0
if [ "${SETUP_SKIP_RELEASE:-0}" = 1 ]; then echo "release CLI build skipped (SETUP_SKIP_RELEASE=1)"; exit 0; fi

# A program older than the source goes aside before the build. A build that fails, or is stopped
# halfway, then leaves Python answering instead of an old program.
aside=""
if [ -e "$program" ] && ! fresh "$program"; then
  mv -f "$program" "$program.old"
  aside="; the older program is now $program.old, so Python answers until a build succeeds"
fi

mkdir -p target
log="target/native-readiness.$$"
source scripts/rust-readiness.sh
if ! rust_readiness >"$log"; then
  pin="$(sed -n 's/^channel = "\(.*\)"$/\1/p' rust-toolchain.toml)"
  found="$( (cd / && RUSTUP_AUTO_INSTALL=0 rustc --version) 2>/dev/null | awk '{print $2}')" || found=""
  echo "native program not built: this repo pins Rust $pin, found ${found:-none} ($(sed -n 's/^FAIL  //p' "$log"); then run scripts/build-native.sh)$aside"
  rm -f "$log"
  exit 3
fi
rm -f "$log"

[ -e "$program" ] || echo "building the native program; this can take several minutes"
out="$PWD/target/native-build"
while read -r crate; do
  case "$crate" in '' | '#'*) continue ;; esac
  CARGO_TARGET_DIR="$out" PATH="$RUST_READY_BIN:$PATH" RUSTUP_AUTO_INSTALL=0 "$RUST_READY_BIN/cargo" build --release --locked --manifest-path "$crate/Cargo.toml" </dev/null || {
    echo "native program build failed (fix the error above, then run scripts/build-native.sh)$aside"
    exit 1
  }
done < scripts/rust-shipped-crates.txt

mkdir -p target/release
for built in "$out"/release/*; do
  [ -f "$built" ] && [ -x "$built" ] || continue
  name="${built##*/}"
  # A new file, then one rename: a running command keeps the old file, and nobody reads half a program.
  cp "$built" "target/release/.$name.$$"
  mv -f "target/release/.$name.$$" "target/release/$name"
done
rm -f "$program.old"
