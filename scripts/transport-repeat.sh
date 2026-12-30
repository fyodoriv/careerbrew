#!/bin/sh
# Temporary hosted proof for #3452. Stop at the first failing run.
set -eu
cargo test --locked -p careerbrew-day --bin pm-sent-coverage
i=1
while [ "$i" -le 200 ]; do
  cargo test --locked -q -p careerbrew-day --test pm_sent_coverage ||
    { echo "repeat $i of 200 FAILED" >&2; exit 1; }
  echo "repeat $i of 200 passed"
  i=$((i + 1))
done
