#!/usr/bin/env bash
# Unfinished work to continue before starting anything new: open PRs, unmerged branches,
# unpushed commits, and uncommitted changes. Never print file contents.
set -uo pipefail
cd "$(dirname "$0")/.." || exit 1

case "${1:-}" in
  "") mode=recent ;;
  --all) mode=all ;;
  *) echo "usage: scripts/open-work.sh [--all]" >&2; exit 2 ;;
esac
[ "$#" -le 1 ] || { echo "usage: scripts/open-work.sh [--all]" >&2; exit 2; }
base="${BASE_BRANCH:-main}"
LANDED_PCT="${OPEN_WORK_LANDED_PCT:-90}"
limit="${OPEN_WORK_SECONDS:-60}"
[[ "$limit" =~ ^([1-9]|[1-5][0-9]|60)$ ]] || limit=60
umask 077
process_start() {
  LC_ALL=C TZ=UTC0 ps -o lstart= -p "$1" 2>/dev/null | tr -d '[:space:]'
}
lock_live() {
  local pid="${1%%:*}" started
  [[ "$pid" =~ ^[1-9][0-9]*$ ]] && kill -0 "$pid" 2>/dev/null || return 1
  # Older scans recorded only the pid. Keep a live owner on a failed probe.
  [ "$1" != "$pid" ] || return 0
  started="$(process_start "$pid")" || return 0
  [ -z "$started" ] || [ "$1" = "$pid:$started" ]
}
identity="$$"
if started="$(process_start "$$")" && [ -n "$started" ]; then
  identity="$$:$started"
fi
work="$(mktemp -d)" || exit 1
state="$work/state"
result="$state/$mode"

# One writer per worktree, including linked checkouts. Only the owner removes its lock.
cleanup() {
  if [ "$(readlink "$state/lock" 2>/dev/null)" = "$identity" ]; then
    rm -f "$state/cache.$$" "$state/lock"
  fi
  rm -rf "$work"
}
trap cleanup EXIT
lock_checkout() {
  local gitdir owner
  gitdir="$(git rev-parse --absolute-git-dir)" || return 1
  mkdir -p "$gitdir/open-work" || return 1
  ln -s "$gitdir/open-work" "$state" || return 1
  while ! ln -s "$identity" "$state/lock" 2>/dev/null; do
    owner="$(readlink "$state/lock")" || continue
    if ! lock_live "$owner" && mkdir "$state/recover" 2>/dev/null; then
      [ "$(readlink "$state/lock")" != "$owner" ] || rm -f "$state/lock"
      rmdir "$state/recover"
    fi
    sleep 0.2
  done
}

# Keep status live. A changed branch or archive tag invalidates the cached branch report.
list_refs() {
  git for-each-ref --format='%(refname) %(objectname) %(committerdate:unix)' \
    refs/heads/ refs/remotes/origin/ refs/tags/archive/ >"$work/refs"
}
key() { { printf '%s\n' "$base" "$LANDED_PCT" "$viewer"; cat "$work/refs"; } | git hash-object --stdin; }
item() { echo "- $1"; }

in_base() {
  local fork pid back tree
  fork="$(git merge-base "$merged_into" "$1" 2>/dev/null)" || return 1
  pid="$(git diff "$fork" "$1" | git patch-id --stable | cut -d' ' -f1)"
  back="$(git diff "$1" "$fork" | git patch-id --stable | cut -d' ' -f1)"  # a revert of it on the base: open again
  [ -n "$pid" ] && grep -qx "$pid" <<<"$base_pids" && ! grep -qx "$back" <<<"$base_pids" && return 0
  tree="$(git merge-tree --write-tree "$merged_into" "$1" 2>/dev/null)" || return 1
  [ "$tree" = "$(git rev-parse "$merged_into^{tree}" 2>/dev/null)" ]
}
# Work that landed as other PRs (split, combined, or reworded since) matches none of the rules above (issue #255).
# Such a branch is listed as likely landed when the base gained most of its added lines since the fork; it
# still shows, so the owner looks before deleting it. Prints the share in percent.
landed_pct() {
  local fork
  fork="$(git merge-base "$merged_into" "$1" 2>/dev/null)" || return 1
  git diff --no-color -U0 "$fork" "$1" 2>/dev/null | awk -v top="" -v fork="$fork" -v base="$merged_into" '
    # q: one shell word in single quotes, so a file name never runs as code.
    function q(s,   out, i, c) {
      out = "\047"
      for (i = 1; i <= length(s); i++) { c = substr(s, i, 1); out = out (c == "\047" ? "\047\\\047\047" : c) }
      return out "\047"
    }
    function trim(s) { gsub(/^[ \t]+|[ \t]+$/, "", s); return s }
    function count(rev, f, into,   cmd, l) {
      cmd = (top == "" ? "git" : "git -C " q(top)) " show " q(rev ":" f) " 2>/dev/null"
      while ((cmd | getline l) > 0) { l = trim(l); if (l != "") into[f, l]++ }
      close(cmd)
    }
    /^\+\+\+ / { file = ($0 == "+++ /dev/null") ? "" : substr($0, 7); next }
    /^\+/ && file != "" { line = trim(substr($0, 2)); if (line != "") { n++; want[file, line]++; files[file] = 1 } }
    END {
      if (n == 0) exit
      # Only lines the base gained since the fork count, each once: a move or a reindent gained nothing.
      for (f in files) { count(fork, f, before); count(base, f, after) }
      for (k in want) { g = after[k] - before[k]; if (g > 0) hit += (want[k] < g ? want[k] : g) }
      printf "%d\n", (100 * hit) / n
    }
  '
}
# A branch the owner looked at and retired (issue #277): a tag archive/<name> on its tip hides it, with no branch
# delete. A new commit moves the tip off the tag, so the branch shows again. Deleting the tag undoes it.
retired() {
  local tag
  tag="$(git rev-parse -q --verify "refs/tags/archive/$2^{commit}" 2>/dev/null)" || return 1
  [ "$tag" = "$(git rev-parse "$1" 2>/dev/null)" ] || return 1
  echo "(retired: branch $2 matches tag archive/$2; a new commit lists it again)"
}
scan() {
  local now cutoff viewer complete=1
  now="$(date +%s)"
  cutoff=$((now - 14*86400))
  [ "$mode" = all ] && cutoff=0
  list_refs || return 1
  if ! viewer="$(gh api user --jq .login 2>/dev/null)" || [ -z "$viewer" ]; then
    complete=0
    viewer=""
    item "open-work incomplete: could not identify GitHub account" >>"$work/open"
  fi
  if [ "$complete" = 1 ] && [ -f "$result" ]; then
    read -r stamp digest < "$result"
    if (( now >= stamp && now - stamp < 600 )) && [ "$digest" = "$(key)" ]; then
      tail -n +2 "$result" >"$work/report"
      return
    fi
  fi
  if git remote get-url origin >/dev/null 2>&1; then
    if git fetch -q origin 2>/dev/null; then
      list_refs || return 1
    else
      complete=0
      item "open-work incomplete: could not fetch origin" >>"$work/open"
    fi
  fi
  merged_into="refs/remotes/origin/$base"
  git rev-parse -q --verify "$merged_into" >/dev/null || merged_into="refs/heads/$base"
  if ! gh pr list --state all --limit 5000 --json state,headRefOid,headRefName,number,isDraft,title,baseRefName,author \
    --jq '.[] | [.state,.headRefOid,.headRefName,.number,.isDraft,.title,.baseRefName,.author.login] | @tsv' >"$work/prs" 2>/dev/null; then
    complete=0
    : >"$work/prs"
    item "open-work incomplete: could not list pull requests" >>"$work/open"
  fi

  # Match the exact tip, never a reused branch name. Read even an empty PR file correctly.
  awk -v viewer="$viewer" -v cutoff="$cutoff" -v base="$base" -v open="$work/open" '
    FILENAME == ARGV[1] {
      split($0, p, "\t")
      if (p[1] == "OPEN") {
        active[p[2]]=1
        if (viewer=="" || p[8]!=viewer) next
        printf "- PR #%s (%s%s): %s\n", p[4], p[3], (p[5]=="true" ? ", draft" : ""), p[6] >> open
      } else if (p[1]=="MERGED" && p[7]==base) done[p[2]]=1
      else if (p[1]=="CLOSED") closed[p[2],p[3]]=p[4]
      next
    }
    /^refs\/remotes\/origin\// { upstream[substr($1,length("refs/remotes/origin/")+1)]=$2 }
    /^refs\/tags\// { archived[substr($1,length("refs/tags/archive/")+1)]=1; next }
    $3 < cutoff { next }
    {
      name=$1
      remote=sub(/^refs\/remotes\/origin\//,"",name)
      if (!remote) sub(/^refs\/heads\//,"",name)
      if (remote && (name==base || name=="HEAD")) next
      if (($2 in done) && !($2 in active)) next
      names[++n]=name; tips[n]=$2; rem[n]=remote
    }
    END {
      for (i=1;i<=n;i++) {
        name=names[i]
        if (!rem[i] && (name in upstream) && upstream[name]==tips[i]) continue
        # Flag closed work in bulk. Only a merge into this base proves it landed.
        if (((tips[i],name) in closed) && !(name in archived) && !(tips[i] in active)) {
          printf "- branch %s: PR #%s closed without merge, check before retiring\n", name, closed[tips[i],name] >> open
          continue
        }
        print (rem[i] ? "remote" : (name in upstream ? "unpushed" : "local")), name
      }
    }' "$work/prs" "$work/refs" >"$work/todo" || return 1
  if [ -s "$work/todo" ]; then
    base_pids="$(git log -p --no-merges --format='commit %H' -n 1000 "$merged_into" 2>/dev/null | git patch-id --stable | cut -d' ' -f1)"
    branches >"$work/report"
  fi
  cat "$work/open" >>"$work/report"
  [ "$complete" = 1 ] || return 0
  { echo "$now $(key)"; cat "$work/report"; } >"$state/cache.$$"
  mv "$state/cache.$$" "$result"
}

branches() {
  local kind name branch against ahead pct what listed=" " index=0
  while read -r kind name; do
    index=$((index+1))
    echo "$index" >"$work/current"
    branch="refs/heads/$name"
    against="$merged_into"
    case "$kind" in
      remote)
        case "$listed" in *" $name "*) continue ;; esac
        branch="refs/remotes/origin/$name" ;;
      unpushed) against="refs/remotes/origin/$name" ;;
    esac
    ahead="$(git rev-list --count "$against..$branch" 2>/dev/null)" || continue
    [ "$ahead" != 0 ] || continue
    if ! retired "$branch" "$name"; then
      in_base "$branch" && continue
      pct=""
      [ "$kind" = unpushed ] || pct="$(landed_pct "$branch")"
      if [ -n "$pct" ] && [ "$pct" -ge "$LANDED_PCT" ]; then
        what="likely landed ($pct% of its added lines are on $base): look, then delete the branch"
      elif [ "$kind" = unpushed ]; then
        what="$ahead unpushed commit(s)"
      else
        what="$ahead commit(s) not in $base"
        if [ "$kind" = local ]; then
          what="$what, never pushed (if its work landed elsewhere, retire it: git tag archive/$name $name)"
        fi
      fi
      item "branch $name: $what"
    fi
    listed="$listed$name "
  done <"$work/todo"
}

# Separate process groups let the deadline stop a hung fetch, gh or patch pipeline too.
: >"$work/open"
: >"$work/report"
set -m
(
  set +m
  lock_checkout || exit 1
  status="$(git status --porcelain 2>/dev/null)"
  if [ -n "$status" ]; then
    item "uncommitted changes on $(git branch --show-current): $(wc -l <<<"$status" | tr -d ' ') file(s)" >"$work/status"
  fi
  scan
) &
worker=$!
( set +m; sleep "$limit"; kill -KILL -- "-$worker" 2>/dev/null ) &
timer=$!
set +m
trap 'kill -KILL -- "-$worker" "-$timer" 2>/dev/null; exit 1' HUP INT TERM
if ! wait "$worker" 2>/dev/null; then
  if [ -f "$work/todo" ]; then
    total="$(wc -l <"$work/todo")"
    current=1
    read -r current 2>/dev/null <"$work/current" || current=1
    left=$((total-current+1))
  elif [ -f "$work/refs" ]; then
    left="$(awk '!/^refs\/tags\// {n++} END {print n+0}' "$work/refs")"
  else
    left=unknown
  fi
  cat "$work/open" >>"$work/report"
  item "open-work incomplete: $left branches not read" >>"$work/report"
fi
# One group: the shell can report the ended timer after either command.
{ kill -KILL -- "-$timer"; wait "$timer"; } 2>/dev/null || true
trap - HUP INT TERM
[ ! -s "$work/status" ] || cat "$work/status"
cat "$work/report"
if [ -s "$work/status" ] || grep -q '^- ' "$work/report"; then
  echo "-> continue these before starting a new task (finish, or wrap up into a draft PR)"
else
  echo "none"
fi
