#!/usr/bin/env bash
# Get the native program (#2251): build it when the pinned Rust is here, else download the released one.
#
#   scripts/native-program.sh           build or download
#   scripts/native-program.sh --check   exit 0 when the next call has nothing to do
#   scripts/native-program.sh --recover-launcher   allow a working release if the download is unavailable
#
# Exit 0: the program is current. 1: no current program (a wrong checksum is here: nothing is installed).
# 3: no pinned Rust and no released program for this machine.
# A downloaded program keeps its release tag in <program>.release. A corporate machine downloads only
# after `git config careerbrew.allowDownload true` (docs/corporate-machine.md).
# CAREERBREW_RELEASE_URL names another download folder; a file:// one needs CAREERBREW_TEST_RELEASE=1.
# rust-tooling: calls the build and ships nothing itself (xtask/tests/rust_layout.rs).
set -euo pipefail
# Resolve a relative machine record before changing to the checkout.
case "${CAREERBREW_HOME:-}" in
  ""|/*|"~/"*) ;;
  *) export CAREERBREW_HOME="$PWD/$CAREERBREW_HOME" ;;
esac
cd "$(dirname "$0")/.."
source scripts/checksum.sh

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
tags() { git tag --merged HEAD --list 'v[0-9]*' --sort=-v:refname 2>/dev/null | sed -n 1,10p; }
rust_here() { (source scripts/rust-readiness.sh && rust_readiness) >/dev/null 2>&1; }
downloaded() { [ -f "$marker" ] && "$program" --version >/dev/null 2>&1 </dev/null; }
at_least() { [ "$1" = "$2" ] || [ "$(printf '%s\n' "$1" "$2" | sort -V | tail -1)" = "$1" ]; }
current_release() { [[ "$1" == v[0-9]* ]] && { [ -z "$2" ] || at_least "$1" "$2"; }; }
sha256() {
  "${sha256_cmd[@]}" "$1" | awk '{print $1}'
}

data="${CAREERBREW_HOME:-$PWD/private}"
case "$data" in \~/*) data="$HOME/${data#??}" ;; esac

# The role the installer was given, else what the machine says.
# 0: personal. 1: corporate. 2: nobody can read it, so nothing is downloaded without a yes.
personal() {
  local shown=""
  if [ -n "${CAREERBREW_MACHINE_ROLE:-}" ]; then
    [ "$CAREERBREW_MACHINE_ROLE" = personal ]
    return
  fi
  [ -e "$data/machine.yaml" ] || return 0
  if [ -x "$program" ]; then
    shown="$(CAREERBREW_NATIVE_REPO="$PWD" "$program" machine show 2>/dev/null </dev/null)" || return 2
  else
    # Without a program, accept one plain role. Do not guess at a sealed or ambiguous file.
    shown="$(awk '
      /^role:/ { print; next }
      /^label: / || /^[[:space:]]*(#|$)/ { next }
      { exit 1 }
    ' "$data/machine.yaml" 2>/dev/null)" || return 2
    case "$shown" in
      "role: personal") return 0 ;;
      "role: corporate") return 1 ;;
      *) return 2 ;;
    esac
  fi
  case "${shown%%$'\n'*}" in
    "role: personal"|"role: personal label:"*) return 0 ;;
    "role: corporate"|"role: corporate label:"*) return 1 ;;
    *) return 2 ;;
  esac
}

if [ "${1:-}" = --check ]; then
  if rust_here; then
    bash scripts/build-native.sh --check-source && exit 0
    exit 1
  fi
  if downloaded; then
    current_release "$(cat "$marker")" "$(tags | sed -n 1p)" && exit 0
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
releases="$(tags || true)"
installed=""
if downloaded; then
  installed="$(cat "$marker")"
  # No known newer version means no download and no permission prompt.
  current_release "$installed" "${releases%%$'\n'*}" && exit 0
  [[ "$installed" == v[0-9]* ]] || installed=unfinished
fi
role=0
if [ -n "$name" ] && [ -n "$releases" ]; then personal || role=$?; fi
if [ "$role" != 0 ] && [ "$(git config --get careerbrew.allowDownload || true)" != true ]; then
  {
    if [ "$role" = 1 ]; then
      echo "native program not downloaded: this corporate machine needs approval."
    else
      echo "native program not downloaded: the role in $data/machine.yaml cannot be read here."
      echo "On a personal machine, run this command:"
      printf 'CAREERBREW_HOME=%q %q --role personal\n' "$data" "$PWD/scripts/install.sh"
    fi
    echo "On a work machine, run these commands only after approval:"
    printf 'git -C %q config careerbrew.allowDownload true\n' "$PWD"
    printf 'CAREERBREW_HOME=%q %q\n' "$data" "$PWD/scripts/native-program.sh"
  } >&2
  if downloaded; then exit 1; fi
  exec bash scripts/build-native.sh
fi

# `repo:` in Agentfile.yaml names the repository.
repo="$(sed -n 's/^repo: *//p' Agentfile.yaml 2>/dev/null || true)"
base="${CAREERBREW_RELEASE_URL:-https://github.com/$repo/releases/download}"
proto='=https'
case "$base" in file://*) [ "${CAREERBREW_TEST_RELEASE:-}" != 1 ] || proto='=file' ;; esac
get() {
  # Only show individual transfer errors when there is no working release.
  local flags=-fsSL
  if [ -n "$installed" ]; then flags=-fsL; fi
  curl "$flags" --retry 3 --proto "$proto" --proto-redir "$proto" -o "$1" "$2"
}
work=""
trap 'rm -rf "$work"' EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

# A release must not replace a newer program built here. For a commit on main, newer means: the
# release does not hold that commit. A commit that is not on main is in no release, so for it, and
# for a build that saved no commit, the times decide: a release made after the build is newer.
local_commit="" built_at=""
if [ ! -f "$marker" ] && "$program" --version >/dev/null 2>&1 </dev/null; then
  local_commit="$(cat "$program.commit" 2>/dev/null || true)"
  git merge-base --is-ancestor "$local_commit" origin/main 2>/dev/null || {
    local_commit=""
    built_at="$(date -r "$program" +%s)"
  }
fi
# After an interrupted rename the marker cannot tell us which program runs.
# Retry the newest archive only, and never go below the running version.
interrupted() {
  echo "Download interrupted. Keeping the working program until the newer release is available." >&2
  exit 1
}
retry=""
if [ "$installed" = unfinished ]; then
  version="$("$program" --version </dev/null)"
  retry="v${version#careerbrew }"
fi
[ -n "$name" ] || releases=""
for tag in $releases; do
  if [ -n "$retry" ] && ! at_least "$tag" "$retry"; then interrupted; fi
  [ -z "$local_commit" ] || git merge-base --is-ancestor "$local_commit" "$tag" 2>/dev/null || continue
  [ -z "$built_at" ] || [ "$(git log -1 --format=%ct "$tag^{commit}")" -gt "$built_at" ] || continue
  file="careerbrew-$name.tar.gz"
  mkdir -p target/release
  rm -rf "$work"
  work="$(mktemp -d target/release/.download.XXXXXX)"
  if ! get "$work/$file" "$base/$tag/$file" || ! get "$work/$file.sha256" "$base/$tag/$file.sha256"; then
    [ -z "$retry" ] || interrupted
    if [ -n "$installed" ]; then
      echo "native program: no newer download; the program of $installed stays" >&2
      # Restore the command offline. A regular update must still retry later.
      if [ "${1:-}" = --recover-launcher ] && downloaded; then exit 0; fi
      echo "Could not download $tag. Retry scripts/native-program.sh when the release is available." >&2
      exit 1
    fi
    continue
  fi
  # The hash of the file that was asked for; the .sha256 file does not choose what is checked.
  if ! digest="$(sha256 "$work/$file")" || [ -z "$digest" ] || [ "$digest" != "$(awk 'NR==1{print $1}' "$work/$file.sha256")" ]; then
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
  # A run that stops in between leaves a marker that is no tag, so the next run fetches again.
  printf 'unfinished\n' >"$marker"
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
