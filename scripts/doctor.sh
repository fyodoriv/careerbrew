#!/usr/bin/env bash
# Health check. One line per check: "ok", or "FAIL" plus the exact fix.
# Exit 0 only when every check passes. Content-free: never prints user data.
# rust-tooling: builds or checks Rust on purpose and ships nothing (xtask/tests/rust_layout.rs).
set -uo pipefail
cd "$(dirname "$0")/.."

fails=0
ok() { echo "ok    $1"; }
fail() { echo "FAIL  $1 -> fix: $2"; fails=$((fails + 1)); }
need() { if command -v "$1" >/dev/null 2>&1; then ok "$1 installed"; else fail "$1 missing" "$2"; fi; }

# A native program (#2251): downloaded, started by the launcher, or on a machine with no uv.
# It needs no uv and no Python, and no Rust when it was downloaded.
native=0 downloaded=0
program="$PWD/target/release/careerbrew-native"
if [ -x "$program" ]; then
  if [ -f "$program.release" ]; then native=1 downloaded=1; fi
  if ! command -v uv >/dev/null 2>&1 || grep -qx 'mode=native' "${CAREERBREW_BIN_DIR:-$HOME/.local/bin}/careerbrew" 2>/dev/null; then native=1; fi
fi
cb() { if [ "$native" = 1 ]; then CAREERBREW_NATIVE_REPO="$PWD" "$program" "$@"; else uv run --quiet careerbrew "$@"; fi; }

need git "install git"
if command -v gh >/dev/null 2>&1; then ok "gh installed"; else echo "note  optional GitHub Sponsors measure needs GitHub CLI (gh)"; fi
if [ "$native" = 1 ] && ! command -v python3 >/dev/null 2>&1; then
  if command -v node >/dev/null 2>&1; then ok "node installed"; else echo "note  Node missing: the web pages are not rebuilt (brew install node)"; fi
elif node_requirement="$(python3 src/careerbrew/jobs/node_runtime.py)"; then
  ok "$node_requirement installed"
else
  fail "Node missing or unsupported" "install ${node_requirement:-the required Node version} (brew install node)"
fi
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
need gitleaks "brew install gitleaks"
if command -v lsof >/dev/null 2>&1; then ok "lsof installed (careerbrew open finds a careerbrew server on its port that nothing tracks)"; else ok "lsof missing: careerbrew open cannot stop an untracked careerbrew server on its port (optional: install lsof)"; fi
[ -f package.json ] && need node "mise use node@lts"
[ -f pnpm-lock.yaml ] && need pnpm "corepack enable"
[ "$native" = 0 ] && [ -f pyproject.toml ] && need uv "curl -LsSf https://astral.sh/uv/install.sh | sh"
# This doctor invocation owns the readiness decision.
rust_ready=0
if [ -f Cargo.toml ]; then
  source scripts/rust-readiness.sh
  if [ "$downloaded" = 1 ] && ! rust_readiness >/dev/null 2>&1; then
    echo "note  Rust not installed: the program is downloaded (scripts/native-program.sh)"
  elif rust_readiness; then rust_ready=1; else fails=$((fails + 1)); fi
fi

# Direct native dependencies are checked without compiling or fetching.
if [ -f Cargo.toml ] && [ "$rust_ready" = 1 ]; then
  native_py=python3
  [ -x .venv/bin/python ] && native_py=.venv/bin/python
  if metadata="$(RUSTUP_AUTO_INSTALL=0 "$RUST_READY_BIN/cargo" metadata --locked --offline --no-deps --format-version 1 2>/dev/null)" &&
    printf '%s' "$metadata" | "$native_py" -c '
import json, sys
try:
    packages = [p for p in json.load(sys.stdin)["packages"] if p["name"] == "careerbrew-xtask"]
    deps = [d for d in packages[0]["dependencies"] if d["name"] == "serde"] if len(packages) == 1 else []
    valid = len(deps) == 1 and deps[0]["req"] == "=1.0.229" and isinstance(deps[0]["features"], list) and "derive" in deps[0]["features"] and deps[0].get("kind") is None and deps[0].get("target") is None
except (KeyError, TypeError, ValueError):
    valid = False
sys.exit(0 if valid else 1)
' 2>/dev/null; then
    ok "native Serde derive dependency (locked, offline)"
  else
    fail "native Serde derive dependency unavailable or incompatible" 'restore xtask serde =1.0.229 with derive and Cargo.lock; cargo fetch --locked'
  fi
  if [ -f crates/exercises/Cargo.toml ]; then
    if printf '%s' "$metadata" | "$native_py" -c '
import json, sys
packages = json.load(sys.stdin)["packages"]
deps = [d for p in packages if p["name"] == "careerbrew-exercises" for d in p["dependencies"] if d["name"] == "hashlink"]
sys.exit(0 if len(deps) == 1 and deps[0]["req"] == "=0.12.2" and deps[0].get("kind") is None and deps[0].get("target") is None else 1)
' 2>/dev/null; then
      ok "exercise LRU dependency (locked, offline)"
    else
      fail "exercise LRU dependency unavailable or incompatible" 'restore hashlink =0.12.2 in crates/exercises/Cargo.toml and Cargo.lock'
    fi
  fi
fi

if [ -f Cargo.toml ] && [ -f scripts/build-native.sh ]; then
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
if command -v careerbrew >/dev/null 2>&1 && [ -d "$(careerbrew where 2>/dev/null)/skills" ]; then ok "careerbrew command on PATH ($(careerbrew where))"
elif [ -f .git ]; then echo "note  careerbrew command missing (fine in a linked worktree; the main checkout installs it)"
else fail "careerbrew command missing (commands and skills need it)" "scripts/install-launcher.sh, and add ~/.local/bin to PATH"; fi
[ -d .metrics ] && ok ".metrics/ exists" || fail ".metrics/ missing" "scripts/setup.sh"
[ -d private ] && ok "private/ exists (ignored by git)" || fail "private/ missing" "scripts/setup.sh"
[ -f config/models.yaml ] && ok "config/models.yaml present" || fail "config/models.yaml missing" "restore it from git"
if [ "$native" = 0 ] && [ -f pyproject.toml ]; then
  uv run --quiet python -c "import careerbrew, fsrs, cryptography, yaml" 2>/dev/null && ok "python deps import" || fail "python deps missing" "uv sync"
  uv run --quiet python -c "import xdist" 2>/dev/null && ok "pytest-xdist installed (the gate runs unit tests in parallel)" || fail "pytest-xdist missing (the gate's unit step needs it)" "uv sync"
fi
if [ "$native" = 0 ] && [ -f .venv/bin/pytest ]; then
  shebang="$(head -1 .venv/bin/pytest | sed 's/^#!//')"
  # Compare physical paths: /var and /private/var (or any symlinked folder) are the same place.
  bin_dir="$(cd "$(dirname "$shebang")" 2>/dev/null && pwd -P || true)"
  if [ "$bin_dir" = "$(cd .venv/bin && pwd -P)" ]; then ok "venv scripts point at this repo"; else fail "venv scripts point at another folder ($shebang): the repo moved" "uv sync --reinstall"; fi
fi
if [ "$native" = 0 ] && [ -x .venv/bin/python ]; then
  hw="$(if [ "$(sysctl -n hw.optional.arm64 2>/dev/null)" = 1 ]; then echo arm64; else uname -m; fi)"
  va="$(.venv/bin/python -c 'import platform; print(platform.machine())' 2>/dev/null)"
  [ "$va" = "$hw" ] && ok "venv architecture $va matches hardware" || fail "venv is ${va:-broken} on $hw hardware" "rm -rf .venv && uv venv --python cpython-3.12-macos-aarch64-none && uv sync"
fi
role="$(cb machine show 2>/dev/null | sed -nE 's/^role: *([a-z]+).*/\1/p')"  # machine.yaml is encrypted at rest
ok "machine role: ${role:-personal (default)}"
if [ "$role" = personal ] && command -v python3 >/dev/null 2>&1; then
  if command -v pdftotext >/dev/null 2>&1; then ok "pdftotext installed"
  else echo "note  pdftotext missing for PDF intake -> fix: brew install poppler"; fi
  # Status 1 reports unmet prerequisites and still supplies the three flags.
  if summary="$( { cb ops status --json 2>/dev/null || [ "$?" -eq 1 ]; } | python3 -c '
import json, sys
status = json.load(sys.stdin)
flags = {key: status[key] for key in ("installed", "head_matches", "node_ok")}
if any(type(value) is not bool for value in flags.values()):
    sys.exit(2)
print(" ".join(f"{key}={str(value).lower()}" for key, value in flags.items()))
' 2>/dev/null)"; then
    case "$summary" in
      *false*) echo "note  career-ops $summary -> fix: check Node above and run careerbrew ops install" ;;
      *) ok "career-ops $summary" ;;
    esac
  else
    echo "note  career-ops status unavailable -> fix: run careerbrew ops status --json"
  fi
fi
key="${CAREERBREW_KEY_FILE:-$HOME/.config/careerbrew/backup.key}"
if [ -f "$key" ]; then
  [ "$(stat -c %a "$key" 2>/dev/null || stat -f %Lp "$key")" = 600 ] && ok "backup key is mode 600" || fail "backup key permissions too open" "chmod 600 $key"
else
  ok "vault key not created yet (created when the vault first needs it)"
fi
# Which notifier shows pop-ups (issue #74). Optional: every notification is also in the web app.
pop="$(cb notify status 2>/dev/null | sed -n 's/^pop-ups: //p')"
ok "notifications: ${pop:-unknown (run: uv run careerbrew notify status)}"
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
  out="$(RUSTUP_AUTO_INSTALL=0 "$RUST_READY_BIN/cargo" run --quiet --locked --offline -p careerbrew-xtask --bin deployment-doctor -- check "$agent_dir/state.yaml" "$agent_dir/manifest.json" . 2>/dev/null)"
  code=$?
  if [ "$code" -le 1 ] && grep -qE '^(ok|FAIL) ' <<< "$out" && ! grep -qvE '^(ok|FAIL) ' <<< "$out" && { [ "$code" = 0 ] || grep -q '^FAIL ' <<< "$out"; }; then
    while IFS= read -r line; do
      echo "$line"
      case "$line" in FAIL*) fails=$((fails + 1)) ;; esac
    done <<< "$out"
  else
    fail "deployed commands check crashed (exit $code)" "cargo fetch --locked && cargo run --locked --offline -p careerbrew-xtask --bin deployment-doctor -- check ~/.config/agentbrew/state.yaml ~/.config/agentbrew/manifest.json ."
  fi
else
  fail "deployed commands check unavailable" "scripts/setup.sh"
fi
# End deployed commands check.
# Real hand-overs to Python on this machine (#1682): counts only, kept outside the data folder.
if [ -x target/release/careerbrew-native ]; then echo "note  $(target/release/careerbrew-native __handovers line 2>/dev/null)"; fi
if git rev-parse --git-dir >/dev/null 2>&1; then
  [ -z "$(git ls-files private)" ] && ok "no private/ file tracked by git" || fail "private/ files are tracked" "git rm -r --cached private"
fi

[ "$fails" -eq 0 ] && echo "doctor: all checks passed" || echo "doctor: $fails check(s) failed"
[ "$fails" -eq 0 ]
