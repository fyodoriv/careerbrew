#!/usr/bin/env bash
# The draft job's lint: clippy for the crates this branch changes (docs/ci.md).
#   clippy-changed.sh [BASE]   BASE defaults to origin/main
# rust-tooling: lints Rust on purpose and ships nothing (xtask/tests/rust_layout.rs).
set -euo pipefail
export LC_ALL=C
base=${1:-origin/main}
cd "$(git rev-parse --show-toplevel)"
paths="$(git -c core.quotePath=false diff --name-only --no-renames "$base...HEAD")"
# The lock file, the toolchain or a workspace setting reaches every crate.
if grep -qE '^(Cargo\.(toml|lock)|rust-toolchain\.toml|clippy\.toml|\.cargo/.*)$' <<< "$paths"; then
    exec cargo clippy --locked --workspace --all-targets -- -D warnings
fi
packages=()
while IFS= read -r dir; do
    # A removed crate has no manifest to name.
    [[ -n $dir && -f $dir/Cargo.toml ]] || continue
    name="$(sed -nE '/^name = "/{s/^name = "([^"]+)".*/\1/p;q;}' "$dir/Cargo.toml")"
    packages+=(-p "$name")
done <<< "$(sed -nE 's,^(crates/[^/]+|xtask)/.*,\1,p' <<< "$paths" | sort -u)"
if (( ${#packages[@]} == 0 )); then
    echo 'clippy: no crate changed'
    exit 0
fi
echo "clippy: ${packages[*]}"
cargo clippy --locked "${packages[@]}" --all-targets -- -D warnings
