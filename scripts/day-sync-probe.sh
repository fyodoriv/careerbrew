#!/usr/bin/env bash
# Which `agentbrew sync` of the day start deploys a newly declared skill and a command (#36)?
# Runs the real agentbrew on synthetic items inside a container with no network and no
# writable host path, so it never touches a real agent config. Linux CI only
# (.github/workflows/day-sync-probe.yml). Expected: 3 of 3.
set -euo pipefail

# The agentbrew commit under test. Move it to measure a newer agentbrew.
AGENTBREW_COMMIT=7623ab0eb
IMAGE=node:22-bookworm

fail() {
  echo "day-sync-probe: $*" >&2
  exit 1
}

# Each line must fail inside the boundary, in this shell and in a child process.
boundary() {
  if (: >/ab/outside) 2>/dev/null; then fail "the agentbrew mount is writable"; fi
  if (: >/outside) 2>/dev/null; then fail "the container root is writable"; fi
  if [ -e "$SENTINEL" ]; then fail "a host file outside the fixture is readable"; fi
  if (exec 3<>/dev/tcp/1.1.1.1/443) 2>/dev/null; then fail "the network is reachable"; fi
}

# one_case <name> <want skill: yes|no> <sync arguments...>
# The home is synced once before the skill is declared: `sync --only` refuses a
# home that agentbrew never set up, and a day start never meets one.
one_case() {
  local name=$1 want=$2 skill=no command=no code=0
  shift 2
  export HOME=/tmp/$name/home
  mkdir -p "$HOME/.claude"
  cp -R /fixture/repo "/tmp/$name/repo"
  cd "/tmp/$name/repo"
  cp Agentfile.yaml "/tmp/$name/declared.yaml"
  cp /fixture/before.yaml Agentfile.yaml
  timeout 120 node /ab/dist/cli.js sync --agentfile Agentfile.yaml --no-recommended >"/tmp/$name.setup.log" 2>&1 ||
    { tail -n 40 "/tmp/$name.setup.log"; fail "$name: the first sync failed"; }
  if [ -e "$HOME/.claude/skills/probe-skill" ]; then fail "$name: the skill is there before it is declared"; fi
  cp "/tmp/$name/declared.yaml" Agentfile.yaml
  printf '%s\n' '---' 'description: A synthetic command for one measurement.' '---' '' 'Probe.' >commands/probe-command.md
  timeout 120 node /ab/dist/cli.js sync --agentfile Agentfile.yaml --no-recommended "$@" >"/tmp/$name.log" 2>&1 || code=$?
  if [ -e "$HOME/.claude/skills/probe-skill/SKILL.md" ]; then skill=yes; fi
  if [ -e "$HOME/.claude/commands/probe-command.md" ]; then command=yes; fi
  echo "case=$name skill=$skill command=$command exit=$code"
  if [ "$skill" = "$want" ] && [ "$command" = yes ] && [ "$code" = 0 ]; then
    passed=$((passed + 1))
  else
    tail -n 40 "/tmp/$name.log"
  fi
}

inside() {
  boundary
  bash /probe.sh child
  echo "boundary: outside write, outside read and network denied, also in a child process"
  passed=0
  one_case full yes
  one_case skills-and-commands yes --only skills,commands
  one_case commands-only no --only commands
  echo "day sync: $passed of 3 expected results"
  [ "$passed" = 3 ]
}

host() {
  [ "$(uname -s)" = Linux ] && [ "${CI:-}" = true ] || fail "runs on Linux CI only"
  local self work before
  self=$(cd "$(dirname "$0")" && pwd)/$(basename "$0")
  work=$(mktemp -d)
  echo "outside" >"$work/sentinel"
  source "${self%/*}/checksum.sh"
  before=$("${sha256_cmd[@]}" "$work/sentinel")

  git init --quiet "$work/agentbrew"
  git -C "$work/agentbrew" fetch --quiet "https://github.com/$GITHUB_REPOSITORY_OWNER/agentbrew.git" main
  git -C "$work/agentbrew" checkout --quiet --detach "$AGENTBREW_COMMIT"
  (cd "$work/agentbrew" && npm ci --no-audit --no-fund && npm run build) >"$work/build.log" 2>&1 ||
    { tail -n 40 "$work/build.log"; fail "agentbrew did not build"; }

  mkdir -p "$work/fixture/repo/skills/probe-skill" "$work/fixture/repo/commands"
  printf '%s\n' 'skillDirectories:' '  - ./skills' 'commands:' '  - ./commands' >"$work/fixture/repo/Agentfile.yaml"
  printf '%s\n' '---' 'name: probe-skill' 'description: A synthetic skill for one measurement.' '---' '' '# Probe' >"$work/fixture/repo/skills/probe-skill/SKILL.md"
  printf '%s\n' '---' 'description: A command from before the change.' '---' '' 'Seed.' >"$work/fixture/repo/commands/seed-command.md"
  printf '%s\n' 'commands:' '  - ./commands' >"$work/fixture/before.yaml"
  chmod -R a+rX "$work/agentbrew" "$work/fixture"

  docker run --rm --network none --read-only --tmpfs /tmp:exec --cap-drop ALL \
    --security-opt no-new-privileges --user 1000:1000 \
    --env "SENTINEL=$work/sentinel" --env DO_NOT_TRACK=1 \
    --volume "$work/agentbrew:/ab:ro" --volume "$work/fixture:/fixture:ro" --volume "$self:/probe.sh:ro" \
    "$IMAGE" bash /probe.sh inside
  [ "$("${sha256_cmd[@]}" "$work/sentinel")" = "$before" ] || fail "the outside sentinel changed"
  echo "outside sentinel: unchanged"
}

case "${1:-host}" in
  host) host ;;
  inside) inside ;;
  child) boundary ;;
  *) fail "unknown mode $1" ;;
esac
