#!/usr/bin/env bash
# rust-tooling: regenerate synthetic answers or check the emitter in isolation.
set -euo pipefail
# This fixture has its own pin, which includes the emitter driver.
pin=ef2375a11e52777c4610d95a2a34db77ccded8bb
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
suite=(--locked -p careerbrew-cli --test pyyaml_emitter)
case ${1:-} in
    record)
        for path in pyproject.toml uv.lock .python-version; do
            git show "$pin:$path" > "$scratch/$path"
        done
        git show "$pin:tests/oracles/pyyaml_emitter.py" > "$scratch/emitter.py"
        uv sync --locked --no-dev --no-install-project --directory "$scratch" --quiet
        printf '%s\n' "$pin" > "$scratch/revision"
        CB_YAML_EXPORT="$scratch/cases.json" cargo test "${suite[@]}" -- native_emitter_matches_pyyaml --exact
        env -i PATH=/usr/bin:/bin "$scratch/.venv/bin/python" "$scratch/emitter.py" "$scratch/cases.json" > "$scratch/answers.bin"
        CB_YAML_RECORD="$scratch" cargo test "${suite[@]}" -- --nocapture
        out=crates/cbcli/tests/common/pyyaml
        mkdir -p "$out"
        cp "$scratch"/seed-*.txt "$out/"
        ;;
    replay)
        [[ ! -e .venv ]] || { echo "Run before environment setup." >&2; exit 1; }
        binary=$(cargo test "${suite[@]}" --no-run --message-format=json-render-diagnostics |
            jq -er 'select(.reason == "compiler-artifact" and .target.name == "pyyaml_emitter" and .profile.test) | .executable')
        mkdir "$scratch/empty"
        env -i PATH="$scratch/empty" "$binary" --nocapture
        ;;
    *) echo "usage: $0 record|replay" >&2; exit 2 ;;
esac
