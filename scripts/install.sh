#!/usr/bin/env bash
# Install careerbrew for one person on one machine (personal or corporate).
#
#   scripts/install.sh [--role personal|corporate] [--plugin <git-url-or-folder>]... [--label <name>]
#
# Run it from a clone of the repo. It is idempotent: rerun it to add a plugin or change the role.
# On a terminal with no --role it asks for the role (Enter keeps the current one); with no terminal
# (a setup chain) it never waits. Exit 0 means installed; 1 a missing tool or failed step; 2 a bad option.
# An agent follows INSTALL.md: it explains the plan and asks the questions first.
# Each person keeps their own data root ($CAREERBREW_HOME, default <repo>/private); nothing is shared
# between people except the plugins they choose to install (for example one company plugin plus
# their own team plugin, which `extends` it).
set -euo pipefail
cd "$(dirname "$0")/.."

role="" label="" plugins=()
while [ $# -gt 0 ]; do
  case "$1" in
    --role) role="${2:?--role needs personal or corporate}"; shift 2 ;;
    --plugin) plugins+=("${2:?--plugin needs a git URL or folder}"); shift 2 ;;
    --label) label="${2:?}"; shift 2 ;;
    -h|--help) sed -n 2,12p "$0"; exit 0 ;;
    *) echo "unknown option $1 (see --help)" >&2; exit 2 ;;
  esac
done

# After the options (a typo is not a failed install): the install's time and result, saved locally for field telemetry; they leave only after a yes (US-89).
source scripts/telemetry-install.sh
telemetry_install_begin
command -v git >/dev/null || { echo "git is missing: install Xcode command line tools (xcode-select --install)" >&2; exit 1; }
# Without uv, careerbrew runs as the native program alone and needs no Python (#2251).
uv=0
if command -v uv >/dev/null; then uv=1; fi

# Native CPU arch; on Apple Silicon sysctl sees through Rosetta (uname -m may say x86_64 there).
# HW_ARCH and VENV_PYTHON override the probes (tests use them).
hw_arch() { if [ -n "${HW_ARCH:-}" ]; then echo "$HW_ARCH"; elif [ "$(sysctl -n hw.optional.arm64 2>/dev/null)" = 1 ]; then echo arm64; else uname -m; fi; }
venv_arch() { "${VENV_PYTHON:-.venv/bin/python}" -c 'import platform; print(platform.machine())' 2>/dev/null; }
# The native program: new features live only there. Build it, or download the released one.
native=0
# The role decides whether a download needs a yes, before the program can read it.
get_program() { if [ "${SETUP_SKIP_DEPS:-0}" != 1 ]; then CAREERBREW_MACHINE_ROLE="$role" bash scripts/native-program.sh || native=$?; fi; }
program="$PWD/target/release/careerbrew-native"
# A released program and no .venv: nothing here needs Python (#2482).
program_only() { [ ! -e .venv ] && [ -x "$program" ] && [ -f "$program.release" ]; }
cb() {
  if [ -n "${CAREERBREW_BIN:-}" ]; then "$CAREERBREW_BIN" "$@"
  elif [ "$uv" = 0 ]; then CAREERBREW_NATIVE_REPO="$PWD" "$program" "$@"
  elif program_only; then
    # 64: the program hands this input to Python, before it writes anything.
    local rc=0
    CAREERBREW_NATIVE_REPO="$PWD" "$program" "$@" || rc=$?
    if [ "$rc" = 64 ]; then uv run --quiet careerbrew "$@"; else return "$rc"; fi
  elif [ -x .venv/bin/careerbrew ]; then .venv/bin/careerbrew "$@"
  else uv run --quiet careerbrew "$@"; fi
}

# Before any download: a corporate answer must stop it.
# Issue #175: ask for the role on a terminal instead of keeping one silently; a setup chain never waits.
if [ -z "$role" ] && [ -t 0 ] && [ -t 1 ]; then
  data="${CAREERBREW_HOME:-$PWD/private}"
  case "$data" in "~/"*) data="$HOME/${data#??}" ;; esac
  # Without uv there is no program yet, so a plain file is read as it is. A CLI that fails here fails loudly at init.
  current="$({ { [ -e "$data/machine.yaml" ] && cb machine show; } || cat "$data/machine.yaml"; } 2>/dev/null | sed -n 's/^role: \([a-z]*\).*/\1/p' || true)"
  # A saved role that nobody can read gets no default: Enter must not turn a corporate machine personal.
  [ -n "$current" ] || [ -e "$data/machine.yaml" ] || current=personal
  printf 'Which machine is this? personal (job hunt and your own work) or corporate (a work laptop: job-hunt commands are blocked) [%s]: ' "$current"
  read -r answer || answer=""
  role="$(printf %s "${answer:-$current}" | tr '[:upper:]' '[:lower:]')"
  case "$role" in personal|corporate) ;; *) echo "unknown role $role: use personal or corporate (or pass --role)" >&2; exit 2 ;; esac
fi
sync_deps() { if [ "$uv" = 1 ] && [ "${SETUP_SKIP_DEPS:-0}" != 1 ] && ! program_only; then uv sync --quiet; fi; }
# A saved role may be sealed, and only a program opens it: then Python comes first.
first=0
if [ "$uv" = 1 ] && [ -z "$role" ] && [ ! -x "$program" ] && [ -e "${CAREERBREW_HOME:-$PWD/private}/machine.yaml" ]; then first=1; sync_deps; fi
# The program comes first, so that the steps below run with it.
get_program
if [ "$uv" = 0 ] && [ -z "${CAREERBREW_BIN:-}" ] && [ ! -x "$program" ]; then
  echo "careerbrew is not installed: there is no program for this machine (the reason is above). Install uv (curl -LsSf https://astral.sh/uv/install.sh | sh) or the Rust release in rust-toolchain.toml, then rerun" >&2
  exit 1
fi
if [ "$first" = 0 ]; then sync_deps; fi
if [ "$uv" = 1 ] && [ "$(hw_arch)" = arm64 ] && [ -n "$(venv_arch)" ] && [ "$(venv_arch)" != arm64 ]; then
  echo "the .venv is $(venv_arch) on arm64 hardware (an x86_64 Python was picked)" >&2
  if [ "${SETUP_SKIP_DEPS:-0}" = 1 ]; then
    echo "fix: rm -rf .venv && uv venv --python cpython-3.12-macos-aarch64-none && uv sync" >&2; exit 1
  fi
  rm -rf .venv
  uv venv --quiet --python cpython-3.12-macos-aarch64-none && uv sync --quiet
  [ "$(venv_arch)" = arm64 ] || { echo "could not build an arm64 .venv (fix: uv python install cpython-3.12-macos-aarch64-none, then rerun)" >&2; exit 1; }
fi
# Role first, so a corporate install never writes job-hunt files, not even briefly.
if [ -n "$role" ]; then cb machine set "$role" ${label:+--label "$label"}; fi
cb init
# The web app (careerbrew serve) needs web/dist. A failed build keeps the old pages and the install finishes.
web=0
if [ "${SETUP_SKIP_DEPS:-0}" != 1 ] && [ -f scripts/build-web.sh ]; then bash scripts/build-web.sh || web=$?; fi
# Company plugin first, then team plugins that extend it: install in the order given.
for p in "${plugins[@]+"${plugins[@]}"}"; do cb plugin add "$p"; done
cb plugin list
cb machine show
# Without uv, and for a new person with a released program, the `careerbrew`
# command starts the program itself (#2482). A launcher that is there keeps its mode.
launcher="${CAREERBREW_BIN_DIR:-$HOME/.local/bin}/careerbrew"
if [ "$uv" = 0 ] || { program_only && [ ! -e "$launcher" ]; }; then bash scripts/install-launcher.sh --native; fi
# Last: prove the CLI imports (a wrong-arch native wheel fails here, not later).
cb --version >/dev/null || { echo "careerbrew does not start (fix: rm -rf .venv && scripts/install.sh)" >&2; exit 1; }
telemetry_install_ok
if [ "${role:-$(cb machine show 2>/dev/null | sed -n 's/^role: \([a-z]*\).*/\1/p' || true)}" = corporate ]; then
  echo "careerbrew installed (corporate). Next: follow docs/corporate-machine.md, then careerbrew machine ready."
else
  echo "careerbrew installed. Next: careerbrew connect <tool> (or careerbrew secret set ...), then careerbrew serve to open the web app."
fi
# Issue #175: the feedback step, as in agentbrew and dotfiles (CONTRIBUTING.md, "Report problems and ideas").
echo "Something wrong or confusing? Report it: agentbrew report --repo fyodoriv/careerbrew (it scrubs private details and shows the text first). Fixed it yourself? agentbrew contribute opens the PR."
if [ "$web" != 0 ]; then echo "The web app pages were not updated (the reason is above). Fix it, then run scripts/build-web.sh"; fi
# Last, so it is read: what is missing without the native program.
if [ "$native" != 0 ]; then
  if [ "$uv" = 1 ]; then
    echo "Not available yet: features that exist only in the native program (for example the growth goal and lessons). The rest works, on Python."
  else
    echo "The native program was not updated (the reason is above). The program you have still runs."
  fi
  pin="$(sed -n 's/^channel = "\(.*\)"$/\1/p' rust-toolchain.toml 2>/dev/null || true)"
  echo "To add them: install Rust $pin with clippy and rustfmt through your approved package manager, then run scripts/build-native.sh"
fi
