#!/usr/bin/env bash
# One-line setup: install everything, then prove the machine is ready.
# Safe to run again; each step skips work that is already done.
# rust-tooling: builds or checks Rust on purpose and ships nothing (xtask/tests/rust_layout.rs).
set -euo pipefail
cd "$(dirname "$0")/.."
# Setup's time and result, saved locally for field telemetry; they leave only after a yes (US-89).
source scripts/telemetry-install.sh
telemetry_install_begin

step() { printf '\n==> %s\n' "$1"; }

if [ -f web/package.json ] && [ "${SETUP_SKIP_DEPS:-0}" != 1 ] &&
   { ! command -v node >/dev/null 2>&1 || ! command -v npm >/dev/null 2>&1; }; then
  echo 'To build the web app, install Node 22.13+ on 22.x, or 23.4+, then rerun setup (brew install node).'
  exit 1
fi

if [ -f Cargo.toml ]; then
  source scripts/rust-readiness.sh
  rust_readiness
fi

legacy_python=0
if [ -f pyproject.toml ] && command -v uv >/dev/null; then legacy_python=1; fi

step "Install dependencies"
if [ "${SETUP_SKIP_DEPS:-0}" = 1 ]; then
  echo "skipped (SETUP_SKIP_DEPS=1)"
else
  if [ -f package.json ]; then
    if [ -f pnpm-lock.yaml ] || grep -q '"packageManager": *"pnpm' package.json; then
      corepack enable >/dev/null 2>&1 || true
      pnpm install --frozen-lockfile 2>/dev/null || pnpm install
    else
      npm ci 2>/dev/null || npm install
    fi
  fi
  if [ "$legacy_python" = 1 ]; then
    uv sync
    # A moved checkout can keep console scripts with absolute shebangs.
    if [ -f .venv/bin/careerbrew ]; then
      IFS= read -r launcher < .venv/bin/careerbrew || true
      shebang_dir="$(cd "$(dirname "${launcher#\#!}")" 2>/dev/null && pwd -P || true)"
      if [ "$shebang_dir" != "$(cd .venv/bin && pwd -P)" ]; then
        echo "venv scripts point at an old folder: reinstalling"
        uv sync --reinstall
      fi
    fi
  fi
  if [ -f Cargo.toml ]; then PATH="$RUST_READY_BIN:$PATH" RUSTUP_AUTO_INSTALL=0 "$RUST_READY_BIN/cargo" fetch; fi
  # Rebuild each Rust crate that ships, so a pulled Rust change reaches this machine.
  # The list and the crate files in docs/rust-crates.d stay in step (xtask/tests/rust_layout.rs).
  if [ -f Cargo.toml ]; then bash scripts/build-native.sh; fi
fi

step "Web app (TypeScript)"
if [ -f web/package.json ]; then
  if [ "${SETUP_SKIP_DEPS:-0}" = 1 ]; then echo "skipped (SETUP_SKIP_DEPS=1)"; else (cd web && npm ci --no-audit --no-fund && npm run build); fi
fi

step "Create local folders (never committed)"
mkdir -p .metrics
mkdir -p private
chmod 700 private
[ -f .env ] || { [ -f .env.example ] && cp .env.example .env && echo "created .env from .env.example"; } || true

step "Install git hooks"
if [ -f lefthook.yml ] && command -v lefthook >/dev/null 2>&1; then
  if hooks_path="$(git config --get core.hooksPath)"; then
    printf 'git hooks: existing path %s retained; repository entry: hooks/pre-commit (delegation not verified)\n' "$hooks_path"
  else
    hook_lookup_status=$?
    if [ "$hook_lookup_status" -eq 1 ]; then
      lefthook install >/dev/null 2>&1 || echo "note: lefthook install failed (fix: check its configuration)"
    else
      echo "git hooks: cannot read the configured hook path (fix: repair Git configuration and rerun setup)" >&2
      exit 1
    fi
  fi
fi

step "Install the careerbrew command"
launcher_skipped=no
if [ -f Cargo.toml ] && [ ! -x target/release/careerbrew-native ] &&
  { [ "${SETUP_SKIP_RELEASE:-0}" = 1 ] || [ "${SETUP_SKIP_DEPS:-0}" = 1 ]; }; then
  launcher_skipped=yes
  echo "skipped: setup skipped the native build. Run scripts/native-program.sh before installing the launcher."
else
  scripts/install-launcher.sh
fi

step "Health check"
scripts/doctor.sh --contributor
telemetry_install_ok

if [ "$launcher_skipped" = yes ]; then
  printf '\nThe careerbrew command is not installed yet. Run scripts/native-program.sh then scripts/install-launcher.sh.\n'
else
  printf '\nReady. Next: scripts/check.sh\n'
fi
