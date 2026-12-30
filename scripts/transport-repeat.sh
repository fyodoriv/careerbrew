#!/bin/sh
# Runs the transport tests 50 times and stops at the first failure (issue #1458).
# A repeat over 60 seconds fails too. CI runs this; see docs/ci.md.
# rust-tooling: builds and repeats the transport tests on purpose and ships nothing.
set -eu
cargo test --locked -p careerbrew-sources --lib transport --no-run
i=1
while [ "$i" -le 50 ]; do
  start="$(date +%s)"
  cargo test --locked -q -p careerbrew-sources --lib transport ||
    { echo "repeat $i of 50 FAILED" >&2; exit 1; }
  took=$(($(date +%s) - start))
  echo "repeat $i of 50 passed in ${took}s"
  [ "$took" -le 60 ] || { echo "repeat $i took over 60 seconds" >&2; exit 1; }
  i=$((i + 1))
done
