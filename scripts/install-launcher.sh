#!/usr/bin/env bash
# Install the `careerbrew` command (issue #304): a small launcher in ~/.local/bin that runs careerbrew from this
# checkout, wherever it lives. Commands and skills call `careerbrew ...` and read files from `$(careerbrew where)`,
# so no file hardcodes ~/apps/careerbrew. Safe to run again.
# Usage: scripts/install-launcher.sh [--native] [checkout]   (CAREERBREW_BIN_DIR overrides ~/.local/bin)
# Install the native launcher. Existing Python launchers migrate on refresh.
set -euo pipefail
asked=""
case "${1:-}" in
  --native) asked=native; shift ;;
  --python) echo "Python launchers are retired. Run scripts/install-launcher.sh --native. Nothing was changed." >&2; exit 64 ;;
  -*) echo "usage: scripts/install-launcher.sh [--native] [checkout]" >&2; exit 2 ;;
esac
if [ $# -gt 1 ]; then
  echo "usage: scripts/install-launcher.sh [--native] [checkout]" >&2
  exit 2
fi
root="$(cd "${1:-$(dirname "$0")/..}" && pwd -P)"
bin_dir="${CAREERBREW_BIN_DIR:-$HOME/.local/bin}"
launcher="$bin_dir/careerbrew"
marker="# careerbrew launcher, written by scripts/install-launcher.sh"
# The mode of a launcher that nobody chose a mode for. `cargo xtask handover-ledger` refuses
# `native` here while the ledger has a `port` row (#2245).
default=native

# A linked worktree has a .git file, not a folder: it must not take the launcher from the main checkout.
if [ -f "$root/.git" ] && [ "${CAREERBREW_LAUNCHER_FORCE:-0}" != 1 ]; then
  echo "skipped: $root is a linked worktree; the launcher stays on the main checkout"
  exit 0
fi
if [ -e "$launcher" ] && ! grep -qF "$marker" "$launcher"; then
  echo "kept: $launcher is not careerbrew's launcher; remove it and rerun to install"
  exit 0
fi

legacy=no
if [ -d "$root/.venv" ] || { [ -f "$launcher" ] && ! grep -qx 'mode=native' "$launcher"; }; then legacy=yes; fi
was=python
if [ -e "$launcher" ] && grep -qx 'mode=native' "$launcher"; then was=native; fi
# Whether a person asked for this mode: a new default must not move a chosen one. A native launcher
# from before the `chosen` line was asked for too.
chosen=no
if [ -n "$asked" ] || { [ -e "$launcher" ] && grep -qx 'chosen=yes' "$launcher"; } ||
  { [ "$was" = native ] && ! grep -q '^chosen=' "$launcher"; }; then
  chosen=yes
fi
mode="$default"
ready() { "$root/target/release/careerbrew-native" --version </dev/null >/dev/null 2>&1; }
# The December sync removed the package. Publish a way back in before
# starting a build or download, even if the updater dies during that step.
if [ -f "$launcher" ] && [ "$was" = python ] && ! grep -qx 'mode=recovery' "$launcher" &&
  { ! grep -q '^mode=' "$launcher" || ! ready; }; then
  mode=recovery
elif { [ -e "$launcher" ] || [ "$asked" = native ]; } && ! ready; then
  echo "not installed: the native program did not start. Run scripts/native-program.sh first. The launcher is unchanged." >&2
  exit 1
fi

# record <event> <python|native>: one content-free row in the local event log (docs/observability.md).
record() {
  [ "${CAREERBREW_EVENTS:-}" != off ] || return 0
  logs="${CAREERBREW_HOME:-$root/private}/logs"
  case "$logs" in "~/"*) logs="$HOME/${logs#??}" ;; esac
  mkdir -p "$logs" 2>/dev/null || return 0
  { printf '{"event": "%s", "status": "%s", "ts": "%s"}\n' "$1" "$2" "$(date -u +%Y-%m-%dT%H:%M:%SZ)" >>"$logs/events.jsonl"; } 2>/dev/null || :
}

mkdir -p "$bin_dir"
# The path goes into the launcher as shell text: each quote in it is closed, escaped and opened again.
quoted="$(printf '%s' "$root" | sed "s/'/'\\\\''/g")"
tmp="$(mktemp "$bin_dir/.careerbrew.XXXXXX")"
cat >"$tmp" <<EOF
#!/bin/sh
$marker
root='$quoted'
mode=$mode
chosen=$chosen
EOF
if [ "$mode" = recovery ]; then
  cat >>"$tmp" <<'EOF'
if bash "$root/scripts/native-program.sh" --recover-launcher >&2 &&
  CAREERBREW_BIN_DIR="$(dirname "$0")" bash "$root/scripts/install-launcher.sh" --native >&2 &&
  grep -qx 'mode=native' "$0"; then
  exec "$0" "$@"
else
  status=$?
  data=${CAREERBREW_HOME:-$root/private}
  case "$data" in
    /*) ;;
    "~/"*) data="$HOME/${data#??}" ;;
    *) data="$PWD/$data" ;;
  esac
  case "$0" in /*) launcher=$0 ;; *) launcher=$PWD/$0 ;; esac
  escape() { printf '%s' "$1" | sed "s/'/'\\\\''/g"; }
  echo 'After fixing the problem above, retry with:' >&2
  printf "CAREERBREW_HOME='%s' '%s' --version\n" "$(escape "$data")" "$(escape "$launcher")" >&2
  exit "$status"
fi
EOF
  chmod 755 "$tmp"
  mv "$tmp" "$launcher"
  exec "$launcher" --version
fi
# Quoted: nothing below is expanded at install time.
cat >>"$tmp" <<'EOF'
if [ "${1:-}" = where ]; then printf '%s\n' "$root"; exit 0; fi
program="$root/target/release/careerbrew-native"
if [ ! -x "$program" ]; then
  echo "careerbrew-native is missing or not executable. Run scripts/native-program.sh in the checkout and retry." >&2
  exit 1
fi
way=native
# One content-free row for each start: which side started, and when (docs/observability.md).
if [ "${1:-}" != --version ] && [ "${CAREERBREW_EVENTS:-}" != off ]; then
  logs="${CAREERBREW_HOME:-$root/private}/logs"
  case "$logs" in "~/"*) logs="$HOME/${logs#??}" ;; esac
  if [ -d "$logs" ]; then
    { printf '{"event": "cli.start", "status": "%s", "ts": "%s"}\n' "$way" "$(date -u +%Y-%m-%dT%H:%M:%SZ)" >>"$logs/events.jsonl"; } 2>/dev/null || :
  fi
fi
# The stored help pages are 80 columns wide.
for word; do case "$word" in -h | --help) COLUMNS=80; export COLUMNS ;; esac; done
# The checkout's other programs (careerbrew-sponsors-count) are found by name, as under uv.
PATH="$(dirname "$program")${PATH:+:$PATH}"
CAREERBREW_NATIVE_REPO="$root"
export PATH CAREERBREW_NATIVE_REPO
exec "$program" "$@"
EOF
chmod 755 "$tmp"
mv "$tmp" "$launcher"
# A switch of the mode is counted too: a row with status python is one switch back.
if [ "$mode" != "$was" ]; then record cli.launcher "$mode"; fi
if [ "$legacy" = yes ]; then
  echo "Installed the native launcher. Leave any active Python environment and run $launcher --version."
else
  echo "installed: $launcher -> $root"
fi
case ":$PATH:" in *":$bin_dir:"*) ;; *) echo "note: add $bin_dir to PATH so agents and shells find \`careerbrew\`" ;; esac
