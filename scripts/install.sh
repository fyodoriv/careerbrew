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
# Resolve a relative machine record before changing to the checkout.
case "${CAREERBREW_HOME:-}" in
  ""|/*|"~/"*) ;;
  *) export CAREERBREW_HOME="$PWD/$CAREERBREW_HOME" ;;
esac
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
# The native program: new features live only there. Build it, or download the released one.
native=0
# The role decides whether a download needs a yes, before the program can read it.
get_program() { if [ "${SETUP_SKIP_DEPS:-0}" != 1 ]; then CAREERBREW_MACHINE_ROLE="$role" bash scripts/native-program.sh || native=$?; fi; }
program="$PWD/target/release/careerbrew-native"
cb() {
  CAREERBREW_NATIVE_REPO="$PWD" "${CAREERBREW_BIN:-$program}" "$@"
}

# Before any download: a corporate answer must stop it.
# Issue #175: ask for the role on a terminal instead of keeping one silently; a setup chain never waits.
if [ -z "$role" ] && [ -t 0 ] && [ -t 1 ]; then
  data="${CAREERBREW_HOME:-$PWD/private}"
  case "$data" in "~/"*) data="$HOME/${data#??}" ;; esac
  # There may be no program yet, so a plain file is read as it is. A CLI that fails here fails loudly at init.
  current="$({ { [ -e "$data/machine.yaml" ] && cb machine show; } || cat "$data/machine.yaml"; } 2>/dev/null | sed -n 's/^role: \([a-z]*\).*/\1/p' || true)"
  # A saved role that nobody can read gets no default: Enter must not turn a corporate machine personal.
  [ -n "$current" ] || [ -e "$data/machine.yaml" ] || current=personal
  printf 'Which machine is this? personal (job hunt and your own work) or corporate (a work laptop: job-hunt commands are blocked) [%s]: ' "$current"
  read -r answer || answer=""
  role="$(printf %s "${answer:-$current}" | tr '[:upper:]' '[:lower:]')"
  case "$role" in personal|corporate) ;; *) echo "unknown role $role: use personal or corporate (or pass --role)" >&2; exit 2 ;; esac
fi
get_program
if [ -z "${CAREERBREW_BIN:-}" ] && [ ! -x "$program" ]; then
  echo "careerbrew is not installed: install the Rust release in rust-toolchain.toml and rerun scripts/install.sh" >&2
  exit 1
fi
# Role first, so a corporate install never writes job-hunt files, not even briefly.
if [ -n "$role" ]; then cb machine set "$role" ${label:+--label "$label"}; fi
cb init
mkdir -p .metrics private
chmod 700 private
# The web app (careerbrew serve) needs web/dist. A failed build keeps the old pages and the install finishes.
web=0
if [ "${SETUP_SKIP_DEPS:-0}" != 1 ] && [ -f scripts/build-web.sh ]; then bash scripts/build-web.sh || web=$?; fi
# Company plugin first, then team plugins that extend it: install in the order given.
for p in "${plugins[@]+"${plugins[@]}"}"; do cb plugin add "$p"; done
cb plugin list
cb machine show
# A supplied command belongs to the caller. Leave their launcher alone.
if [ -z "${CAREERBREW_BIN:-}" ]; then bash scripts/install-launcher.sh; fi
cb --version >/dev/null || { echo "careerbrew does not start (fix: run scripts/native-program.sh)" >&2; exit 1; }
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
  echo "The native program was not updated. The installed program still runs."
  pin="$(sed -n 's/^channel = "\(.*\)"$/\1/p' rust-toolchain.toml 2>/dev/null || true)"
  echo "To add them: install Rust $pin with clippy and rustfmt through your approved package manager, then run scripts/build-native.sh"
fi
