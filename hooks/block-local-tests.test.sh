#!/bin/bash
# Test fixture for hooks/block-local-tests.sh. Run: bash hooks/block-local-tests.test.sh
set -uo pipefail
SCRIPT="$(cd "$(dirname "$0")" && pwd)/block-local-tests.sh"
FAIL=0
TMP="$(mktemp -d "${TMPDIR:-/tmp}/block-local-tests.XXXXXX")"
trap 'rm -rf "$TMP"' EXIT
# Fake careerbrew checkouts (one for each marker) and two plain folders.
CHECKOUT="$TMP/careerbrew"
OTHER="$TMP/other"
LOOKALIKE="$TMP/lookalike"
NATIVE="$TMP/native"
UNNAMED="$TMP/unnamed"
mkdir -p "$CHECKOUT/scripts" "$CHECKOUT/web" "$OTHER" "$LOOKALIKE/scripts" \
  "$NATIVE/scripts" "$UNNAMED/scripts" "$UNNAMED/hooks"
# A checkout without pyproject.toml, and one that lost both names.
printf '[workspace]\n\n[workspace.metadata.careerbrew]\nname = "careerbrew"\n' > "$NATIVE/Cargo.toml"
: > "$NATIVE/scripts/check.sh"
: > "$UNNAMED/scripts/check.sh"
: > "$UNNAMED/hooks/block-local-tests.sh"
printf '[project]\nname = "careerbrew"\n' > "$CHECKOUT/pyproject.toml"
: > "$CHECKOUT/scripts/check.sh"
printf '[project]\nname = "other"\n' > "$LOOKALIKE/pyproject.toml"
# The name outside the metadata table does not count.
printf '[package]\nname = "careerbrew"\n' > "$LOOKALIKE/Cargo.toml"
: > "$LOOKALIKE/scripts/check.sh"
unset CAREERBREW_ALLOW_LOCAL_TESTS

check() { # expected-exit command [cwd] [env assignment]
  local input got
  input=$(jq -nc --arg c "$2" --arg d "${3:-$CHECKOUT}" '{hook_event_name:"PreToolUse",tool_name:"Bash",tool_input:{command:$c},cwd:$d}')
  # A file, not a pipe: a hook that allows without reading would break a pipe (exit 141).
  printf '%s\n' "$input" > "$TMP/input.json"
  if [ -n "${4:-}" ]; then
    env "$4" bash "$SCRIPT" < "$TMP/input.json" >/dev/null 2>&1; got=$?
  else
    bash "$SCRIPT" < "$TMP/input.json" >/dev/null 2>&1; got=$?
  fi
  if [ "$got" != "$1" ]; then echo "FAIL: expected $1, got $got: $2 (cwd ${3:-checkout})"; FAIL=1; fi
}

# Direct test runs are blocked in a checkout.
for c in "pytest" "pytest tests/unit/test_x.py -q" "uv run pytest -q" "uv run --locked pytest tests" \
         "python -m pytest" "python3 -m pytest -x" ".venv/bin/pytest" "uv run python -m pytest" \
         "cargo test" "cargo nextest run" "cargo +1.100.0 test -p xtask" "cargo --locked test" \
         "scripts/check.sh" "scripts/check.sh fast" "bash scripts/check.sh fast" "./scripts/check.sh" \
         "NO_CACHE=1 scripts/check.sh" "CHECK_STEPS=e2e E2E_SHARD=1/2 scripts/check.sh" \
         "scripts/e2e.sh" "scripts/batch-gate.sh 1 2" "tests/e2e/us-01-setup.sh" "bash tests/e2e/us-40-x.sh" \
         "evals/run.sh" "EVALS_LLM=1 evals/run.sh" "uv run python scripts/tests_affected.py --run" \
         "heavy-run uv run pytest -q -n 8 tests/unit" "heavy-run --exclusive scripts/check.sh" \
         "cd web && npm test" "cd web && npm run test" "npm run visual" "npm run visual:update" \
         "npx vitest run" "npx playwright test" "uv run ruff check . && uv run pytest" "pytest | tail -5"; do
  check 2 "$c"
done

# Launchers: xargs, find -exec, npx, npm exec, pnpm dlx, yarn, bunx, uvx, bash -c, eval.
for c in "ls tests | xargs pytest" "xargs -n1 -I{} uv run pytest {}" "find tests -name 'test_*.py' -exec pytest {} +" \
         "find tests -execdir cargo test \\;" "npm exec vitest" "npm exec -- vitest run" "npx -p @playwright/test playwright test" \
         "npm exec -c 'vitest run'" "pnpm dlx vitest run" "yarn vitest" "yarn test" "pnpm visual" "bunx vitest" \
         "bun test" "uvx pytest" "uvx --from pytest pytest" "npx tsx --test x.ts" "node --test x.mjs" \
         "bash -c 'uv run pytest'" "sh -c \"scripts/check.sh fast\"" "eval pytest" "eval 'cargo test'" \
         "echo \$(pytest -q)"; do
  check 2 "$c"
done

# Review findings (PR #108): quoted command words.
for c in '"pytest"' "'pytest'" '"cargo" test' "'npm' test" '"uv" run pytest' 'python -m "pytest"' \
         'npm run "test"' 'py"test"'; do
  check 2 "$c"
done

# Review findings: text piped or fed into a shell, and nested bash -c.
for c in "echo pytest | bash" "printf 'pytest' | sh" 'bash <<< "pytest"' $'bash <<EOT\npytest\nEOT' \
         $'cat <<EOT | bash\nscripts/check.sh fast\nEOT' "bash -c 'bash -c \"pytest\"'"; do
  check 2 "$c"
done

# Review findings: wrappers by full path, and wrapper flags that take a value.
for c in "/usr/bin/env pytest" "/usr/bin/time pytest" "env -u FOO pytest" "env -C /tmp pytest" \
         'env -S "pytest -q"' "sudo -u root pytest" "builtin command pytest" "stdbuf -oL pytest" \
         "setsid pytest" "arch -arm64 pytest" "script -q /dev/null pytest" "parallel pytest ::: a b" \
         "watch -n 5 pytest" "uv tool run pytest" "pipx run pytest" "uv run --with-requirements r.txt pytest" \
         "rustup run stable cargo test" "coverage run -m pytest" "python -mpytest" \
         'python -c "import pytest; pytest.main()"'; do
  check 2 "$c"
done

# Review findings: more test runners.
for c in "npm t" "bun run test" "yarn workspace web test" "npx jest" "deno test" "cargo xtask test"; do
  check 2 "$c"
done

# Review findings: absolute and ~ paths into a checkout, from a session folder outside it.
HOME_CB="$TMP/home"; mkdir -p "$HOME_CB/apps"; ln -s "$CHECKOUT" "$HOME_CB/apps/careerbrew"
for c in "bash ~/apps/careerbrew/scripts/check.sh" "$CHECKOUT/.venv/bin/pytest" "pytest $CHECKOUT/tests" \
         "uv run --project $CHECKOUT pytest" "make -C ~/apps/careerbrew test"; do
  check 2 "$c" "$OTHER" "HOME=$HOME_CB"
done

# Review findings: a syntax check is not a test run.
check 0 "bash -n scripts/check.sh"

# A command that names the checkout folder is blocked from any session folder.
check 2 "cd $CHECKOUT && uv run pytest" "$OTHER"
check 2 "cargo test --manifest-path $CHECKOUT/Cargo.toml" "$OTHER"
# Both native entry points must keep execution behind the test gate.
check 2 "target/debug/tests-affected --run"
check 2 "cargo run -p careerbrew-xtask --bin tests-affected -- main --run"
check 2 "uv run cargo r --bin=tests-affected -- --run"
check 0 "cargo run -p careerbrew-xtask --bin tests-affected -- main"
check 0 "target/debug/tests-affected main"

# A subfolder of the checkout counts too.
check 2 "npm test" "$CHECKOUT/web"

# Allowed: lint, format, typecheck, build, read-only commands, one hook's own fixture.
for c in "uv run ruff check --fix ." "uv run ruff format ." "uv run pyright" "npm run typecheck" "npm run lint" \
         "npm run build" "cargo build" "cargo clippy" "cargo fmt --check" "rg pytest tests" "cat tests/unit/test_x.py" \
         "git commit -m 'run pytest'" "echo 'cargo test' | xargs echo" "vitest --version" "npx vitest list" \
         "scripts/check.sh inputs unit" "scripts/doctor.sh" "uv run python scripts/tests_affected.py" \
         "bash hooks/block-local-tests.test.sh" "gh pr checks 1 --watch" "uv run careerbrew actions --json" \
         "uv sync" "ls tests/e2e"; do
  check 0 "$c"
done

# The step recorder and replay run cargo test (#1469).
for c in "scripts/step-oracle.sh record step_one_reader" "heavy-run scripts/step-oracle.sh record" \
         "bash scripts/step-oracle.sh replay" "./scripts/step-oracle.sh hosted" \
         "STEP_SUITES=step_demo scripts/step-oracle.sh hosted"; do
  check 2 "$c"
done
for c in "bash -n scripts/step-oracle.sh" "scripts/step-oracle.sh" "cat scripts/step-oracle.sh" \
         "gh workflow run ci.yml --ref x -f part=record-steps -f suites=step_one_reader"; do
  check 0 "$c"
done
check 0 "scripts/step-oracle.sh record step_one_reader" "$CHECKOUT" "CAREERBREW_ALLOW_LOCAL_TESTS=1"

# Allowed: test runs outside a careerbrew checkout, or in a look-alike repo.
check 0 "uv run pytest" "$OTHER"
check 0 "scripts/check.sh" "$LOOKALIKE"

# Opt-out from the hook's own environment.
check 2 "cargo test" "$NATIVE"
check 2 "cargo test" "$UNNAMED"
check 0 "cargo test" "$LOOKALIKE"
# A checkout that lost both names still says why it blocks.
msg=$(printf '%s' '{"tool_input":{"command":"cargo test"}}' \
  | (cd "$UNNAMED" && bash "$SCRIPT" 2>&1 >/dev/null))
case "$msg" in *"no manifest names careerbrew"*) ;; *) echo "FAIL: no note for a lost name"; FAIL=1 ;; esac

check 0 "uv run pytest" "$CHECKOUT" "CAREERBREW_ALLOW_LOCAL_TESTS=1"
# Setting it in the command text does not opt out.
check 2 "CAREERBREW_ALLOW_LOCAL_TESTS=1 uv run pytest"
check 2 "export CAREERBREW_ALLOW_LOCAL_TESTS=1; pytest"
check 2 "env CAREERBREW_ALLOW_LOCAL_TESTS=1 scripts/check.sh fast"
# Setting it is refused in each usual form, also before a command that runs no test (#1353).
for c in "CAREERBREW_ALLOW_LOCAL_TESTS=1 git status" "export CAREERBREW_ALLOW_LOCAL_TESTS=1" \
         "export CAREERBREW_ALLOW_LOCAL_TESTS=\"1\" && ls" "env CAREERBREW_ALLOW_LOCAL_TESTS=1 ls" \
         "heavy-run env FOO=2 CAREERBREW_ALLOW_LOCAL_TESTS=1 ls" "declare -x CAREERBREW_ALLOW_LOCAL_TESTS=1" \
         "FOO=1 CAREERBREW_ALLOW_LOCAL_TESTS=1 true" "bash -c 'CAREERBREW_ALLOW_LOCAL_TESTS=1 ls'" \
         "cd web; export A=1 CAREERBREW_ALLOW_LOCAL_TESTS=yes" \
         "export \"CAREERBREW_ALLOW_LOCAL_TESTS=1\"" "env \"CAREERBREW_ALLOW_LOCAL_TESTS=1\" true" \
         "env 'CAREERBREW_ALLOW_LOCAL_TESTS=a b' true"; do
  check 2 "$c"
done
# Text that only names it still passes, as does a folder outside a checkout.
for c in "rg CAREERBREW_ALLOW_LOCAL_TESTS docs" "rg CAREERBREW_ALLOW_LOCAL_TESTS=1 docs" \
         "git log --grep CAREERBREW_ALLOW_LOCAL_TESTS=1" "echo export CAREERBREW_ALLOW_LOCAL_TESTS=1" \
         "git commit -m \"docs: export CAREERBREW_ALLOW_LOCAL_TESTS=1 is for the owner\"" \
         "git commit -m \"CAREERBREW_ALLOW_LOCAL_TESTS=1\"" "git commit -m \"CAREERBREW_ALLOW_LOCAL_TESTS=1 is for the owner\"" "printenv CAREERBREW_ALLOW_LOCAL_TESTS" \
         $'cat > note.md <<EOT\nexport CAREERBREW_ALLOW_LOCAL_TESTS=1\nEOT'; do
  check 0 "$c"
done
check 0 "export CAREERBREW_ALLOW_LOCAL_TESTS=1" "$OTHER"
msg=$(printf '%s' '{"tool_input":{"command":"export CAREERBREW_ALLOW_LOCAL_TESTS=1"}}' \
  | (cd "$CHECKOUT" && bash "$SCRIPT" 2>&1 >/dev/null))
case "$msg" in *"only the owner may set"*) ;; *) echo "FAIL: the refusal does not say why"; FAIL=1 ;; esac

# The block message names hosted CI, gh pr checks and the opt-out.
msg=$(printf '%s' '{"tool_input":{"command":"pytest"}}' \
  | (cd "$CHECKOUT" && bash "$SCRIPT" 2>&1 >/dev/null))
case "$msg" in *"uv run ruff"*|*"uv run pyright"*) echo "FAIL: recommends retired Python tools"; FAIL=1 ;; esac
for want in "hosted CI" "gh pr checks <pr>" "CAREERBREW_ALLOW_LOCAL_TESTS=1" \
            "cargo fmt --all --check" "cd web && npm run typecheck"; do
  case "$msg" in *"$want"*) ;; *) echo "FAIL: block message lacks: $want"; FAIL=1 ;; esac
done

[ "$FAIL" = 0 ] && echo "block-local-tests: all passed"
exit $FAIL
