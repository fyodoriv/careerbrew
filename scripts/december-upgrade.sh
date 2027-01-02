#!/usr/bin/env bash
# rust-tooling: prove the installed release takes over from the December updater (#3240).
set -euo pipefail
[[ ${GITHUB_ACTIONS:-} == true && ${RUNNER_OS:-} == Linux ]] || { echo "Expected hosted Linux, got another environment" >&2; exit 2; }

fail() {
  printf 'December upgrade (%s): %s\n' "${scenario:-setup}" "$1" >&3
  exit 1
}

check() {
  local name=$1
  shift
  "$@" || fail "$name: expected exit 0, got $?"
}

expect() {
  [[ $2 == "$3" ]] && return 0
  local seen=$3
  if [[ $seen == */* || $seen == *$'\n'* ]]; then seen='<unexpected output>'; fi
  fail "$1: expected '$2', got '${seen:0:120}'"
}

check_version() {
  local label=$1 actual rc=0
  shift
  actual=$("$@" --version 2>/dev/null) || rc=$?
  if [[ $rc != 0 || $actual != "$expected" ]]; then
    if [[ $actual == */* || $actual == *$'\n'* ]]; then actual='<unexpected output>'; fi
    echo "December upgrade ($scenario): $label check failed: expected exit 0 '$expected', got $rc '${actual:0:120}'" >&3
    return 1
  fi
}

absent() {
  [[ ! -e $2 ]] || fail "$1: expected absent, got present"
}

matches() {
  local count
  count=$(grep -Fc -- "$2" "$3") || {
    [[ $? == 1 ]] || fail "$1: expected readable fixture, got read error"
    fail "$1: expected at least one matching line, got $count"
  }
}

# Only these two synthetic logs may be excerpted. Strip paths before truncating.
excerpt() {
  sed -E 's@/[^[:space:]]+@<path>@g' "$1" | tail -n 5 | cut -c1-240 >&3
}

# Keep diagnostics separate from fixture output, even when errexit stops a scenario.
exec 3>&2
# A matching version must never hide a failed launcher.
(
  scenario=exit-7
  expected=fixture-version
  bad_launcher() { echo fixture-version; return 7; }
  if check_version "planted version" bad_launcher; then
    fail "accepted matching text from a failed launcher"
  fi
  echo "GREEN (exit-7): rejected matching version from failed launcher" >&3
)
old=38daf0192ea9c92badce8c5c823f1fd853245f03
head=$(git rev-parse HEAD)
check "December ancestry" git merge-base --is-ancestor "$old" "$head"
scratch=$(mktemp -d "$RUNNER_TEMP/december.XXXXXXXX")
trap 'rm -rf "$scratch"' EXIT
remote="$scratch/remote.git"
git clone --quiet --bare --shared . "$remote"
bare() { git --git-dir="$remote" "$@"; }
bare symbolic-ref HEAD refs/heads/main

# A release for a computer without the pinned compiler. Only local files
# supply the checkout and binary, including the checksum the installer reads.
export CAREERBREW_TEST_RELEASE=1 CAREERBREW_RELEASE_URL="file://$scratch/releases"
export CAREERBREW_EVENTS=off CAREERBREW_LLM=off
# The rollback tag must serve the pinned tree, even when both versions print the same number.
pin=$(cat config/rollback-commit.txt)
local_tag=v9998.0.0
bare tag "$local_tag" "$pin"
git clone --quiet --shared --no-checkout "$remote" "$scratch/pinned"
git -C "$scratch/pinned" checkout --quiet --detach "$pin"
expect "rollback build commit" "$pin" "$(git -C "$scratch/pinned" rev-parse HEAD)"
# The two checkouts share crate names and versions. Keep the pinned libraries
# out of target/debug so the final rollback test links against the current tree.
cargo build --locked --manifest-path "$scratch/pinned/Cargo.toml" --target-dir "$PWD/target" \
  --config 'profile.december.inherits="dev"' --profile december \
  -p careerbrew-cli --bin careerbrew-native
mkdir -p "$scratch/releases/$local_tag"
pin_archive="$scratch/releases/$local_tag/careerbrew-x86_64-unknown-linux-gnu.tar.gz"
tar -czf "$pin_archive" -C target/december careerbrew-native
sha256sum "$pin_archive" > "$pin_archive.sha256"

export RUSTC=/nonexistent
tag=v9999.0.0
bare tag "$tag" "$head"
mkdir -p "$scratch/releases/$tag"
archive="$scratch/releases/$tag/careerbrew-x86_64-unknown-linux-gnu.tar.gz"
tar -czf "$archive" -C target/release careerbrew-native
sha256sum "$archive" > "$archive.sha256"
expected=$(target/release/careerbrew-native --version) || fail "release version: expected exit 0, got $?"

# Negative control: the same tree without the sync manifest.
tree=$(bare ls-tree "$head" | awk '$4 != "pyproject.toml"' | bare mktree)
control=$(bare -c user.name=Fixture -c user.email=test@example.com commit-tree "$tree" -p "$head" -m control)

# Run the published rollback block with the real worktree and its pinned installer.
rollback() (
  scenario=rollback
  rm "$CAREERBREW_BIN_DIR/uv"
  hash -r
  export CAREERBREW_HOME="$HOME/rollback records"
  awk '/^### Roll back to the previous release/ { section=1 }
       section && /^```bash$/ { block=1; next }
       block && /^```$/ { exit }
       block { print }' INSTALL.md >"$HOME/rollback.sh"
  check "published rollback block is nonempty" test -s "$HOME/rollback.sh"
  restored="$HOME/careerbrew-rollback"
  check "no prior download approval" test -z "$(git config --get careerbrew.allowDownload || true)"
  careerbrew machine set corporate
  check "encrypted corporate role" grep -qx CBV1 "$CAREERBREW_HOME/machine.yaml"
  # A stale environment must not override the encrypted corporate role.
  if CAREERBREW_MACHINE_ROLE=personal bash "$HOME/rollback.sh" >"$HOME/refusal" 2>&1; then fail "corporate refusal: expected nonzero exit, got 0"; fi
  matches "corporate refusal" 'corporate machine' "$HOME/refusal"
  expect "restored commit" "$pin" "$(git -C "$restored" rev-parse HEAD)"
  absent "unapproved rollback binary" "$restored/target/release/careerbrew-native"
  check_version "version after refusal" careerbrew

  careerbrew machine set personal --label rollback-fixture
  check "encrypted personal role" grep -qx CBV1 "$CAREERBREW_HOME/machine.yaml"
  if CAREERBREW_RELEASE_URL="file://$scratch/offline" bash "$HOME/rollback.sh" >"$HOME/offline.log" 2>&1; then fail "offline refusal: expected nonzero exit, got 0"; fi
  matches "offline advice" 'Reconnect' "$HOME/offline.log"
  check_version "version after offline rollback" careerbrew
  check "launcher still points to original checkout" test "$(careerbrew where)" = "$checkout"
  check "published rollback" bash "$HOME/rollback.sh"
  expect "restored release" "$local_tag" "$(cat "$restored/target/release/careerbrew-native.release")"
  check "download approval remains unset" test -z "$(git config --get careerbrew.allowDownload || true)"
  check "launcher points to rollback checkout" test "$(careerbrew where)" = "$restored"
  # An empty data folder also reports personal. The launcher must find the original record.
  env -u CAREERBREW_HOME careerbrew machine show | grep -Fx 'role: personal label: rollback-fixture' ||
    fail "restored personal role and label: expected exit 0, got $?"
  echo "GREEN: pinned rollback reads encrypted roles and respects download approval" >&3
)

upgrade() (
  target=$1
  scenario=$2
  trap 'fail "line $LINENO: expected exit 0, got $?"' ERR
  export HOME="$scratch/$scenario"
  export CAREERBREW_KEY_FILE="$HOME/fixture.key" CAREERBREW_ENCRYPT=on
  unset CAREERBREW_MACHINE_ROLE
  export CAREERBREW_HOME="$HOME/records" CAREERBREW_BIN_DIR="$HOME/.local/bin"
  if [[ $scenario == sealed ]]; then CAREERBREW_BIN_DIR="$HOME/command bin"; fi
  export PATH="$CAREERBREW_BIN_DIR:$PATH"
  mkdir -p "$HOME"
  bare update-ref refs/heads/main "$old"
  checkout="$HOME/checkout"
  if [[ $scenario == sealed ]]; then checkout="$HOME/checkout with spaces"; fi
  git clone --quiet --shared "$remote" "$checkout"
  cd "$checkout"
  expect "initial checkout" "$old" "$(git rev-parse HEAD)"
  check "December sync" uv sync --locked
  check "December launcher installation" bash scripts/install-launcher.sh
  launcher="$CAREERBREW_BIN_DIR/careerbrew"
  matches "initial uv launcher" 'exec uv run' "$launcher"
  check "old console executable" test -x .venv/bin/careerbrew
  if [[ $scenario == missing-agentbrew || $scenario == sync-only ]]; then
    if command -v agentbrew >/dev/null; then fail "expected agentbrew absent, got present"; fi
    mkdir -p "$HOME/.claude"
  elif [[ $scenario == sealed || $scenario == sealed-personal ]]; then
    careerbrew machine set personal
    check "sealed personal role" grep -qx CBV1 "$CAREERBREW_HOME/machine.yaml"
    printf '#!/bin/sh\ntouch "$HOME/download-attempt"\nexit 1\n' > "$CAREERBREW_BIN_DIR/curl"
    chmod +x "$CAREERBREW_BIN_DIR/curl"
  elif [[ $scenario == interrupted ]]; then
    # Interrupt publication after checksum verification and before the binary rename.
    cat > "$CAREERBREW_BIN_DIR/mv" <<'SH'
#!/bin/sh
if [ "${3:-}" = target/release/careerbrew-native ]; then exit 130; fi
exec /bin/mv "$@"
SH
    chmod +x "$CAREERBREW_BIN_DIR/mv"
  fi
  bare update-ref refs/heads/main "$target"
  status=0
  careerbrew day start --update-only >"$HOME/old.log" 2>&1 || status=$?
  echo "December updater exit $status" >&3
  expect "fast-forward commit" "$target" "$(git rev-parse HEAD)"
  if [[ $target == "$control" || $scenario == missing-agentbrew || $scenario == sync-only ]]; then
    [[ $status != 0 ]] || fail "old updater: expected nonzero exit, got 0"
    if [[ $target == "$control" ]]; then
      absent "control manifest" pyproject.toml
      matches "dependency sync failure" 'dependencies: failed' "$HOME/old.log"
    else
      matches "agentbrew repair advice" 'agent commands: install agentbrew' "$HOME/old.log"
      check "console before dependency sync" test -x .venv/bin/careerbrew
    fi
    # Missing agentbrew stops the updater before its first repair. In a
    # separate checkout, run only that repair to plant the recursion case.
    if [[ $scenario == sync-only ]]; then
      check "dependency sync without launcher replacement" uv sync
      absent "console after dependency sync" .venv/bin/careerbrew
    fi
    matches "uv launcher after failed upgrade" 'exec uv run' "$launcher"
    absent "native binary before repair" target/release/careerbrew-native
    # The old console takes precedence over the installed launcher on PATH.
    rc=0
    timeout 60 "$launcher" --version >"$HOME/version.log" 2>&1 || rc=$?
    if [[ $rc == 0 || $rc == 124 ]]; then
      excerpt "$HOME/version.log"
      fail "old launcher: expected nonzero exit other than 124, got $rc"
    fi
    if [[ $scenario != sync-only ]]; then
      check "stranded console executable" test -x .venv/bin/careerbrew
      matches "stranded console import" 'from careerbrew.cli import main' .venv/bin/careerbrew
      expect "stranded console exit" 1 "$rc"
      if ! grep -Fq "ModuleNotFoundError: No module named 'careerbrew.cli'" "$HOME/version.log"; then
        excerpt "$HOME/version.log"
        fail "missing careerbrew.cli: expected at least one matching line, got 0"
      fi
    elif ! grep -Fq 'recursively invoked' "$HOME/version.log"; then
      excerpt "$HOME/version.log"
      fail "uv recursion: expected at least one matching line, got 0 (exit $rc)"
    fi
    # Run the repair exactly as published.
    awk '/^## Update from a version before 2027/ { section=1 }
         section && /^scripts\/native-program.sh$/ { print; getline; print; exit }' INSTALL.md >"$HOME/repair.sh"
    expect "published repair line count" 2 "$(wc -l <"$HOME/repair.sh")"
    bash -e "$HOME/repair.sh" >"$HOME/repair.log" 2>&1 || {
      rc=$?
      excerpt "$HOME/repair.log"
      fail "published repair: expected exit 0, got $rc"
    }
    exec 2>&3
    check "repaired launcher mode=native" grep -qx 'mode=native' "$launcher"
    check_version "repaired launcher version" timeout 60 "$launcher"
    echo "GREEN ($scenario): recovered the December launcher" >&3
    exit 0
  fi
  # Late imports in the retired process can fail after a successful install.
  # Prove both subsequent calls independently, with uv unavailable.
  absent "old console after sync" .venv/bin/careerbrew
  printf '#!/bin/sh\ntouch "$HOME/uv-attempt"\nexit 127\n' > "$CAREERBREW_BIN_DIR/uv"
  chmod +x "$CAREERBREW_BIN_DIR/uv"
  hash -r
  if [[ $scenario == sealed-personal ]]; then
    absent "unapproved download" "$HOME/download-attempt"
    absent "unapproved binary" target/release/careerbrew-native
    rm "$CAREERBREW_BIN_DIR/curl"
    awk '/^## Update from a version before 2027/ { section=1; next }
         /^## / { section=0 }
         section && /^scripts\/install\.sh --role personal$/ { print }' INSTALL.md >"$HOME/personal.sh"
    expect "personal repair line count" 1 "$(wc -l <"$HOME/personal.sh")"
    check "personal repair" bash "$HOME/personal.sh"
    check "personal repair leaves approval unset" test -z "$(git config --get careerbrew.allowDownload || true)"
    careerbrew machine show | grep -q '^role: personal' || fail "personal role: expected exit 0, got $?"
  elif [[ $scenario == sealed ]]; then
    # A relative data root belongs to the caller, outside the checkout.
    retry=0
    (cd "$HOME" && CAREERBREW_HOME=records careerbrew --version) >"$HOME/retry.log" 2>&1 || retry=$?
    expect "sealed retry exit" 3 "$retry"
    matches "download approval advice" 'careerbrew.allowDownload true' "$HOME/retry.log"
    check "printed retry command" grep -Fx "CAREERBREW_HOME='$HOME/records' '$launcher' --version" "$HOME/retry.log" > "$HOME/retry.sh"
    matches "local build advice" 'run scripts/build-native.sh from the checkout.' "$HOME/retry.log"
    absent "download before approval" "$HOME/download-attempt"
    absent "binary before approval" target/release/careerbrew-native
    rm "$CAREERBREW_BIN_DIR/curl"
    # Run the exact approval and retry lines from outside the checkout.
    check "printed approval command" grep '^git -C ' "$HOME/retry.log" > "$HOME/approve.sh"
    check "printed reinstall command" grep '^CAREERBREW_HOME=.*native-program.sh$' "$HOME/retry.log" > "$HOME/reinstall.sh"
    (cd "$scratch" && check "approve download" bash "$HOME/approve.sh" && check "reinstall" bash "$HOME/reinstall.sh")
    expect "download approval" true "$(git config --get careerbrew.allowDownload)"
    check "installed executable" test -x target/release/careerbrew-native
    # The printed launcher command carries its own data path and needs no PATH entry.
    (cd "$scratch" && unset CAREERBREW_HOME CAREERBREW_BIN_DIR && PATH="${PATH#*:}" check "printed retry" bash "$HOME/retry.sh") > "$HOME/recovered"
    expect "recovered version" "$expected" "$(cat "$HOME/recovered")"
  elif [[ $scenario == interrupted ]]; then
    expect "interrupted release" unfinished "$(cat target/release/careerbrew-native.release)"
    absent "interrupted binary" target/release/careerbrew-native
    retry=0
    careerbrew --version >"$HOME/retry.log" 2>&1 || retry=$?
    expect "interrupted retry exit" 130 "$retry"
    rm "$CAREERBREW_BIN_DIR/mv"
  fi
  check_version "installed version" careerbrew
  check "installed launcher mode=native" grep -qx 'mode=native' "$launcher"
  expect "installed release" "$tag" "$(cat target/release/careerbrew-native.release)"
  check "native daily update" careerbrew day start --update-only
  absent "uv invocation" "$HOME/uv-attempt"
  echo "GREEN ($scenario): native version and daily update succeeded" >&3
  if [[ $scenario == normal ]]; then rollback; fi
)

run_scenario() {
  echo "December scenario: $2" >&3
  upgrade "$@" >"$scratch/$2.log" 2>&1
}
run_scenario "$control" control
run_scenario "$head" normal
run_scenario "$head" sealed
run_scenario "$head" sealed-personal
run_scenario "$head" interrupted
run_scenario "$head" missing-agentbrew
run_scenario "$head" sync-only

# Reuse the quick test's inputs with a fresh clone and the real download path.
unset RUSTC
CAREERBREW_DECEMBER_REMOTE="$remote" cargo test --locked -p careerbrew-cli --test cli_1_02 \
  ready_program::rollback_protects_saved_checks_verifies_backups_and_accepts_old_proof_ids \
  -- --exact | tee "$scratch/rollback-test.log"
matches "rollback test result" 'test result: ok. 1 passed' "$scratch/rollback-test.log"
echo "GREEN: rollback to $pin checks local approval, verifies a backup and retires an old proof ID"
