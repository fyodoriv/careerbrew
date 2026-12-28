#!/usr/bin/env bash
# Docs drift check: fails when docs and code disagree.
# 1. Every docs/*.md file has a row in docs/README.md.
# 2. Every story test (tests/e2e/us-*) named in docs/user-stories.md exists, and each one is named there.
# 3. Each story test names its story id inside (tests/e2e/us-01-x.sh says US-01), so a renamed
#    or moved test cannot drift silently.
#    Helpers and fixtures in tests/e2e/ without the us- prefix are ignored.
# rust-tooling: runs the dev-only careerbrew-xtask binary only when it is newer than every file it is
# built from, and its old code otherwise (xtask/tests/native_dispatch.rs).
set -euo pipefail
cd "$(dirname "$0")/.."
# Native dispatch (rust-27b): run the built careerbrew-xtask when it is newer
# than every file it is built from and than this script; otherwise the shell
# code below runs. CAREERBREW_NATIVE_TOOLS=0 forces the shell code;
# CAREERBREW_XTASK_BIN names another binary (parity tests), which must pass
# the same check. Parity and selection: xtask/tests/native_dispatch.rs.
xtask_bin="${CAREERBREW_XTASK_BIN:-}"
if [ "${CAREERBREW_NATIVE_TOOLS:-1}" = 0 ]; then
  xtask_bin=""
elif [ -z "$xtask_bin" ] && [ -x target/debug/careerbrew-xtask ] && [ -f xtask/Cargo.toml ]; then
  xtask_bin="$PWD/target/debug/careerbrew-xtask"
fi
if [ -n "$xtask_bin" ]; then
  newer="not executable"
  if [ -x "$xtask_bin" ]; then
    newer="$(find xtask/src xtask/Cargo.toml Cargo.toml Cargo.lock rust-toolchain.toml crates/vault crates/setup crates/policy scripts/check-docs.sh -newer "$xtask_bin" 2>/dev/null | head -n 1)" || true
  fi
  [ -z "$newer" ] || xtask_bin=""
fi
if [ -n "$xtask_bin" ] && [ $# -eq 0 ]; then exec "$xtask_bin" check-docs --repo "$PWD"; fi

fail=0
for f in docs/*.md; do
  base="$(basename "$f")"
  [ "$base" = README.md ] && continue
  grep -q "($base)" docs/README.md || { echo "check-docs: $f has no row in docs/README.md"; fail=1; }
done

for t in $(grep -oE 'tests/e2e/us-[A-Za-z0-9_./-]*[A-Za-z0-9_]' docs/user-stories.md | sort -u); do
  [ -e "$t" ] || { echo "check-docs: docs/user-stories.md names missing test $t"; fail=1; }
done
shopt -s nullglob
for t in tests/e2e/us-*; do
  [ -f "$t" ] || continue
  grep -q "$t" docs/user-stories.md || { echo "check-docs: $t is not listed in docs/user-stories.md"; fail=1; }
  id="$(basename "$t" | sed -nE 's/^us-([0-9]+).*/US-\1/p')"
  [ -z "$id" ] || grep -q "$id" "$t" || { echo "check-docs: $t does not name its story $id"; fail=1; }
done

if [ -f AGENTS.md ] && [ "$(wc -c < AGENTS.md)" -ge 10000 ]; then
  echo "check-docs: AGENTS.md is 10000 bytes or more: move text into docs/ and leave one line with a link"
  fail=1
fi
[ "$fail" = 0 ] && echo "check-docs: docs match the code"
exit "$fail"
