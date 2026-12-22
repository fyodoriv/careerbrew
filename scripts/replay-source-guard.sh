#!/usr/bin/env bash
# rust-tooling: builds and runs only the repository check test binary.
# Run the repository checks before setup in the hosted xtask job.
set -euo pipefail
[[ ! -e .venv ]] || { echo "Replay needs a checkout without .venv." >&2; exit 1; }
tools=$(mktemp -d)
trap 'rm -rf "$tools"' EXIT
ln -s "$(command -v git)" "$tools/git"
ln -s "$(command -v dirname)" "$tools/dirname"
binary=$(cargo test --locked --no-run -p careerbrew-xtask --test repository_checks --message-format=json |
    jq -er 'select(.reason == "compiler-artifact" and .target.name == "repository_checks" and .profile.test) | .executable')
for zone in UTC Asia/Tokyo; do
    env -i PATH="$tools" HOME="$tools" TZ="$zone" "$binary"
done
