#!/usr/bin/env bash
# Health check. One line per check: "ok", or "FAIL" plus the exact fix.
# Exit 0 only when every check passes. Content-free: never prints user data.
# rust-tooling: builds or checks Rust on purpose and ships nothing (xtask/tests/rust_layout.rs).
set -uo pipefail
cd "$(dirname "$0")/.." || exit 1

fails=0
ok() { echo "ok    $1"; }
fail() { echo "FAIL  $1 -> fix: $2"; fails=$((fails + 1)); }
need() { if command -v "$1" >/dev/null 2>&1; then ok "$1 installed"; else fail "$1 missing" "$2"; fi; }

native=target/release/careerbrew-native
downloaded=0
if [ -x "$native" ] && [ -f "$native.release" ]; then downloaded=1; fi

# An old Python environment blocks nothing once the program answers, unless Python mode was chosen (#3062).
old_env() { # <what> <fix>
  if [ ! -x "$native" ] || grep -qsx 'mode=python' "$(command -v careerbrew 2>/dev/null)"; then
    fail "$1" "$2"
  elif [ -n "$(find src/careerbrew -name '*.py' 2>/dev/null)" ]; then
    # The day watcher still runs its turns with .venv/bin/python in such a checkout.
    echo "note  $1: the program answers without it, but the day watcher can still need it -> fix: $2"
  else
    echo "note  $1: the program does not use it, so the .venv folder can go"
  fi
}

need git "install git"
if command -v gh >/dev/null 2>&1; then ok "gh installed"; else echo "note  optional GitHub Sponsors measure needs GitHub CLI (gh)"; fi
# The pinned career-ops release's Node range, as `ops status` checks it (crates/cbcli/src/steps/rust19ops.rs).
node_requirement="Node 22.13+ on 22.x, or 23.4+"
node_ok=0
if [[ "$(node --version 2>/dev/null)" =~ ^v?([0-9]+)\.([0-9]+)\.[0-9]+$ ]]; then
  major=$((10#${BASH_REMATCH[1]})) minor=$((10#${BASH_REMATCH[2]}))
  if ((major == 22 && minor >= 13 || major == 23 && minor >= 4 || major > 23)); then node_ok=1; fi
fi
if [ "$node_ok" = 1 ]; then ok "$node_requirement installed"
else fail "Node missing or unsupported" "install $node_requirement (brew install node)"; fi
[ -f web/dist/index.html ] && ok "web app built" || fail "web app not built" "cd web && npm ci && npm run build"
if [ -d web/node_modules ]; then
  [ -f web/node_modules/remark-parse/package.json ] && [ -f web/node_modules/unified/package.json ] && ok "PM copy Markdown parser installed" || fail "PM copy Markdown parser missing" "cd web && npm ci"
fi
# The browser suite's comfort budget (web/e2e/comfort.spec.ts) needs axe-core. A note, not a failure: the app runs without it.
if [ -d web/node_modules/@axe-core/playwright ]; then ok "browser test deps installed (axe-core)"; else echo "note  browser test deps missing -> fix: cd web && npm ci (npx playwright test needs them)"; fi
# Optional artifact source-preflight tooling.
if [ "${CAREERBREW_CHECK_ARTIFACT_PREFLIGHT:-0}" = 1 ]; then
  # The native checker (rust-27b, #452) reads the manifests without importing a parser.
  if command -v cargo >/dev/null 2>&1; then
    cargo run --quiet --locked --offline -p careerbrew-xtask --bin check-artifact-preflight || fails=$((fails + 1))
  else
    fail "artifact preflight metadata checker unavailable" "install Rust with scripts/setup.sh (developer tooling only)"
  fi
fi
# End optional artifact source-preflight tooling.
if [ "${1:-}" = --contributor ]; then
  need gitleaks "brew install gitleaks"
  [ -d .metrics ] && ok ".metrics/ exists" || fail ".metrics/ missing" "mkdir -p .metrics"
fi
if command -v jq >/dev/null 2>&1; then ok "jq installed"; else echo "note  jq missing: scripts/batch-gate.sh needs it (fix: brew install jq)"; fi
if command -v lsof >/dev/null 2>&1; then ok "lsof installed (careerbrew open finds a careerbrew server on its port that nothing tracks)"; else ok "lsof missing: careerbrew open cannot stop an untracked careerbrew server on its port (optional: install lsof)"; fi
[ -f package.json ] && need node "mise use node@lts"
[ -f pnpm-lock.yaml ] && need pnpm "corepack enable"
# This doctor invocation owns the readiness decision.
rust_ready=0
if [ -f Cargo.toml ]; then
  source scripts/rust-readiness.sh
  if [ "$downloaded" = 1 ] && ! rust_readiness >/dev/null 2>&1; then
    echo "note  Rust not installed: the program is downloaded (scripts/native-program.sh)"
  elif rust_readiness; then rust_ready=1; else fails=$((fails + 1)); fi
fi

# Begin Cargo probe.
# This script invocation owns one private directory. Each probe opens a fresh file.
doctor_dir=
doctor_storage_pending=1
run_doctor() {
  local line lock='' package=0 offline=0 linker=0 stopped=0 file='' mask
  local compiler='^error\[(E[0123456789]{4})\]:'
  if [ "$doctor_storage_pending" = 1 ]; then
    doctor_storage_pending=0
    trap 'if [ -n "$doctor_dir" ] && [ ! -L "$doctor_dir" ]; then
      rm -f -- "$doctor_dir/offline-doctor" "$doctor_dir/deployment-doctor" 2>/dev/null
      rmdir -- "$doctor_dir" 2>/dev/null
    fi' EXIT
    trap 'exit 129' HUP
    trap 'exit 130' INT
    trap 'exit 143' TERM
    doctor_dir=$(mktemp -d "${TMPDIR:-/tmp}/doctor.XXXXXXXX" 2>/dev/null) || doctor_dir=
  fi
  # Keep fd 3 on /dev/null if opening fails. Silence Bash's own redirection errors too.
  {
    if [ -n "$doctor_dir" ] && [ ! -L "$doctor_dir" ] && [ ! -L "$doctor_dir/$1" ]; then
      mask=$(umask)
      umask 077
      if exec 3>"$doctor_dir/$1"; then file="$doctor_dir/$1"; fi
      umask "$mask"
    fi
    out=$(RUSTUP_AUTO_INSTALL=0 "$RUST_READY_BIN/cargo" run --quiet --locked --offline -p careerbrew-xtask --bin "$@" 2>&3 3>&-)
    code=$?
  } 2>/dev/null 3>/dev/null
  reason="unknown failure"
  fix="cargo run --locked --offline -p careerbrew-xtask --bin $1"
  if [ "$1" = deployment-doctor ]; then
    fix="$fix -- check ~/.config/agentbrew/state.yaml ~/.config/agentbrew/manifest.json ."
  fi
  if [ "$code" = 0 ] || [ -z "$file" ]; then return 0; fi

  # Only the first exact rustc code can leave stderr. Cargo and panics both use 101.
  while IFS= read -r line || [ -n "$line" ]; do
    if [[ "$line" =~ $compiler ]]; then
      reason="Rust error ${BASH_REMATCH[1]}"
      return
    fi
    case "$line" in
      "error: cannot create the lock file "*) lock=missing ;;
      "error: cannot update the lock file "*|"error: the lock file "*" needs to be updated"*) lock=stale ;;
      "error: failed to download "*|"error: no matching package named "*) package=1 ;;
      *"--offline was specified"*|*"offline mode ("*"--offline"*) offline=1 ;;
      "error: linker "*" not found"*) linker=1 ;;
      "thread 'main' "*"panicked at "*|"error: process didn't exit successfully: "*"-doctor"*) stopped=1 ;;
    esac
  done 2>/dev/null < "$file"
  if [ "$lock" = missing ]; then reason="lock file missing"; fix="cargo generate-lockfile --offline"
  elif [ "$lock" = stale ]; then reason="lock file out of date"; fix="cargo check --offline"
  elif [ "$package" = 1 ] && [ "$offline" = 1 ]; then reason="package missing locally"; fix="cargo fetch --locked"
  elif [ "$linker" = 1 ]; then reason="linker missing"; fix="install the system linker"
  elif [ "$stopped" = 1 ]; then reason="program stopped after build"; fix="RUST_BACKTRACE=1 $fix"
  fi
}
# End Cargo probe.

# Direct native dependencies are checked offline by offline-doctor. Cargo compiles it on the first run.
if [ -f Cargo.toml ] && [ "$rust_ready" = 1 ]; then
  # offline-doctor repeats the toolchain line this run already printed; only its dependency lines count.
  PATH="$RUST_READY_BIN:$PATH" run_doctor offline-doctor
  lines="$(grep -E '^(ok|FAIL) ' <<< "$out" | grep -vE '^ok +Rust ')"
  if [ "$code" -le 1 ] && [ -n "$lines" ] && { [ "$code" = 0 ] || grep -q '^FAIL ' <<< "$lines"; }; then
    while IFS= read -r line; do
      case "$line" in
        FAIL*) line="${line#FAIL  }"; fail "${line%% -> fix: *}" "${line#* -> fix: }" ;;
        *) echo "$line" ;;
      esac
    done <<< "$lines"
  else
    fail "native dependency check crashed (exit $code): $reason" "$fix"
  fi
fi

if [ -x "$native" ] && [ -f Cargo.toml ] && [ -f scripts/build-native.sh ]; then
  if bash scripts/build-native.sh --check; then ok "native program built and as new as the source"
  elif [ "${SETUP_SKIP_DEPS:-0}" = 1 ] || [ "${SETUP_SKIP_RELEASE:-0}" = 1 ]; then echo "note  native program not built (setup skipped the build)"
  else fail "native program missing or older than the source" "scripts/native-program.sh"; fi
fi

if [ -f .env.example ]; then
  for key in $(grep -E '^[A-Z][A-Z0-9_]*=.*# required' .env.example | cut -d= -f1); do
    if grep -qE "^$key=.+" .env 2>/dev/null || [ -n "${!key:-}" ]; then ok "env $key set"
    else fail "env $key empty" "set it in .env (see .env.example)"; fi
  done
fi
# Commands and skills call `careerbrew` and read `$(careerbrew where)` (issue #304). A note in a linked worktree.
if command -v careerbrew >/dev/null 2>&1 && root="$(careerbrew where 2>/dev/null)" && [ -d "$root/skills" ]; then
  # The launcher answers "where" itself. Only --version starts the program.
  if [ ! -x "$native" ] && { [ "${SETUP_SKIP_RELEASE:-0}" = 1 ] || [ "${SETUP_SKIP_DEPS:-0}" = 1 ]; }; then
    echo "note  careerbrew command on PATH ($root); setup skipped the build"
  elif careerbrew --version </dev/null >/dev/null 2>&1; then
    ok "careerbrew command on PATH ($root)"
  else
    fail "the installed careerbrew command cannot start" "scripts/install-launcher.sh --native"
  fi
elif [ -f .git ]; then echo "note  careerbrew command missing (fine in a linked worktree; the main checkout installs it)"
else fail "careerbrew command missing (commands and skills need it)" "scripts/install-launcher.sh, and add ~/.local/bin to PATH"; fi
[ -d private ] && ok "private/ exists (ignored by git)" || fail "private/ missing" "scripts/install.sh"
[ -f config/models.yaml ] && ok "config/models.yaml present" || fail "config/models.yaml missing" "restore it from git"
if [ -f .venv/bin/careerbrew ]; then
  shebang="$(head -1 .venv/bin/careerbrew | sed 's/^#!//')"
  # Compare physical paths: /var and /private/var (or any symlinked folder) are the same place.
  bin_dir="$(cd "$(dirname "$shebang")" 2>/dev/null && pwd -P || true)"
  if [ "$bin_dir" = "$(cd .venv/bin && pwd -P)" ]; then ok "venv scripts point at this repo"; else old_env "venv scripts point at another folder ($shebang): the repo moved" "uv sync --reinstall"; fi
fi
if [ -x .venv/bin/python ]; then
  hw="$(if [ "$(sysctl -n hw.optional.arm64 2>/dev/null)" = 1 ]; then echo arm64; else uname -m; fi)"
  # Inspect a legacy executable without running code from a moved environment.
  arch="$(file -Lb .venv/bin/python 2>/dev/null)"
  case "$hw:$arch" in
    arm64:*arm64*|aarch64:*aarch64*|x86_64:*x86-64*|x86_64:*x86_64*) ok "venv architecture $hw matches hardware" ;;
    *) old_env "venv is ${arch##* } on $hw hardware" "use scripts/native-program.sh and scripts/install-launcher.sh --native" ;;
  esac
fi
# The personal facts come from the built program, never from uv.
cb() { CAREERBREW_NATIVE_REPO="$PWD" "$native" "$@"; }
role=""
if [ ! -x "$native" ]; then
  # The hosted quick job deliberately omits the release. Keep independent checks running.
  if [ "${SETUP_SKIP_RELEASE:-0}" = 1 ] || [ "${SETUP_SKIP_DEPS:-0}" = 1 ]; then
    echo "note  native checks skipped by setup. Run scripts/native-program.sh for a full check."
  else
    fail "native program missing" "scripts/native-program.sh"
  fi
elif shown="$(cb machine show 2>/dev/null)"; then
  role="$(sed -nE 's/^role: *([a-z]+).*/\1/p' <<< "$shown")"  # machine.yaml is encrypted at rest
  ok "machine role: ${role:-personal (default)}"
else
  echo "note  machine role unknown: no native program answers -> fix: scripts/native-program.sh"
fi
if [ "$role" = personal ]; then
  if command -v pdftotext >/dev/null 2>&1; then ok "pdftotext installed"
  else echo "note  pdftotext missing for PDF intake -> fix: brew install poppler"; fi
  # Status 1 reports unmet prerequisites and still supplies the three flags.
  status="$(cb ops status --json 2>/dev/null)"
  code=$?
  summary=""
  for flag in installed head_matches node_ok; do
    value="$(grep -oE "\"$flag\": *(true|false)" <<< "$status" | grep -oE '(true|false)$' | sed -n 1p)"
    [ "$code" -le 1 ] && [ -n "$value" ] || { summary=""; break; }
    summary="${summary:+$summary }$flag=$value"
  done
  case "$summary" in
    "") echo "note  career-ops status unavailable -> fix: run careerbrew ops status --json" ;;
    *false*) echo "note  career-ops $summary -> fix: check Node above and run careerbrew ops install" ;;
    *) ok "career-ops $summary" ;;
  esac
fi
key="${CAREERBREW_KEY_FILE:-$HOME/.config/careerbrew/backup.key}"
if [ -f "$key" ]; then
  [ "$(stat -c %a "$key" 2>/dev/null || stat -f %Lp "$key")" = 600 ] && ok "backup key is mode 600" || fail "backup key permissions too open" "chmod 600 $key"
else
  ok "vault key not created yet (created when the vault first needs it)"
fi
# Which notifier shows pop-ups (issue #74). Optional: every notification is also in the web app.
pop=""
[ ! -x "$native" ] || pop="$(cb notify status 2>/dev/null | sed -n 's/^pop-ups: //p')"
ok "notifications: ${pop:-unknown (run: careerbrew notify status)}"
if curl -s -m 2 http://localhost:11434/api/tags >/dev/null 2>&1; then ok "local model (ollama) reachable"; else ok "local model not running: LLM steps use deterministic fallbacks (optional: ollama serve)"; fi
# A deployed /careerbrew-* command older than its source makes an agent follow old steps (task checkup-command-drift).
# Empty homes have no deployment to inspect. Keep fresh, offline setup free of builds.
agent_dir="$HOME/.config/agentbrew"
if [ ! -e "$agent_dir/manifest.json" ] && [ ! -e "$agent_dir/state.yaml" ] && [ ! -d "$HOME/.claude" ] && [ ! -d "$HOME/.codex" ]; then
  ok "deployed commands not checked: no agentbrew manifest (agentbrew sync deploys them)"
  for binary in claude codex; do
    if type -P "$binary" >/dev/null; then
      ok "$binary CLI installed; auth not checked (agent not configured)"
    else
      ok "$binary CLI not installed (optional; agent not configured)"
    fi
  done
elif [ "$rust_ready" = 0 ] && [ "$downloaded" = 1 ]; then
  echo "note  deployed commands not checked: the check needs Rust"
elif [ "$rust_ready" = 1 ]; then
  run_doctor deployment-doctor -- check "$agent_dir/state.yaml" "$agent_dir/manifest.json" .
  if [ "$code" -le 1 ] && grep -qE '^(ok|FAIL) ' <<< "$out" && ! grep -qvE '^(ok|FAIL) ' <<< "$out" && { [ "$code" = 0 ] || grep -q '^FAIL ' <<< "$out"; }; then
    while IFS= read -r line; do
      echo "$line"
      case "$line" in FAIL*) fails=$((fails + 1)) ;; esac
    done <<< "$out"
  else
    fail "deployed commands check crashed (exit $code): $reason" "$fix"
  fi
else
  fail "deployed commands check unavailable" "scripts/setup.sh"
fi
# End deployed commands check.
# Real hand-overs to Python on this machine (#1682): counts only, kept outside the data folder.
if [ -x "$native" ]; then echo "note  $(cb __handovers line 2>/dev/null)"; fi
# Declared agent hooks (#1353): a hook `agentbrew sync` never installed is silent otherwise.
if [ -x "$native" ]; then
  hooks_row="$(cb __agent-hooks "$PWD" 2>/dev/null)"
  case "$hooks_row" in
    "ok    agent hooks:"*|"note  agent hooks:"*) echo "$hooks_row" ;;
    "FAIL  agent hooks:"*) echo "$hooks_row"; fails=$((fails + 1)) ;;
    *) echo "note  agent hooks: not checked: this careerbrew program has no answer -> fix: scripts/native-program.sh" ;;
  esac
fi
# End declared agent hooks.
if git rev-parse --git-dir >/dev/null 2>&1; then
  [ -z "$(git ls-files private)" ] && ok "no private/ file tracked by git" || fail "private/ files are tracked" "git rm -r --cached private"
fi

[ "$fails" -eq 0 ] && echo "doctor: all checks passed" || echo "doctor: $fails check(s) failed"
[ "$fails" -eq 0 ]
