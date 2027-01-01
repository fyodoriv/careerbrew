#!/usr/bin/env bash
# The one gate. Agents run it before they say a change is done.
#   scripts/check.sh        full gate: docs, lint, types, unit tests, e2e (the hosted checks run it for every pull request)
#   scripts/check.sh fast   skips e2e (each commit; keep it under 10 seconds)
# Each step's time goes to .metrics/events.jsonl; scripts/metrics.sh reports it.
#
# A cache-eligible step that passed can be skipped while its inputs are unchanged,
# except `leaks`, `merges`, format, lint, types, registry, unit, web-types, e2e and Rust checks, whose inputs are not fully keyed
# (hash of the content of tracked and untracked files, like the nx cache). A
# step's inputs are every file, or the git pathspecs `inputs_of` names for it,
# like an nx target's inputs; `scripts/check.sh inputs <step>...` prints them.
# A new commit also re-runs `secrets`.
# NO_CACHE=1 forces a full run (do it after a tool upgrade). CHECK_OFFLINE=1
# skips steps that need the network.
# The cache lives in .metrics/cache/<step>, one file per step, per checkout.
# rust-tooling: builds or checks Rust on purpose and ships nothing (xtask/tests/rust_layout.rs).
set -euo pipefail
if [[ "${1:-}" == --help ]]; then
  echo "Usage: scripts/check.sh [full|fast] or scripts/check.sh inputs [STEP ...]"
  exit 0
fi
script_dir="$(dirname "$0")"
if [[ "${1:-}" != inputs && -z "${HEAVY_RUN_HELD:-}" ]] && command -v heavy-run >/dev/null 2>&1; then
  # The full gate starts Playwright stories (the e2e step), so it queues as a browser run: browser
  # runs share one Mac-wide limit (heavy_run_browser_slots, dotfiles #887). A browser started inside
  # the slot does not count by itself, so the outer run carries the flag. The fast gate, or a part
  # without the e2e step (CHECK_STEPS), starts none. An older heavy-run does not know the flag.
  browser_flag=()
  if [[ "${1:-full}" != fast && ( -z "${CHECK_STEPS:-}" || " ${CHECK_STEPS//,/ } " == *" e2e "* ) ]]; then
    heavy_usage="$(heavy-run 2>&1 || true)"
    [[ "$heavy_usage" == *--browser* ]] && browser_flag=(--browser)
  fi
  exec heavy-run ${browser_flag[@]+"${browser_flag[@]}"} "$script_dir/${0##*/}" "$@"
fi
cd "$script_dir/.."
# A git hook exports GIT_DIR and friends; tests that run git would then write to this repo.
unset $(git rev-parse --local-env-vars)
mode="${1:-full}"

# Step inputs, like nx target inputs: the git pathspecs a step reads; no line
# means every file. Leave a path out of a step only when no code, test, or story
# the step runs reads it: xtask/tests/gate_inputs.rs greps them and fails
# otherwise, so a cache hit is never a false green.
NOT_READ=(':(exclude)TASKS.md' ':(exclude)RECURRING.md' ':(exclude)docs/learnings/')  # notes no step below reads
inputs_of() { # inputs_of <step>: print its pathspecs, one per line (none: every file)
  case "$1" in
    # Keep unit inputs complete. The Rust repository checks also scan all tracked text.
    format | lint | types | registry | public-cards | card-code | exercises | web-* | e2e) printf '%s\n' "${NOT_READ[@]}" ;;
  esac
}
if [ "$mode" = inputs ]; then
  shift
  for s in "$@"; do printf '%s\t%s\n' "$s" "$(inputs_of "$s" | paste -sd ' ' -)"; done
  exit 0
fi
mkdir -p .metrics/cache
# A fresh worktree has no web/node_modules, and the unit tests that list Playwright specs need it (issue #221).
if [ -f web/package.json ] && [ ! -d web/node_modules ]; then
  echo "check.sh: web/node_modules is missing -> fix: scripts/setup.sh (or: cd web && npm ci && npm run build)" >&2
  exit 1
fi

key=""
if [ "${NO_CACHE:-0}" != 1 ]; then
  # The key hashes file content only (scripts/input-key.sh), so it is the same in
  # fast and full mode and before and after `git add` or `git commit`: a later
  # run reuses a green gate on the same files. On any error the
  # key is empty: no cache.
  key="$(scripts/input-key.sh)" || key=""
fi

input_sets=() input_keys=()
step_key() { # step_key <name>: set k to one step's cache key, from its inputs (memoized per set)
  local spec i
  spec="$(inputs_of "$1")"; k="$key"
  [ -n "$key" ] && [ -n "$spec" ] || return 0
  for i in ${input_sets[@]+"${!input_sets[@]}"}; do
    [ "${input_sets[$i]}" = "$spec" ] && { k="${input_keys[$i]}"; return 0; }
  done
  # The pathspecs hold no spaces. On any error the key is empty: no cache.
  # shellcheck disable=SC2086
  k="$(scripts/input-key.sh $spec)" || k=""
  input_sets+=("$spec"); input_keys+=("$k")
}
# CHECK_STEPS="<step> ..." runs only the named steps: the hosted gate runs in
# parallel parts this way (docs/ci.md, "Parallel parts"). A name that never
# runs (a typo, or a step whose tool is missing) fails the gate.
# The filter is this run's only: a test that runs check.sh in a scratch repo
# must not inherit it (export -n keeps the value here, hides it from children).
steps_filter="${CHECK_STEPS:-}" only=" ${steps_filter//,/ } " seen=" "
export -n CHECK_STEPS RUST_TEST_GROUP NATIVE_SUITES NATIVE_SHARD
step() {
  # step <name> <command...>: run, time, and log one gate step; skip it on a cache hit.
  name="$1"; shift
  if [ -n "${CHECK_STEPS:-}" ]; then
    case "$only" in *" $name "*) seen="$seen$name " ;; *) return 0 ;; esac
  fi
  local k; step_key "$name"
  case "$name" in python-growth | crate-layers | handover-ledger | unit-test-map | release-additions | format | lint | types | registry | unit | exercises | web-types | e2e | merges | gate-tests | rust-fmt | rust-clippy | rust-test | rust-inventory) k="" ;; esac
  if [ -n "$k" ] && [ "$(cat ".metrics/cache/$name" 2>/dev/null)" = "$k" ]; then
    printf '{"ts":"%s","event":"check.step","name":"%s","seconds":0,"ok":true,"cached":true}\n' \
      "$(date -u +%Y-%m-%dT%H:%M:%SZ)" "$name" >> .metrics/events.jsonl
    echo "check.sh: $name cached (inputs unchanged)"
    return
  fi
  start=$(date +%s)
  if "$@"; then okv=true; else okv=false; fi
  secs=$(( $(date +%s) - start ))
  printf '{"ts":"%s","event":"check.step","name":"%s","seconds":%s,"ok":%s}\n' \
    "$(date -u +%Y-%m-%dT%H:%M:%SZ)" "$name" "$secs" "$okv" >> .metrics/events.jsonl
  [ "$okv" = true ] || { echo "check.sh: step '$name' failed" >&2; exit 1; }
  [ -z "$k" ] || echo "$k" > ".metrics/cache/$name"
}

step docs scripts/check-docs.sh
# No new Python features (issue #1392): early, so a refused pull request fails fast.
step python-growth cargo xtask python-growth
step handover-ledger cargo xtask handover-ledger
step unit-test-map cargo xtask check-unit-test-map
step release-additions cargo xtask check-release-additions
# rust-27b (#452): these five checks run their native ports in careerbrew-xtask (xtask/tests/fixtures/oracle holds
# the retired Python scripts' recorded outputs).
step activation-anchors cargo xtask check-activation-anchors
step learnings cargo xtask learnings-table --check
# Leak terms can change outside the tracked tree. Always scan the current terms.
content_key="$key"; key=""
step leaks scripts/leak-check.sh
key="$content_key"
step sources cargo xtask check-sources
step handbook cargo xtask handbook
step ai-coverage cargo xtask ai-coverage
step stories cargo xtask check-stories
# A lower crate layer never uses a higher one (#1166). It also prints the affected crates.
step crate-layers cargo xtask crate-layers
if command -v gitleaks >/dev/null 2>&1 && git rev-parse -q --verify HEAD >/dev/null; then
  # gitleaks reads commits, not files: key it by HEAD too, so every new commit is scanned.
  content_key="$key"; key="${key:+$key-$(git rev-parse HEAD)}"
  step secrets gitleaks git --no-banner --redact -l warn --log-opts=-20
  key="$content_key"
fi
# One task source: tasks are GitHub issues (Agentfile.yaml task_backend: github-issues), so a TASKS.md is a second queue.
no_task_file() {
  [ ! -e TASKS.md ] && return 0
  echo "TASKS.md found: tasks live in GitHub issues (label tasks.md). Move each task to an issue, then delete the file (AGENTS.md, Task Management)"
  return 1
}
step tasks no_task_file

# A row of a .csv table is one record. True when the branch already holds every
# row edit of the incoming side: then its whole table dropped nothing.
table_rows() { git show "$1:$2" | awk 'NR == 1 { $0 = tolower($0) } { print }'; }
table_has_edits() {
  local branch="$1" incoming="$2" file="$3" base rev added removed
  local -x LC_ALL=C
  case "$file" in *.csv) ;; *) return 1 ;; esac
  base="$(git merge-base "$branch" "$incoming")" || return 1
  for rev in "$base" "$incoming"; do
    git rev-parse --verify --quiet "$rev:$file" >/dev/null || return 1
  done
  added="$(comm -13 <(table_rows "$base" "$file" | sort) <(table_rows "$incoming" "$file" | sort))"
  removed="$(comm -23 <(table_rows "$base" "$file" | sort) <(table_rows "$incoming" "$file" | sort))"
  [ -n "$added$removed" ] || return 1
  # The branch holds at least as many copies of each added row as the incoming side.
  [ -z "$added" ] || [ -z "$(comm -23 <(table_rows "$incoming" "$file" | grep -Fxf <(printf '%s\n' "$added") | sort) <(table_rows "$branch" "$file" | sort))" ] || return 1
  [ -z "$(comm -12 <(printf '%s\n' "$removed") <(table_rows "$branch" "$file" | sort))" ]
}

# A whole-file conflict resolution (checkout --ours, or merge -s ours) drops incoming
# edits git could merge cleanly (#379). Replay each merge in origin/main..HEAD with
# -X ours (the branch wins conflicting hunks, clean incoming hunks stay) and refuse a
# file whose committed result is the branch's whole file while the replay kept an
# incoming edit. A hosted pull-request merge commit has origin/main as parent 1 and
# the branch as parent 2, so the parent on origin/main is the incoming side.
check_merges() {
  local main_ref=refs/remotes/origin/main
  git rev-parse --verify --quiet "$main_ref" >/dev/null || return 0
  git rev-parse --verify --quiet HEAD >/dev/null || return 0
  local merges merge p1 p2 extra branch incoming mt_out mt_rc replay file
  local bad=0
  merges="$(git rev-list --merges "$main_ref..HEAD")" || {
    echo "check.sh: cannot list merges against $main_ref" >&2
    return 1
  }
  while IFS= read -r merge; do
    [ -n "$merge" ] || continue
    p1=""; p2=""; extra=""
    read -r _ p1 p2 extra <<< "$(git rev-list --parents -n 1 "$merge")" || return 1
    # Octopus merges have no single two-parent replay.
    [ -n "$p1" ] && [ -n "$p2" ] && [ -z "$extra" ] || continue
    if git merge-base --is-ancestor "$p2" "$main_ref" && ! git merge-base --is-ancestor "$p1" "$main_ref"; then
      branch="$p1" incoming="$p2"
    elif git merge-base --is-ancestor "$p1" "$main_ref" && ! git merge-base --is-ancestor "$p2" "$main_ref"; then
      branch="$p2" incoming="$p1"
    else
      branch="$p1" incoming="$p2"
    fi
    # Unrelated histories have no merge base to replay from.
    git merge-base "$branch" "$incoming" >/dev/null || continue
    mt_rc=0
    mt_out="$(git merge-tree --write-tree -X ours "$branch" "$incoming")" || mt_rc=$?
    replay="${mt_out%%$'\n'*}"
    if [ "$mt_rc" -gt 1 ] || [ -z "$replay" ]; then
      echo "check.sh: cannot replay merge $merge (git merge-tree failed)" >&2
      return 1
    fi
    while IFS= read -r -d '' file; do
      # A file kept deleted on a modify/delete conflict exists in neither tree.
      git rev-parse --verify --quiet "$branch:$file" >/dev/null || continue
      if git diff --quiet --no-ext-diff "$branch" "$merge" -- "$file"; then
        table_has_edits "$branch" "$incoming" "$file" && continue
        printf 'check.sh: merge %s resolved %s as a whole file, dropping incoming edits git could merge cleanly\n' "${merge:0:12}" "$file" >&2
        bad=1
      fi
    done < <(git diff --name-only -z --no-ext-diff "$replay" "$merge")
  done <<< "$merges"
  [ "$bad" -eq 0 ] || return 1
  return 0
}
step merges check_merges

if [ -f package.json ]; then
  pm=npm; [ -f pnpm-lock.yaml ] && pm=pnpm
  step lint "$pm" run --if-present lint
  step types "$pm" run --if-present typecheck
  step unit "$pm" test
fi
if [ -f pyproject.toml ]; then
  step format uv run ruff format --check .
  step lint uv run ruff check .
  # The probe starts uv, so a filtered run without `types` skips it.
  if [[ -z "$steps_filter" || "$only" == *" types "* ]] && uv run --quiet pyright --version >/dev/null 2>&1; then step types uv run pyright; fi
fi
# #304 removed the Python code, and these three checked only it. The names stay
# because the workflows ask for them: a named step that does not run is refused.
# A half-done delete (no pyproject.toml, Python files left) fails these steps.
if [ ! -f pyproject.toml ] && [ -d crates/cbcli/registry ]; then
  if cargo xtask python-retired; then
    python_retired() { echo "retired: #304 removed the Python code"; }
  else
    python_retired() {
      echo "pyproject.toml is gone, but the Python code is not fully removed (xtask/src/project.rs)"
      return 1
    }
  fi
  step format python_retired
  step lint python_retired
  step types python_retired
fi
# These two read no Python, so they stay when pyproject.toml goes (#2462).
if [ -f crates/cbcli/Cargo.toml ] || [ -d crates/cbcli/registry ]; then
  # Check the committed registry against its routes without Python or a cache (rust-03).
  # xtask/tests/gen_registry.rs checks snapshot imports and rejected writes.
  registry_checks() {
    cargo xtask gen-registry --check || return 1
    # Catch stale day-run session instructions in the checks job (#882). The test
    # itself stops once #304 removed the Python file it compares with.
    cargo test --quiet --locked -p careerbrew-xtask --lib session_contract
  }
  step registry registry_checks
  step public-cards env -u CAREERBREW_PUBLIC_CARDS scripts/native.sh cards public-check
fi
if [ -f Cargo.toml ]; then
  step card-code cargo run --locked --quiet --bin check-card-code
  step exercises cargo run --locked --quiet --bin exercise-reference-runner -- --check
  # Python program still ships, goes with step 12. Keep one exact list for
  # the Python-enabled checks and the complementary xtask selection.
  package_tests=(
    browser_fixtures:server_is_ready_only_when_listening_even_if_web_build_is_missing
    browser_fixtures:occupied_port_never_announces_readiness
    gen_registry:the_policy_tables_keep_the_recorded_bytes
    repo_controls:feedback_destination_matches_the_live_package_and_author
    rust_layout:the_console_script_prints_its_checkout_from_another_directory
  )
  package_filter="" package_names=() package_skip=() package_bins=()
  for case_id in "${package_tests[@]}"; do
    suite=${case_id%%:*} test_name=${case_id#*:}
    package_filter+="${package_filter:+ or }(binary(=$suite) and test(=$test_name))"
    package_names+=("$test_name")
    package_skip+=(--skip "$test_name")
    case " ${package_bins[*]:-} " in *" $suite "*) ;; *) package_bins+=(--test "$suite") ;; esac
  done
  gate_tests() {
    cargo test --quiet --locked -p careerbrew-xtask --test gate_inputs --test gate_parts &&
      cargo test --locked -p careerbrew-xtask "${package_bins[@]}" -- --exact "${package_names[@]}"
  }
  if [ -f xtask/tests/gate_parts.rs ]; then
    step gate-tests gate_tests
  fi
  step rust-fmt cargo fmt --all --check
  step rust-clippy cargo clippy --all-targets -- -D warnings
  # Integration tests call binaries from sibling packages. Build those in each split checkout.
  rust_tests() {
    # Grouped CLI suites change process-wide environment variables.
    case "$1" in
      "" | new-user | workspace-rest | cli-nextest | cli-census | broken-inputs)
        cargo nextest --version >/dev/null 2>&1 || {
          echo 'Install nextest with cargo install --locked cargo-nextest --version 0.9.154' >&2
          return 1
        }
        ;;
    esac
    case "$1" in
      "")
        cargo build --workspace --bins &&
          cargo test --workspace --exclude careerbrew-cli &&
          cargo nextest run -p careerbrew-cli --no-fail-fast &&
          cargo test --doc -p careerbrew-cli
        ;;
      # Combine the two smaller groups to fit the five macOS runner slots.
      # Both run, so one Mac night lists every failure (#2004).
      xtask-new-user)
        local failed=0
        rust_tests xtask || failed=1
        rust_tests new-user || failed=1
        return "$failed"
        ;;
      xtask) cargo build --workspace --bins && cargo test -p careerbrew-xtask --no-fail-fast -- --exact "${package_skip[@]}" ;;
      # Linux only: nextest runs the test files side by side (#1240).
    xtask-nextest)
      local -a component_env=(env -u CB_COMPONENT_BINS)
      # Nested checkouts inherit the runner environment but own their builds.
      if [[ ${GITHUB_ACTIONS:-} == true && ${RUNNER_OS:-} == Linux && . -ef "$GITHUB_WORKSPACE" ]]; then
        component_env+=("CB_COMPONENT_BINS=$RUNNER_TEMP/component-bins")
        "${CARGO_TARGET_DIR:-target}/debug/careerbrew-xtask" gate-steps verify-components || return 1
      fi
      cargo build --locked --workspace --bins &&
        "${component_env[@]}" cargo nextest run -p careerbrew-xtask --no-fail-fast -E "not ($package_filter)" &&
        cargo test --doc -p careerbrew-xtask
      ;;
    cli-census)
      cargo nextest run -p careerbrew-cli --test python_need --no-tests=fail --success-output immediate -E 'test(=census_settings)'
      ;;
    cli-nextest)
        if [ -n "${NATIVE_SUITES:-}" ]; then
          # Short runs select whole standalone targets or anchored module names.
          scripts/native-suites.sh check "$NATIVE_SUITES" || return 1
          local suites suite tests=() rows target filter='' selected=' '
          read -r -a suites <<< "$NATIVE_SUITES"
          rows=$(scripts/native-suites.sh routes) || return 1
          for suite in "${suites[@]}"; do
            target=$(awk -v s="$suite" '$1 == s {print $2}' <<< "$rows")
            [[ -n $target ]] || return 1
            if [[ $selected != *" $target "* ]]; then
              tests+=(--test "$target")
              selected+="$target "
            fi
            if [[ $suite == "$target" ]]; then
              filter+="${filter:+ | }binary(=$target)"
            else
              filter+="${filter:+ | }(binary(=$target) and test(/^$suite::/))"
            fi
          done
          # A quick run also tests the library and the programs. The census has its own job.
          if [ "${NATIVE_QUICK:-}" = 1 ]; then
            tests+=(--lib --bins)
            filter="($filter | kind(lib) | kind(bin)) and not (binary(=python_need) and test(=census_settings))"
          fi
          [[ $filter != *'test('* ]] || tests+=(-E "$filter")
          cargo nextest run -p careerbrew-cli --no-fail-fast "${tests[@]}"
          return
        fi
        if [ -n "${NATIVE_SHARD:-}" ]; then
          # Select targets before compilation. Keep hash splitting for other shard counts.
          if ! [[ $NATIVE_SHARD =~ ^([1-9])/([1-9])$ ]] || ((BASH_REMATCH[1] > BASH_REMATCH[2])); then
            echo "check.sh: NATIVE_SHARD must be i/n with 1 <= i <= n <= 9, got '$NATIVE_SHARD'" >&2
            return 1
          fi
          local share="${BASH_REMATCH[1]}"
          if [[ $NATIVE_SHARD == */2 && -f crates/cbcli/Cargo.toml ]]; then
            local targets target tests=()
            targets=$(scripts/native-suites.sh share "$share") || return 1
            [[ -n $targets ]] || return 1
            for target in $targets; do tests+=(--test "$target"); done
            [[ $share != 1 ]] || tests+=(--lib --bins)
            if grep -qx python_need <<< "$targets"; then
              tests+=(-E 'not (binary(=python_need) and test(=census_settings))')
            fi
            cargo nextest run -p careerbrew-cli --no-fail-fast "${tests[@]}" || return 1
            [[ $share != 1 ]] || cargo test --doc -p careerbrew-cli
            return
          fi
          # The replay job of the same gate runs the suites with recorded answers. A suite with a
          # live comparison stays here too, because only a share has Python (docs/ci.md).
          local recorded suite replayed=''
          if [[ -f crates/cbcli/Cargo.toml ]]; then
            recorded=$(scripts/native-suites.sh routes | awk '$3 == "native-cli-replay" && !seen[$2]++ {print $2}') || return 1
          else
            recorded="$(scripts/native-suites.sh replay-only)" || return 1
          fi
          [ -n "$recorded" ] || { echo 'check.sh: the list of suites that only the replay job runs is empty' >&2; return 1; }
          for suite in $recorded; do replayed+="${replayed:+ | }binary(=$suite)"; done
          cargo nextest run -p careerbrew-cli --no-fail-fast --partition "hash:$NATIVE_SHARD" -E "not ($replayed) and not (binary(=python_need) and test(=census_settings))" || return 1
          [ "$share" != 1 ] || cargo test --doc -p careerbrew-cli
          return
        fi
        cargo nextest run -p careerbrew-cli --no-fail-fast &&
          cargo test --doc -p careerbrew-cli
        ;;
      broken-inputs)
        # Every share runs every command and takes its own damaged copies (#2073).
        if ! [[ ${NATIVE_SHARD:-} =~ ^([1-9])/([1-9])$ ]] || ((BASH_REMATCH[1] > BASH_REMATCH[2])); then
          echo "check.sh: NATIVE_SHARD must be i/n with 1 <= i <= n <= 9, got '${NATIVE_SHARD:-}'" >&2
          return 1
        fi
        BROKEN_INPUTS_SHARD="$NATIVE_SHARD" cargo nextest run -p careerbrew-cli --no-fail-fast --test broken_inputs --run-ignored all
        ;;
      workspace-libs)
        cargo build -p careerbrew-xtask --bins &&
          cargo build -p careerbrew-cli --bin careerbrew-native &&
          cargo test --workspace --exclude careerbrew-xtask --exclude careerbrew-cli --no-fail-fast
        ;;
      new-user | workspace-rest)
        local filter=(new_user) cli_filter='test(~new_user)'
        if [ "$1" = workspace-rest ]; then
          filter=(--skip "${filter[@]}")
          cli_filter="not $cli_filter"
        fi
        cargo build -p careerbrew-xtask --bins &&
          cargo build -p careerbrew-cli --bin careerbrew-native &&
          cargo test --workspace --exclude careerbrew-xtask --exclude careerbrew-cli --no-fail-fast -- "${filter[@]}" &&
          cargo nextest run -p careerbrew-cli --no-fail-fast -E "$cli_filter" &&
          cargo test --doc -p careerbrew-cli -- "${filter[@]}"
        ;;
      *) echo "Unknown RUST_TEST_GROUP" >&2; return 1 ;;
    esac
  }
  step rust-test rust_tests "${RUST_TEST_GROUP:-}"
  step rust-inventory cargo xtask migration inventory --check
  # The policy crate's library does no IO (rust-04d; docs/rust-migration.md, rust-04 "Ownership split").
  step rust-policy-io cargo xtask policy-no-io
fi

# On a loaded or paused Mac, vitest can end a run with `[vitest-worker]: Timeout calling "fetch"`: its main
# process answered a worker too late. That message names the runner's transport, not a test. Run the step once
# more only then. A real test failure fails the second run too, so the retry never hides one (#794).
web_unit() {
  local log code
  log="$(mktemp)"
  (cd web && npm run --silent test) 2>&1 | tee "$log"
  code="${PIPESTATUS[0]}"
  if [ "$code" -ne 0 ] && grep -q '\[vitest-worker\]: Timeout calling' "$log"; then
    echo "check.sh: vitest worker RPC timeout; running web-unit once more" >&2
    code=0
    (cd web && npm run --silent test) || code=$?
  fi
  rm -f "$log"
  return "$code"
}

if [ -f web/package.json ]; then
  step web-types bash -c "cd web && npm run --silent typecheck"
  step web-lint bash -c "cd web && npm run --silent lint"
  step web-unit web_unit
  step web-build bash -c "cd web && npm run --silent build >/dev/null"
fi
if [ "$mode" != fast ]; then step e2e scripts/e2e.sh; fi
if [ "${CHECK_EVALS:-0}" = 1 ]; then
  [ -x evals/run.sh ] || { echo "check.sh: CHECK_EVALS=1 but evals/run.sh is missing" >&2; exit 1; }
  step evals evals/run.sh
fi
if [ -n "${CHECK_STEPS:-}" ]; then
  missing=""
  for s in $only; do case "$seen" in *" $s "*) ;; *) missing="$missing $s" ;; esac; done
  [ -z "$missing" ] || { echo "check.sh: CHECK_STEPS names step(s) that did not run:$missing (a typo, or the step's tool is missing)" >&2; exit 1; }
  echo "check.sh: steps$(printf ' %s' $only) passed"
  exit 0
fi
echo "check.sh: $mode gate passed"
