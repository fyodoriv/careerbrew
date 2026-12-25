#!/usr/bin/env bash
# Get the native program (#2251): build it when the pinned Rust is here, else download the released one.
#
#   scripts/native-program.sh           build or download
#   scripts/native-program.sh --check   exit 0 when the next call has nothing to do
#
# Exit 0: the program is current. 1: no current program (a wrong checksum is here: nothing is installed).
# 3: no pinned Rust and no released program for this machine.
# A downloaded program keeps its release tag in <program>.release. CAREERBREW_RELEASE_URL names another
# download folder (the tests use a file:// one).
# rust-tooling: calls the build and ships nothing itself (xtask/tests/rust_layout.rs).
set -euo pipefail
cd "$(dirname "$0")/.."

program=target/release/careerbrew-native
marker=$program.release

triple() {
  case "$(uname -s)" in
    # sysctl sees through Rosetta, where uname -m says x86_64.
    Darwin) if [ "$(sysctl -n hw.optional.arm64 2>/dev/null)" = 1 ]; then echo aarch64-apple-darwin; fi ;;
    Linux) if [ "$(uname -m)" = x86_64 ]; then echo x86_64-unknown-linux-gnu; fi ;;
  esac
}
# The newest releases this checkout holds. A release without files yet leaves the one before it.
tags() { git tag --merged HEAD --list 'v[0-9]*' --sort=-v:refname 2>/dev/null | sed -n 1,3p; }
rust_here() { (source scripts/rust-readiness.sh && rust_readiness) >/dev/null 2>&1; }
downloaded() { [ -f "$marker" ] && "$program" --version >/dev/null 2>&1 </dev/null; }

# A build that fails must not take away the only program of a machine that had a downloaded one.
build() {
  local had="" status=0
  if downloaded; then had=1; fi
  bash scripts/build-native.sh || status=$?
  if [ "$status" = 0 ]; then
    rm -f "$marker"
  elif [ -n "$had" ] && [ ! -e "$program" ] && [ -e "$program.old" ]; then
    mv -f "$program.old" "$program"
    echo "kept the downloaded program of $(cat "$marker")"
  fi
  return "$status"
}

if [ "${1:-}" = --check ]; then
  if bash scripts/build-native.sh --check; then exit 0; fi
  if rust_here; then exit 1; fi
  downloaded && [ "$(cat "$marker")" = "$(tags | sed -n 1p)" ] && exit 0
  exit 1
fi

if bash scripts/build-native.sh --check || rust_here; then
  build
  exit
fi

# `repo:` in Agentfile.yaml names the repository.
repo="$(sed -n 's/^repo: *//p' Agentfile.yaml 2>/dev/null || true)"
base="${CAREERBREW_RELEASE_URL:-https://github.com/$repo/releases/download}"
name="$(triple)"
work=""
trap 'rm -rf "$work"' EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

for tag in $([ -z "$name" ] || tags); do
  if downloaded && [ "$(cat "$marker")" = "$tag" ]; then exit 0; fi
  file="careerbrew-$name.tar.gz"
  mkdir -p target/release
  rm -rf "$work"
  work="$(mktemp -d target/release/.download.XXXXXX)"
  curl -fsSL --retry 3 -o "$work/$file" "$base/$tag/$file" &&
    curl -fsSL --retry 3 -o "$work/$file.sha256" "$base/$tag/$file.sha256" || continue
  if ! (cd "$work" && shasum -a 256 -c "$file.sha256" >/dev/null 2>&1); then
    echo "native program not installed: the checksum of $file ($tag) is wrong; nothing was changed" >&2
    exit 1
  fi
  mkdir "$work/files"
  tar -xzf "$work/$file" -C "$work/files"
  "$work/files/careerbrew-native" --version >/dev/null 2>&1 </dev/null || {
    echo "native program not installed: the program of $tag does not run on this machine" >&2
    exit 1
  }
  # The build key says "built from this source", which is not true of a download.
  rm -f "$program.key" "$marker"
  for built in "$work/files"/*; do
    [ -f "$built" ] && [ -x "$built" ] || continue
    mv -f "$built" "target/release/${built##*/}"
  done
  printf '%s\n' "$tag" >"$marker"
  echo "native program: downloaded $tag"
  exit 0
done

if downloaded; then
  echo "native program: no newer download; the program of $(cat "$marker") stays" >&2
  exit 1
fi
# The build says what is missing.
build
