#!/usr/bin/env bash
# rust-tooling: Build only the selected component drivers and their parity test.
set -euo pipefail
pin=06dc61a5dc3d78192816f67ba9b383264dddf118
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
mode=${1:-}
case "$mode" in
    record)
        git archive "$pin" -- . ':!private/**' ':!data/**' \
            ':!**/private/**' ':!**/data/**' | tar -x -C "$scratch"
        uv sync --locked --group dev --directory "$scratch" --quiet
        mkdir "$scratch/answers"
        ;;
    replay)
        [[ ! -e .venv ]] || { echo "Replay before environment setup." >&2; exit 1; }
        ;;
    *) echo "usage: $0 record|replay" >&2; exit 2 ;;
esac
steps=(05 06 07 08 09 10 11 12 13 14 15 16 17 18 20 21 22 23 24)
spec=xtask/tests/fixtures/component-parity.json
filters=(recorded_component)
targets=(--bin exercise-fixture-runner)
for n in "${steps[@]}"; do
    filters+=("rust_${n}_")
    targets+=(-p "$(jq -er --arg k "rust$n" '.[$k].package' "$spec")" --bin "$(jq -er --arg k "rust$n" '.[$k].bin' "$spec")")
done
cargo build --locked "${targets[@]}"
binary=$(cargo test --locked --no-run -p careerbrew-xtask --test component_parity --message-format=json |
    jq -er 'select(.reason == "compiler-artifact" and .target.name == "component_parity" and .profile.test) | .executable')
bins="${CARGO_TARGET_DIR:-$PWD/target}/debug"
file=xtask/tests/fixtures/oracle/components.json
if [[ "$mode" == record ]]; then
    CB_COMPONENT_RECORD="$scratch" CB_COMPONENT_BINS="$bins" "$binary" "${filters[@]}" --test-threads=2
    for n in "${steps[@]}"; do
        jq --arg k "rust$n" '{($k): .}' "$scratch/answers/rust$n.json"
    done | jq -s --arg revision "$pin" '{revision: $revision, cases: add}' > "$scratch/answers.json"
    cp "$scratch/answers.json" "$file"
else
    mkdir "$scratch/bin" "$scratch/used"
    # rust15 rechecks run the real success, failure and signal commands.
    # Resolve files even when the shell also has builtins with these names.
    for tool in git true false sh shasum; do
        ln -s "$(type -P "$tool")" "$scratch/bin/$tool"
    done
    env -i CB_COMPONENT_USED="$scratch/used" PATH="$scratch/bin" HOME="$scratch" TZ="${TZ:-UTC}" CB_COMPONENT_BINS="$bins" \
        "$binary" "${filters[@]}" --test-threads=2
    jq -r '.cases | keys[]' "$file" > "$scratch/names"
    [[ -s "$scratch/names" ]] || { echo "no recorded components" >&2; exit 1; }
    while read -r name; do
        [[ -f "$scratch/used/$name" ]] || { echo "unused component: $name" >&2; exit 1; }
    done < "$scratch/names"
fi
