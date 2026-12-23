#!/usr/bin/env bash
# rust-tooling: build the policy candidate and the three xtask controls below.
# Record synthetic or policy vectors, or replay all suites before setup.
set -euo pipefail
tools=$(mktemp -d)
trap 'rm -rf "$tools"' EXIT
if [[ ${1:-} == record-vectors ]]; then
    pin=7e9be41b3942082a019d9fbef33e2a15538b1c45
    dir=xtask/tests/fixtures/vecdriver
    for fixture in generator driver; do
        git show "$pin:$dir/$fixture.py" > "$tools/$fixture.py"
    done
    python=$(uv python find 3.12 --system)
    "$python" -I "$tools/generator.py" "$tools/generator.json"
    "$python" -I "$tools/driver.py" unicode-version > "$tools/unicode-version"
    for set in fold split; do
        "$python" -I "$tools/driver.py" "$set" "$tools/generator.json" > "$tools/$set"
    done
    digest=$(shasum -a 256 "$tools/generator.json" | cut -d' ' -f1)
    jq -n --arg revision "$pin" --arg start "$digest" \
        --rawfile version "$tools/unicode-version" --rawfile fold "$tools/fold" --rawfile split "$tools/split" \
        '{revision: $revision, start: $start, "unicode-version": $version, fold: $fold, split: $split}' > "$tools/driver.json"
    cp "$tools/generator.json" "$tools/driver.json" "$dir/"
    exit
fi
if [[ ${1:-} == record-policy ]]; then
    pin=06dc61a5dc3d78192816f67ba9b383264dddf118
    git archive "$pin" -- pyproject.toml uv.lock README.md LICENSE src/careerbrew \
        tests/oracles/rust04.py tests/oracles/rust04_vectors.py \
        ':!**/private/**' ':!**/data/**' | tar -x -C "$tools"
    uv sync --directory "$tools" --locked --no-dev --python 3.12 --quiet
    python="$tools/.venv/bin/python"
    oracle="$tools/tests/oracles/rust04.py"
    vectors="$tools/vectors.json"
    "$python" -I "$tools/tests/oracles/rust04_vectors.py" "$vectors"
    "$python" -I "$oracle" unicode-version > "$tools/version"
    jq -r '.sets | keys[]' "$vectors" > "$tools/sets"
    while read -r name; do
        "$python" -I "$oracle" "$name" "$vectors" > "$tools/answer"
        jq -n --arg name "$name" --rawfile output "$tools/answer" '{($name): $output}'
    done < "$tools/sets" > "$tools/answers"
    digest=$(shasum -a 256 "$vectors" | cut -d' ' -f1)
    # The original generator builds these synthetic probes at runtime.
    # Keep them out of the tree and sign the complete, unmodified bytes.
    "$python" -I - "$vectors" > "$tools/template" <<'PY'
import json, sys
from pathlib import Path
vectors = json.loads(Path(sys.argv[1]).read_bytes())
for case in vectors["sets"]["public-scrub"]:
    if case["id"] in {"scrub-token", "scrub-long-token", "scrub-ipv4", "scrub-ipv6", "scrub-phone"}:
        case["text"] = "<" + case["id"] + ">"
json.dump(vectors, sys.stdout, sort_keys=True)
PY
    # Match the five registered inputs in baseline::step("rust-04").
    for name in tests/oracles/rust04{,_vectors}.py src/careerbrew/{privacy,approvals,work/access}.py; do
        sum=$(shasum -a 256 "$tools/$name" | cut -d' ' -f1)
        jq -n --arg name "$name" --arg sum "$sum" '{sha256: $sum, path: $name}'
    done | jq -s . > "$tools/sources"
    jq -s --arg revision "$pin" --arg start "$digest" --rawfile generator "$tools/template" \
        --slurpfile sources "$tools/sources" --rawfile version "$tools/version" \
        '{revision: $revision, start: $start, generator: $generator, version: $version, sources: $sources[0], answers: add}' \
        "$tools/answers" > "$tools/policy.json"
    cp "$tools/policy.json" xtask/tests/fixtures/vecdriver/
    exit
fi
[[ $# == 0 ]] || { echo "usage: $0 [record-vectors|record-policy]" >&2; exit 2; }
[[ ! -e .venv ]] || { echo "Replay needs a checkout without .venv." >&2; exit 1; }
ln -s "$(command -v git)" "$tools/git"
ln -s "$(command -v dirname)" "$tools/dirname"
cargo build --locked -p careerbrew-policy --bin policy-vectors
for suite in repository_checks vecdriver rust04_verify; do
    binary=$(cargo test --locked --no-run -p careerbrew-xtask --test "$suite" --message-format=json-render-diagnostics |
        jq -er --arg name "$suite" 'select(.reason == "compiler-artifact" and .target.name == $name and .profile.test) | .executable')
    for zone in UTC Asia/Tokyo; do
        env -i PATH="$tools" HOME="$tools" TZ="$zone" "$binary"
    done
done
