#!/usr/bin/env bash
# Get the native program (#2251): build it when the pinned Rust is here, else download the released one.
#
#   scripts/native-program.sh           build or download
#   scripts/native-program.sh --check   exit 0 when the next call has nothing to do
#
# Exit 0: the program is current. 1: no current program (a wrong checksum is here: nothing is installed).
# 3: no pinned Rust and no released program for this machine.
# A downloaded program keeps its release tag in <program>.release. A corporate machine downloads only
# after `git config careerbrew.allowDownload true` (docs/corporate-machine.md).
# CAREERBREW_RELEASE_URL names another download folder; a file:// one needs CAREERBREW_TEST_RELEASE=1.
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
sha256() {
  if command -v shasum >/dev/null; then shasum -a 256 "$1"; else sha256sum "$1"; fi | awk '{print $1}'
}

# The role the installer was given, else what the machine says. A role nobody can read counts as corporate.
personal() {
  local data="${CAREERBREW_HOME:-$PWD/private}" shown=""
  case "$data" in "~/"*) data="$HOME/${data#??}" ;; esac
  if [ -n "${CAREERBREW_MACHINE_ROLE:-}" ]; then
    [ "$CAREERBREW_MACHINE_ROLE" = personal ]
    return
  fi
  [ -e "$data/machine.yaml" ] || return 0
  if [ -x "$program" ]; then
    shown="$(CAREERBREW_NATIVE_REPO="$PWD" "$program" machine show 2>/dev/null </dev/null || true)"
  elif [ -x .venv/bin/careerbrew ]; then
    shown="$(.venv/bin/careerbrew machine show 2>/dev/null </dev/null || true)"
  else
    # No program yet: a plain file answers, a sealed one stays unread.
    shown="$(cat "$data/machine.yaml" 2>/dev/null || true)"
  fi
  grep -q '^role: personal' <<<"$shown"
}

if [ "${1:-}" = --check ]; then
  if rust_here; then
    bash scripts/build-native.sh --check-source && exit 0
    exit 1
  fi
  if downloaded; then
    [ "$(cat "$marker")" = "$(tags | sed -n 1p)" ] && exit 0
    exit 1
  fi
  bash scripts/build-native.sh --check-source && exit 0
  exit 1
fi

# A program built from the source as it is needs no download, with or without Rust.
if rust_here || bash scripts/build-native.sh --check-source; then
  exec bash scripts/build-native.sh
fi

# The daily update fetches with --no-tags, so a new release is seen only when asked for. Offline is fine.
GIT_TERMINAL_PROMPT=0 git fetch --quiet --tags origin >/dev/null 2>&1 </dev/null || true

name="$(triple)"
if [ -n "$name" ] && [ -n "$(tags)" ] && ! personal && [ "$(git config --get careerbrew.allowDownload || true)" != true ]; then
  echo "native program not downloaded: a corporate machine takes a released program only after you run: git -C $PWD config careerbrew.allowDownload true" >&2
  if downloaded; then exit 1; fi
  exec bash scripts/build-native.sh
fi

# `repo:` in Agentfile.yaml names the repository.
repo="$(sed -n 's/^repo: *//p' Agentfile.yaml 2>/dev/null || true)"
base="${CAREERBREW_RELEASE_URL:-https://github.com/$repo/releases/download}"
proto='=https'
case "$base" in file://*) [ "${CAREERBREW_TEST_RELEASE:-}" != 1 ] || proto='=file' ;; esac
get() { curl -fsSL --retry 3 --proto "$proto" --proto-redir "$proto" -o "$1" "$2"; }
work=""
trap 'rm -rf "$work"' EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

built="$(cat "$program.commit" 2>/dev/null || true)"
for tag in $([ -z "$name" ] || tags); do
  # A release without the commit of a program built here is older than that program.
  [ -z "$built" ] || git merge-base --is-ancestor "$built" "$tag" 2>/dev/null || continue
  if downloaded && [ "$(cat "$marker")" = "$tag" ]; then exit 0; fi
  file="careerbrew-$name.tar.gz"
  mkdir -p target/release
  rm -rf "$work"
  work="$(mktemp -d target/release/.download.XXXXXX)"
  get "$work/$file" "$base/$tag/$file" && get "$work/$file.sha256" "$base/$tag/$file.sha256" || continue
  # The hash of the file that was asked for; the .sha256 file does not choose what is checked.
  if [ "$(sha256 "$work/$file")" != "$(awk 'NR==1{print $1}' "$work/$file.sha256")" ]; then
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
  rm -f "$program.key" "$program.commit"
  # One rename each: the old program answers until the new one is in place.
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
exec bash scripts/build-native.sh
