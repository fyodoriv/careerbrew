#!/usr/bin/env bash
# rust-tooling: prove the installed release takes over from the December updater (#3240).
set -euo pipefail
[[ ${GITHUB_ACTIONS:-} == true && ${RUNNER_OS:-} == Linux ]] || exit 2
old=38daf0192ea9c92badce8c5c823f1fd853245f03
head=$(git rev-parse HEAD)
git merge-base --is-ancestor "$old" "$head"
scratch=$(mktemp -d "$RUNNER_TEMP/december.XXXXXXXX")
trap 'rm -rf "$scratch"' EXIT
remote="$scratch/remote.git"
git clone --quiet --bare --shared . "$remote"
bare() { git --git-dir="$remote" "$@"; }
bare symbolic-ref HEAD refs/heads/main

# A release for a computer without the pinned compiler. Only local files
# supply the checkout and binary, including the checksum the installer reads.
export CAREERBREW_TEST_RELEASE=1 CAREERBREW_RELEASE_URL="file://$scratch/releases"
export RUSTC=/nonexistent CAREERBREW_EVENTS=off CAREERBREW_LLM=off
tag=v9999.0.0
bare tag "$tag" "$head"
mkdir -p "$scratch/releases/$tag"
archive="$scratch/releases/$tag/careerbrew-x86_64-unknown-linux-gnu.tar.gz"
tar -czf "$archive" -C target/release careerbrew-native
sha256sum "$archive" > "$archive.sha256"
expected=$(target/release/careerbrew-native --version)

# Negative control: the same tree without the sync manifest.
tree=$(bare ls-tree "$head" | awk '$4 != "pyproject.toml"' | bare mktree)
control=$(bare -c user.name=Fixture -c user.email=test@example.com commit-tree "$tree" -p "$head" -m control)

upgrade() (
  target=$1
  export HOME="$scratch/$target"
  export CAREERBREW_HOME="$HOME/records" CAREERBREW_BIN_DIR="$HOME/.local/bin"
  export PATH="$CAREERBREW_BIN_DIR:$PATH"
  mkdir -p "$HOME"
  bare update-ref refs/heads/main "$old"
  git clone --quiet --shared "$remote" "$HOME/checkout"
  cd "$HOME/checkout"
  test "$(git rev-parse HEAD)" = "$old"
  uv sync --locked
  bash scripts/install-launcher.sh
  launcher="$CAREERBREW_BIN_DIR/careerbrew"
  grep -q 'exec uv run' "$launcher"
  test -x .venv/bin/careerbrew
  bare update-ref refs/heads/main "$target"
  status=0
  careerbrew day start --update-only >"$HOME/old.log" 2>&1 || status=$?
  echo "December updater exit $status"
  if [[ $(git rev-parse HEAD) != "$target" ]]; then
    echo "December checkout did not fast-forward" >&2
    exit 1
  fi
  if [[ $target == "$control" ]]; then
    test "$status" != 0
    grep -q 'exec uv run' "$launcher"
    test ! -e target/release/careerbrew-native
    # Keep uv on PATH, but avoid looking up the broken launcher recursively.
    if PATH="${PATH#*:}" "$launcher" --version >"$HOME/version.log" 2>&1; then exit 1; fi
    echo "RED: no manifest, December launcher stranded"
    exit 0
  fi
  # Late imports in the retired process can fail after a successful install.
  # Prove both subsequent calls independently, with uv unavailable.
  test ! -e .venv/bin/careerbrew || { echo "sync left the old console installed"; exit 1; }
  grep -qx 'mode=native' "$launcher" || { echo "native launcher missing"; exit 1; }
  test "$(cat target/release/careerbrew-native.release)" = "$tag"
  printf '#!/bin/sh\ntouch "$HOME/uv-attempt"\nexit 127\n' > "$CAREERBREW_BIN_DIR/uv"
  chmod +x "$CAREERBREW_BIN_DIR/uv"
  hash -r
  test "$(careerbrew --version)" = "$expected"
  careerbrew day start --update-only
  test ! -e "$HOME/uv-attempt"
  echo "GREEN: native version and daily update succeeded"
)
upgrade "$control"
upgrade "$head"
