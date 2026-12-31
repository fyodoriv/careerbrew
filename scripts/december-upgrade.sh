#!/usr/bin/env bash
# rust-tooling: prove the installed release takes over from the December updater (#3240).
set -euo pipefail
[[ ${GITHUB_ACTIONS:-} == true && ${RUNNER_OS:-} == Linux ]] || exit 2
old=38daf0192ea9c92badce8c5c823f1fd853245f03
head=$(git rev-parse HEAD)
git merge-base --is-ancestor "$old" "$head"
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
test "$(git -C "$scratch/pinned" rev-parse HEAD)" = "$pin"
cargo build --locked --manifest-path "$scratch/pinned/Cargo.toml" --target-dir "$PWD/target" \
  -p careerbrew-cli --bin careerbrew-native
mkdir -p "$scratch/releases/$local_tag"
pin_archive="$scratch/releases/$local_tag/careerbrew-x86_64-unknown-linux-gnu.tar.gz"
tar -czf "$pin_archive" -C target/debug careerbrew-native
sha256sum "$pin_archive" > "$pin_archive.sha256"

export RUSTC=/nonexistent
tag=v9999.0.0
bare tag "$tag" "$head"
mkdir -p "$scratch/releases/$tag"
archive="$scratch/releases/$tag/careerbrew-x86_64-unknown-linux-gnu.tar.gz"
tar -czf "$archive" -C target/release careerbrew-native
sha256sum "$archive" > "$archive.sha256"
expected=$(target/release/careerbrew-native --version)

# Negative control: the same tree without the sync manifest.
tree=$(bare ls-tree "$head" | awk '$4 != "pyproject.toml"' | bare mktree)
control=$(bare -c user.name=Fixture -c user.email=test@example.com commit-tree "$tree" -p "$head" -m control)

# Run the published rollback block with the real worktree and its pinned installer.
rollback() (
  rm "$CAREERBREW_BIN_DIR/uv"
  hash -r
  export CAREERBREW_HOME="$HOME/rollback records"
  awk '/^### Roll back to the previous release/ { section=1 }
       section && /^```bash$/ { block=1; next }
       block && /^```$/ { exit }
       block { print }' INSTALL.md >"$HOME/rollback.sh"
  test -s "$HOME/rollback.sh"
  restored="$HOME/careerbrew-rollback"
  test -z "$(git config --get careerbrew.allowDownload || true)"
  careerbrew machine set corporate
  grep -qx CBV1 "$CAREERBREW_HOME/machine.yaml"
  # A stale environment must not override the encrypted corporate role.
  if CAREERBREW_MACHINE_ROLE=personal bash "$HOME/rollback.sh" >"$HOME/refusal" 2>&1; then exit 1; fi
  grep -q 'corporate machine' "$HOME/refusal"
  test "$(git -C "$restored" rev-parse HEAD)" = "$pin"
  test ! -e "$restored/target/release/careerbrew-native"
  test "$(careerbrew --version)" = "$expected"

  careerbrew machine set personal --label rollback-fixture
  grep -qx CBV1 "$CAREERBREW_HOME/machine.yaml"
  if CAREERBREW_RELEASE_URL="file://$scratch/offline" bash "$HOME/rollback.sh" >"$HOME/offline.log" 2>&1; then exit 1; fi
  grep -q 'Reconnect' "$HOME/offline.log"
  test "$(careerbrew --version)" = "$expected"
  test "$(careerbrew where)" = "$checkout"
  bash "$HOME/rollback.sh"
  test "$(cat "$restored/target/release/careerbrew-native.release")" = "$local_tag"
  test -z "$(git config --get careerbrew.allowDownload || true)"
  test "$(careerbrew where)" = "$restored"
  # An empty data folder also reports personal. The launcher must find the original record.
  env -u CAREERBREW_HOME careerbrew machine show | grep -Fx 'role: personal label: rollback-fixture'
  echo "GREEN: pinned rollback reads encrypted roles and respects download approval"
)

upgrade() (
  target=$1
  scenario=$2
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
  test "$(git rev-parse HEAD)" = "$old"
  uv sync --locked
  bash scripts/install-launcher.sh
  launcher="$CAREERBREW_BIN_DIR/careerbrew"
  grep -q 'exec uv run' "$launcher"
  test -x .venv/bin/careerbrew
  if [[ $scenario == missing-agentbrew ]]; then
    if command -v agentbrew >/dev/null; then echo "Expected a runner without agentbrew"; exit 1; fi
    mkdir -p "$HOME/.claude"
  elif [[ $scenario == sealed || $scenario == sealed-personal ]]; then
    careerbrew machine set personal
    grep -qx CBV1 "$CAREERBREW_HOME/machine.yaml"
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
  echo "December updater exit $status"
  if [[ $(git rev-parse HEAD) != "$target" ]]; then
    echo "December checkout did not fast-forward" >&2
    exit 1
  fi
  if [[ $target == "$control" || $scenario == missing-agentbrew ]]; then
    test "$status" != 0
    if [[ $scenario == missing-agentbrew ]]; then
      grep -Fq 'agent commands: install agentbrew' "$HOME/old.log"
    fi
    grep -q 'exec uv run' "$launcher"
    test ! -e target/release/careerbrew-native
    # With the installed launcher on PATH, uv resolves the launcher again.
    rc=0
    timeout 60 "$launcher" --version >"$HOME/version.log" 2>&1 || rc=$?
    test "$rc" != 0 && test "$rc" != 124 || exit 1
    grep -Fq 'recursively invoked' "$HOME/version.log"
    # Run the repair exactly as published.
    awk '/^## Update from a version before 2027/ { section=1 }
         section && /^scripts\/native-program.sh$/ { print; getline; print; exit }' INSTALL.md >"$HOME/repair.sh"
    bash -e "$HOME/repair.sh"
    grep -qx 'mode=native' "$launcher"
    if ! actual=$(timeout 60 "$launcher" --version) || [[ $actual != "$expected" ]]; then
      echo "December upgrade ($scenario): repaired launcher version check failed" >&2
      exit 1
    fi
    echo "GREEN ($scenario): recovered the December launcher"
    exit 0
  fi
  # Late imports in the retired process can fail after a successful install.
  # Prove both subsequent calls independently, with uv unavailable.
  test ! -e .venv/bin/careerbrew || { echo "sync left the old console installed"; exit 1; }
  printf '#!/bin/sh\ntouch "$HOME/uv-attempt"\nexit 127\n' > "$CAREERBREW_BIN_DIR/uv"
  chmod +x "$CAREERBREW_BIN_DIR/uv"
  hash -r
  if [[ $scenario == sealed-personal ]]; then
    test ! -e "$HOME/download-attempt"
    test ! -e target/release/careerbrew-native
    rm "$CAREERBREW_BIN_DIR/curl"
    awk '/^## Update from a version before 2027/ { section=1; next }
         /^## / { section=0 }
         section && /^scripts\/install\.sh --role personal$/ { print }' INSTALL.md >"$HOME/personal.sh"
    test "$(wc -l <"$HOME/personal.sh")" -eq 1
    bash "$HOME/personal.sh"
    test -z "$(git config --get careerbrew.allowDownload || true)"
    careerbrew machine show | grep -q '^role: personal'
  elif [[ $scenario == sealed ]]; then
    # A relative data root belongs to the caller, outside the checkout.
    retry=0
    (cd "$HOME" && CAREERBREW_HOME=records careerbrew --version) >"$HOME/retry.log" 2>&1 || retry=$?
    test "$retry" = 3
    grep -q 'careerbrew.allowDownload true' "$HOME/retry.log"
    grep -Fx "CAREERBREW_HOME='$HOME/records' '$launcher' --version" "$HOME/retry.log" > "$HOME/retry.sh"
    grep -Fq "then run '$checkout/scripts/build-native.sh'" "$HOME/retry.log"
    test ! -e "$HOME/download-attempt"
    test ! -e target/release/careerbrew-native
    rm "$CAREERBREW_BIN_DIR/curl"
    # Run the exact approval and retry lines from outside the checkout.
    grep '^git -C ' "$HOME/retry.log" > "$HOME/approve.sh"
    grep '^CAREERBREW_HOME=.*native-program.sh$' "$HOME/retry.log" > "$HOME/reinstall.sh"
    (cd "$scratch" && bash "$HOME/approve.sh" && bash "$HOME/reinstall.sh")
    test "$(git config --get careerbrew.allowDownload)" = true
    test -x target/release/careerbrew-native
    # The printed launcher command carries its own data path and needs no PATH entry.
    (cd "$scratch" && unset CAREERBREW_HOME CAREERBREW_BIN_DIR && PATH="${PATH#*:}" bash "$HOME/retry.sh") > "$HOME/recovered"
    test "$(cat "$HOME/recovered")" = "$expected"
  elif [[ $scenario == interrupted ]]; then
    test "$(cat target/release/careerbrew-native.release)" = unfinished
    test ! -e target/release/careerbrew-native
    retry=0
    careerbrew --version >"$HOME/retry.log" 2>&1 || retry=$?
    test "$retry" = 130
    rm "$CAREERBREW_BIN_DIR/mv"
  fi
  test "$(careerbrew --version)" = "$expected"
  grep -qx 'mode=native' "$launcher" || { echo "native launcher missing"; exit 1; }
  test "$(cat target/release/careerbrew-native.release)" = "$tag"
  careerbrew day start --update-only
  test ! -e "$HOME/uv-attempt"
  echo "GREEN ($scenario): native version and daily update succeeded"
  if [[ $scenario == normal ]]; then rollback; fi
)
upgrade "$control" control
upgrade "$head" normal
upgrade "$head" sealed
upgrade "$head" sealed-personal
upgrade "$head" interrupted
upgrade "$head" missing-agentbrew

# Reuse the quick test's inputs with a fresh clone and the real download path.
unset RUSTC
CAREERBREW_DECEMBER_REMOTE="$remote" cargo test --locked -p careerbrew-cli --test cli_1_02 \
  ready_program::rollback_protects_saved_checks_verifies_backups_and_accepts_old_proof_ids \
  -- --exact | tee "$scratch/rollback-test.log"
grep -Fq 'test result: ok. 1 passed' "$scratch/rollback-test.log"
echo "GREEN: rollback to $pin checks local approval, verifies a backup and retires an old proof ID"
