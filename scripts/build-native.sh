#!/usr/bin/env bash
# Build the native program from this checkout, or check it.
#
#   scripts/build-native.sh          build the crates of scripts/rust-shipped-crates.txt
#   scripts/build-native.sh --check  exit 0 when the program runs and was built from the source as it is now,
#                                    or was downloaded on a machine with no pinned Rust (#2251)
#   scripts/build-native.sh --check-source  the first half of --check only
#   scripts/build-native.sh --key    print the content key of that source
#
# Exit 0: the program is current (or there is none to build). 1: no current program. 3: the pinned Rust is missing.
# The content key (scripts/input-key.sh) is saved next to the program. When it matches, cargo is not called.
# It builds in target/native-build for the host target, because cargo removes and then writes its own output
# file: the finished program reaches target/release with one rename.
# rust-tooling: builds Rust on purpose; what it ships is on scripts/rust-shipped-crates.txt (xtask/tests/rust_layout.rs).
set -euo pipefail
cd "$(dirname "$0")/.."
source scripts/checksum.sh

program=target/release/careerbrew-native
# What the program is made of: the crates, plus each file outside them that a crate embeds
# (include_str!; crates/cbcli/tests/map_native_build.rs keeps this list complete).
sources=(crates Cargo.toml Cargo.lock rust-toolchain.toml config/native-routes.txt
  config/handover-ledger.csv Agentfile.yaml
  config/job-sample.yaml config/models.yaml config/plan-checks.yaml config/work-safe-words.yaml knowledge/curricula/ai-engineering/work.yaml
  tests/fixtures/web tests/fixtures/pm-promise-outcomes tests/fixtures/job-switch/sample-plan.json)

# The key of careerbrew-scan (#3179): the workspace's Cargo files and the crates
# it compiles, not the command crate. Hash the bytes even for unchanged mtimes.
scan_key() {
  local inputs=(Cargo.toml Cargo.lock rust-toolchain.toml
    crates/{setup,vault,policy,purevec}/{Cargo.toml,src})
  local path
  for path in rust-toolchain .cargo/config .cargo/config.toml; do
    if [ -e "$path" ]; then inputs+=("$path"); fi
  done
  for path in "${inputs[@]}"; do
    [ -e "$path" ] || { echo "scan key: $path is missing; run: git status" >&2; return 1; }
  done
  export LC_ALL=C
  { uname -sm && find -L "${inputs[@]}" -type f -print0 |
    xargs -0 "${sha256_cmd[@]}" | sort; } | "${sha256_cmd[@]}" | cut -d' ' -f1
}
if [ "${1:-}" = --scan-key ]; then scan_key; exit; fi

# Prepare the std-only launcher with the release, so a new worktree need
# not invoke either compiler. A cold checkout can also prepare it directly.
scan_selector() (
  set -e
  umask 077
  cache="${XDG_CACHE_HOME:-$HOME/.cache}/careerbrew/leak-check"
  mkdir -p "$cache"
  src=crates/cbcli/src/scan_cache.rs
  hash="$("${sha256_cmd[@]}" <"$src")"
  helper="$cache/selector-${hash%% *}"
  if [ ! -x "$helper" ] || [ "$("${sha256_cmd[@]}" <"$helper")" != "$(cat "$helper.sha" 2>/dev/null)" ]; then
    rustc --edition 2021 "$src" -o "$helper.$$"
    "${sha256_cmd[@]}" <"$helper.$$" >"$helper.sha.$$"
    mv -f "$helper.$$" "$helper"
    mv -f "$helper.sha.$$" "$helper.sha"
  fi
  printf '%s\n' "$helper"
)
if [ "${1:-}" = --scan-selector ]; then scan_selector; exit; fi

key() { # The content of each input. A missing input or a failed scan is an error, so the program counts as old.
  local path tracked
  for path in "${sources[@]}"; do [ -e "$path" ] || return 1; done
  tracked="$(bash scripts/input-key.sh "${sources[@]}" rust-toolchain ':(glob).cargo/config*')" || return 1
  # .gitignore hides a local Cargo config from git, so its text joins the key.
  printf '%s %s\n' "$tracked" "$(cat .cargo/config .cargo/config.toml 2>/dev/null | "${sha256_cmd[@]}" 2>/dev/null)"
}

current() { # current <program>: it runs, and its saved key is the key of the source now
  local saved now
  [ -x "$1" ] && saved="$(cat "$1.key" 2>/dev/null)" && [ -n "$saved" ] &&
    now="$(key)" && [ "$saved" = "$now" ] && "$1" --version >/dev/null 2>&1 </dev/null
}

if [ "${1:-}" = --key ]; then key; exit; fi
# A released program (scripts/native-program.sh) has its tag next to it and no key.
downloaded() { [ -f "$1.release" ] && "$1" --version >/dev/null 2>&1 </dev/null; }

if [ "${1:-}" = --check-source ]; then
  current "${CAREERBREW_NATIVE_BIN:-$program}" && exit 0
  exit 1
fi
if [ "${1:-}" = --check ]; then
  checked="${CAREERBREW_NATIVE_BIN:-$program}"
  # A current source key alone cannot detect a replaced local scanner.
  if [ "${2:-}" = --scan ] && [ -f "$checked.key" ] && [ -f "$checked.scan" ]; then
    source_key="$(scan_key)"
    digest="$("${sha256_cmd[@]}" <"$checked")"
    [ "$(cat "$checked.scan")" = "$source_key $digest" ] || exit 1
  fi
  current "$checked" && exit 0
  downloaded "$checked" && ! (source scripts/rust-readiness.sh && rust_readiness) >/dev/null 2>&1 && exit 0
  exit 1
fi
[ -f Cargo.toml ] && [ -f scripts/rust-shipped-crates.txt ] || exit 0
if [ "${SETUP_SKIP_RELEASE:-0}" = 1 ]; then echo "release CLI build skipped (SETUP_SKIP_RELEASE=1)"; exit 0; fi
# The doctor runs the checkers of careerbrew-xtask offline, and the build downloads only what the program
# itself needs (#1868). So each new Cargo.lock is downloaded once in full, also when the program is current.
# A failed download never fails this script: the next run tries again, and the doctor names the command.
libraries() {
  local lock saved=target/libraries.key
  lock="$("${sha256_cmd[@]}" <Cargo.lock)" || return 0
  [ "$lock" != "$(cat "$saved" 2>/dev/null)" ] || return 0
  if [ -z "${RUST_READY_BIN:-}" ]; then
    source scripts/rust-readiness.sh
    rust_readiness >/dev/null 2>&1 || return 0
  fi
  if PATH="$RUST_READY_BIN:$PATH" RUSTUP_AUTO_INSTALL=0 "$RUST_READY_BIN/cargo" fetch --locked </dev/null; then
    { mkdir -p target && printf '%s\n' "$lock" >"$saved"; } || true
  else
    echo "the libraries of the doctor checks were not downloaded; run: cargo fetch --locked"
  fi
}
# The commit a build here came from: no older release replaces it (scripts/native-program.sh).
stamp() { git rev-parse --verify -q HEAD >"$program.commit" 2>/dev/null || rm -f "$program.commit"; }
if current "$program"; then stamp; libraries; exit 0; fi

log=""
stage=""
replaced=()
cleanup() {
  local name
  rm -f "$log"
  [ -n "$stage" ] || return 0
  for name in ${replaced[@]+"${replaced[@]}"}; do
    if [ -e "$stage/$name" ]; then
      [ "$stage/$name" -ef "target/release/$name" ] || mv -f "$stage/$name" "target/release/$name"
    else
      rm -f "target/release/$name"
    fi
  done
  rm -rf "$stage"
}
trap cleanup EXIT
trap 'exit 129' HUP
trap 'exit 130' INT
trap 'exit 143' TERM
unwritable() {
  echo "native program: cannot write target/release (the error above). Free disk space or make the folder writable (chmod u+w target/release), then run scripts/build-native.sh"
  exit 1
}

# A program that is not current goes aside before the build. A build that fails, or is stopped
# halfway, then leaves Python answering instead of an old program. Without uv there is no Python
# to answer, and a downloaded program may be all this machine can get: then it stays until the
# new one is ready.
aside="" moved=""
if [ -e "$program" ]; then
  if downloaded "$program" || ! command -v uv >/dev/null 2>&1; then
    aside="; the program you have stays"
  else
    mv -f "$program" "$program.old" || unwritable
    moved=1
    aside="; the older program is now $program.old, so Python answers until a build succeeds"
  fi
fi

mkdir -p target
log="target/native-readiness.$$"
source scripts/rust-readiness.sh
if ! rust_readiness >"$log"; then
  pin="$(sed -n 's/^channel = "\(.*\)"$/\1/p' rust-toolchain.toml)"
  found="$( (cd / && RUSTUP_AUTO_INSTALL=0 rustc --version) 2>/dev/null | awk '{print $2}')" || found=""
  echo "native program not built: this repo pins Rust $pin, found ${found:-none} ($(sed -n 's/^FAIL  //p' "$log"); then run scripts/build-native.sh)$aside"
  exit 3
fi
host="$(RUSTUP_AUTO_INSTALL=0 "$RUST_READY_BIN/rustc" -vV | sed -n 's/^host: //p')"
before="$(key)" && [ -n "$host" ] || {
  echo "native program not built: cannot read the build inputs or the host (a missing file, or not a git checkout)$aside"
  exit 1
}

echo "building the native program; this can take several minutes"
scan_before="$(scan_key 2>/dev/null)" || scan_before=""
out="$PWD/target/native-build"
# Cargo trusts file times. A changed file can keep an old time (a copy that preserves times), so
# the crate roots get a new one: each local crate is compiled again from what the files say now.
find crates -type f \( -name lib.rs -o -name main.rs -o -name build.rs \) -exec touch {} +
while read -r crate; do
  case "$crate" in '' | '#'*) continue ;; esac
  # --target wins over build.target and CARGO_BUILD_TARGET, so the output path is known.
  CARGO_TARGET_DIR="$out" PATH="$RUST_READY_BIN:$PATH" RUSTUP_AUTO_INSTALL=0 "$RUST_READY_BIN/cargo" build --release --locked --manifest-path "$crate/Cargo.toml" --target "$host" </dev/null || {
    echo "native program build failed (fix the error above, then run scripts/build-native.sh)$aside"
    exit 1
  }
done < scripts/rust-shipped-crates.txt

# Another session, or a pull, can change the source while cargo runs: an older build is not published.
[ "$(key)" = "$before" ] || {
  echo "native program not published: the source changed during the build; run scripts/build-native.sh again"
  exit 1
}
# Copy the entire set before replacing any executable or its source key.
if [ -n "$moved" ]; then
  mv -f "$program.old" "$program" || unwritable
  aside="; the program you have stays"
fi
mkdir -p target/release && mkdir "target/release/.publish.$$" || unwritable
stage="target/release/.publish.$$"
names=()
for built in "$out/$host"/release/*; do
  [ -f "$built" ] && [ -x "$built" ] || continue
  name="${built##*/}"
  cp "$built" "$stage/.$name.$$" || unwritable
  names+=("$name")
done
"$stage/.careerbrew-native.$$" --version >/dev/null 2>&1 </dev/null || {
  echo "native program build left no program that runs at $program; run scripts/build-native.sh$aside"
  exit 1
}
printf '%s\n' "$before" >"$stage/.careerbrew-native.key.$$" || unwritable
names+=(careerbrew-native.key)
if [ -n "$scan_before" ] && [ "$scan_before" = "$(scan_key)" ]; then
  digest="$("${sha256_cmd[@]}" <"$stage/.careerbrew-native.$$")"
  printf '%s %s\n' "$scan_before" "$digest" >"$stage/.careerbrew-native.scan.$$" || unwritable
  names+=(careerbrew-native.scan)
fi
# Keep the old inodes until the installed CLI starts. A failed rename rolls back too.
for name in "${names[@]}"; do
  dest="target/release/$name"
  if [ -e "$dest" ]; then ln "$dest" "$stage/$name" || unwritable; fi
  replaced+=("$name")
  mv -f "$stage/.$name.$$" "$dest" || unwritable
done
"$program" --version >/dev/null 2>&1 </dev/null || {
  echo "native program build left no program that runs at $program; run scripts/build-native.sh$aside"
  exit 1
}
replaced=()
if [ -n "$scan_before" ] && [ -f "$program.scan" ]; then
  if [ -z "${CI:-}${GITHUB_ACTIONS:-}" ] && [ -f crates/cbcli/src/scan_cache.rs ]; then
    PATH="$RUST_READY_BIN:$PATH" bash scripts/build-native.sh --scan-selector >/dev/null ||
      echo "native program built without the optional scanner cache" >&2
  fi
fi
rm -f "$program.old" "$program.release"
stamp

libraries
