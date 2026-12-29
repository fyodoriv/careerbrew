#!/usr/bin/env bash
# Build the web app's pages (web/dist) from this checkout, or check them.
#
#   scripts/build-web.sh          build when the content of web/ changed, or the pages are not whole
#   scripts/build-web.sh --check  exit 0 when the pages are whole and were built from web/ as it is now
#
# Exit 0: the pages are current (or there is no web app). 1: the build failed. 3: npm is missing.
# web/dist/.build-key holds two hashes: what the build read, and what it wrote. A cut or deleted page
# does not match, so it is built again.
# The build goes to web/.dist-build and replaces web/dist only when it is whole. A failed or stopped
# build leaves the old pages and records nothing.
# Run by scripts/install.sh and the daily refresh (issue #1742).
set -euo pipefail
cd "$(dirname "$0")/.."
source scripts/checksum.sh

# One hash over the names and content of the files `find` selects.
tree() { find "$@" -print0 | LC_ALL=C sort -z | xargs -0 "${sha256_cmd[@]}" | "${sha256_cmd[@]}"; }

key() { # What the build reads: everything it can bundle, without the tests.
  local path inputs=()
  for path in index.html package.json package-lock.json; do [ -f "web/$path" ] || return 1; done
  (
    cd web
    for path in index.html package.json package-lock.json tsconfig*.json vite.config.* src public .env*; do
      [ ! -e "$path" ] || inputs+=("$path")
    done
    tree "${inputs[@]}" -type f ! -name '*.test.ts' ! -name '*.test.tsx' ! -path src/test-setup.ts ! -name .DS_Store
  )
}

outputs() { (cd "$1" && tree . -type f ! -name .build-key); }

current() {
  local made read_now
  [ -f web/dist/index.html ] && [ -f web/dist/.build-key ] || return 1
  made="$(outputs web/dist)" && read_now="$(key)" || return 1
  [ "$(cat web/dist/.build-key)" = "$read_now
$made" ]
}

[ -f web/package.json ] || exit 0
if [ "${1:-}" = --check ]; then
  current && exit 0
  exit 1
fi

# A swap stopped between its two renames: put the old pages back.
if [ ! -f web/dist/index.html ] && [ -f web/.dist-build/old/index.html ]; then
  rm -rf web/dist
  mv web/.dist-build/old web/dist
fi
if current; then
  touch web/dist/index.html # `careerbrew checkup` compares file times
  exit 0
fi

command -v npm >/dev/null || {
  echo "web pages not built: node is missing (fix: brew install node, then scripts/build-web.sh); the old pages stay"
  exit 3
}
failed() {
  echo "web pages not built: $1 (fix the error above, then run scripts/build-web.sh); the old pages stay"
  exit 1
}
before="$(key)" || failed "cannot read web/"
stage=".dist-build/new.$$"
leave() { # A stop between the two renames of the swap: the old pages serve again at once.
  rm -rf "web/$stage"
  [ -e web/dist ] || [ ! -d web/.dist-build/old ] || mv web/.dist-build/old web/dist
}
trap leave EXIT
trap 'exit 129' HUP
trap 'exit 130' INT
trap 'exit 143' TERM
mkdir -p web/.dist-build

# `npm ci` removes node_modules first: run it only when the dependencies changed.
installed=web/node_modules/.careerbrew-lock
lock="$(cat web/package.json web/package-lock.json | "${sha256_cmd[@]}")"
if [ "$(cat "$installed" 2>/dev/null)" != "$lock" ]; then
  (cd web && npm ci --no-audit --no-fund --loglevel=error) </dev/null || failed "npm ci failed"
  printf '%s\n' "$lock" >"$installed"
fi
(cd web && npm run build --loglevel=error -- --outDir "$stage" --emptyOutDir) </dev/null || {
  rm -f "$installed" # the next run installs the dependencies again
  failed "the build failed"
}
[ -f "web/$stage/index.html" ] || failed "the build wrote no page"
[ "$(key)" = "$before" ] || failed "web/ changed during the build"
made="$(outputs "web/$stage")"
printf '%s\n%s\n' "$before" "$made" >"web/$stage/.build-key"

rm -rf web/.dist-build/old
[ ! -e web/dist ] || mv web/dist web/.dist-build/old
mv "web/$stage" web/dist || {
  mv web/.dist-build/old web/dist
  failed "cannot replace web/dist"
}
rm -rf web/.dist-build/old
