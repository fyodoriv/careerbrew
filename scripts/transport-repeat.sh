#!/bin/sh
# TEMPORARY on this branch: repeats the three repaired tests. Reverted before review.
# rust-tooling: builds and repeats tests on purpose and ships nothing.
set -u
cargo test --locked -p careerbrew-cli --test step_rust28g --no-run || exit 1
cargo test --locked -p careerbrew-xtask --test terminal_install --no-run || exit 1
cargo test --locked -p careerbrew-exercises --test references --no-run || exit 1
cargo build --locked --bin exercise-reference-runner || exit 1
echo "== control without the fix (expected to fail)"
GIT_CONFIG_COUNT=0 cargo test --locked -q -p careerbrew-cli --test step_rust28g -- temporary_copy a_test_repository 2>&1 | grep -E 'maintenance|test result|copies failed' | head -8
failed=0
repeat() {
  name="$1"; times="$2"; shift 2; i=1; bad=0; start="$(date +%s)"
  while [ "$i" -le "$times" ]; do
    "$@" >repeat.log 2>&1 || { bad=$((bad + 1)); grep -E 'panicked|misses|copies failed|WouldBlock' repeat.log | head -5; }
    i=$((i + 1))
  done
  echo "REPEAT $name: $bad of $times failed, $(($(date +%s) - start)) s"
  [ "$bad" -eq 0 ] || failed=1
}
repeat git-copy 10 cargo test --locked -q -p careerbrew-cli --test step_rust28g -- temporary_copy a_test_repository
repeat terminal 100 cargo test --locked -q -p careerbrew-xtask --test terminal_install
repeat references 20 cargo test --locked -q -p careerbrew-exercises --test references
repeat exercises-gate 20 cargo run --locked -q --bin exercise-reference-runner -- --check
exit "$failed"
