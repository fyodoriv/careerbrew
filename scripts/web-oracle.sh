#!/usr/bin/env bash
# rust-tooling: build the web case driver and its native CLI sibling.
set -euo pipefail
pin=177914bad8c32cd79dd2a278636e46964082ba41
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
record=xtask/tests/fixtures/oracle/web.json
case ${1:-} in
    record)
        git archive "$pin" -- . ':!private/**' ':!data/**' ':!**/private/**' ':!**/data/**' | tar -x -C "$scratch"
        # New routes supply their own cases, and the driver that sets them up,
        # against the frozen handler.
        cp tests/fixtures/web/rust25-cases.json "$scratch/tests/fixtures/web/"
        cp tests/oracles/rust25.py "$scratch/tests/oracles/"
        printf '%s\n' "$pin" > "$scratch/revision"
        uv sync --locked --no-dev --quiet --directory "$scratch"
        ;;
    replay)
        [[ ! -e .venv ]] || { echo "Replay before environment setup." >&2; exit 1; }
        ;;
    *) echo "usage: $0 record|replay" >&2; exit 2 ;;
esac
cargo build --locked -p careerbrew-web -p careerbrew-cli --bin web-component --bin careerbrew-native
binary=$(cargo test --locked --no-run -p careerbrew-xtask --test rust25 --message-format=json-render-diagnostics |
    jq -er 'select(.reason == "compiler-artifact" and .target.name == "rust25" and .profile.test) | .executable')
bins="${CARGO_TARGET_DIR:-$PWD/target}/debug"
if [[ $1 == record ]]; then
    CB_WEB_REFERENCE="$scratch" CB_WEB_BINS="$bins" "$binary" web_answers::
    jq -e '.cases | type == "object" and length > 0' "$scratch/answers.json" >/dev/null
    cp "$scratch/answers.json" "$record"
else
    mkdir "$scratch/tools"
    zones=(UTC Asia/Tokyo)
    if [[ -n ${TZ:-} ]]; then zones=("$TZ"); fi
    for zone in "${zones[@]}"; do
        echo "web replay TZ=$zone"
        env -i HOME="$scratch" PATH="$scratch/tools" TZ="$zone" CB_WEB_BINS="$bins" "$binary" web_answers:: | tee "$scratch/output"
        for test in action_dispatch_matches_responses_and_event_order changes_track_a_write_but_not_a_second_read; do
            grep -Fxq "test web_answers::$test ... ok" "$scratch/output"
        done
    done
fi
