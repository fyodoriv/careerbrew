#!/usr/bin/env bash
# rust-tooling: build only the two xtask controls below.
# Record the synthetic vector protocol or replay both suites before setup.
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
[[ $# == 0 ]] || { echo "usage: $0 [record-vectors]" >&2; exit 2; }
[[ ! -e .venv ]] || { echo "Replay needs a checkout without .venv." >&2; exit 1; }
ln -s "$(command -v git)" "$tools/git"
ln -s "$(command -v dirname)" "$tools/dirname"
for suite in repository_checks vecdriver; do
    binary=$(cargo test --locked --no-run -p careerbrew-xtask --test "$suite" --message-format=json |
        jq -er --arg name "$suite" 'select(.reason == "compiler-artifact" and .target.name == $name and .profile.test) | .executable')
    for zone in UTC Asia/Tokyo; do
        env -i PATH="$tools" HOME="$tools" TZ="$zone" "$binary"
    done
done
