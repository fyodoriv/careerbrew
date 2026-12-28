#!/usr/bin/env bash
# US-40: rehearse docs/corporate-machine.md end to end on a synthetic org, and reach full readiness.
source "$(dirname "$0")/lib.sh"
source "$(dirname "$0")/zz-probe.sh"
# Random synthetic names: a fixed name would sit in a tracked file and fail the repo-term check.
letters="$(od -An -N8 -tx1 /dev/urandom | tr -d ' \n' | tr '0-9a-f' 'a-p')"
org="Zq${letters:0:8}"
# 1. Get the code: option B, a git bundle, then block pushes.
git -C "$ROOT" bundle create "$SCRATCH/careerbrew.bundle" main >"$SCRATCH/bundle.log" 2>&1 || { cat "$SCRATCH/bundle.log"; fail "bundle create works"; }
git -c advice.detachedHead=false clone -q "$SCRATCH/careerbrew.bundle" "$SCRATCH/clone" || {
  git version; cat "$SCRATCH/bundle.log"; git -C "$ROOT" bundle verify "$SCRATCH/careerbrew.bundle" 2>&1 | tail -5
  fail "bundle clone works"
}
git -C "$SCRATCH/clone" remote set-url --push origin no-push-from-corporate
expect "$(git -C "$SCRATCH/clone" remote get-url --push origin)" "no-push-from-corporate" "pushes blocked"
# 2. Install with the corporate role (run from this checkout: the clone has no venv).
out="$(cd "$ROOT" && CAREERBREW_BIN="$NATIVE" SETUP_SKIP_DEPS=1 scripts/install.sh --role corporate --label work-laptop)"
expect "$out" "role: corporate" "corporate role set"
expect "$(cb machine ready 2>&1 || true)" "machine-ready: blocked: " "error case: a fresh install is not ready yet"
expect "$(cb report latest)" "-> fix: " "and its page says why, with each fix"
# Data files are encrypted at rest; the runbook uses `careerbrew data edit` (it needs a terminal), so the
# rehearsal edits through the same store careerbrew reads.
set_data() { # set_data <file> <key=value>...: top-level text fields
  local file="$1" text pair
  shift
  text="$(data_cat "$file" | grep -v '^{}$' || true)"
  for pair in "$@"; do
    text="$(grep -v "^${pair%%=*}:" <<<"$text" || true)"
    text="$text"$'\n'"${pair%%=*}: '${pair#*=}'"
  done
  printf '%s\n' "$text" | data_write "$file"
}
set_data profile.yaml "name=$CANARY_PERSON" "employer=$CANARY_EMPLOYER"
# 3. Build the company plugin and fill it.
plug="$SCRATCH/plugins/careerbrew-org"
cb plugin new "$org Corp" --dir "$plug" --connect jira,github --jira-url https://jira.$org.example.com --github-user me --no-prompt >/dev/null
expect "$(cb report latest)" "careerbrew secret set careerbrew.p-" "token commands listed for the owner to run"
ladder="$(ls "$plug"/ladders/*.yaml | head -1)"
# Real level names and expectations, as the research step would write them.
yq -i '.levels |= map(sub("^mid$", "L4") | sub("^senior$", "L5") | sub("^staff$", "L6"))
  | .competencies[].expect |= with_entries(.key |= (sub("^mid$", "L4") | sub("^senior$", "L5") | sub("^staff$", "L6")))
  | .competencies[] |= (.how_to_close = "Synthetic rehearsal guidance for " + .name)' "$ladder"
printf '%s-codename\n%s-internal.example.com\n' "$org" "$org" >> "$plug/sensitive-terms.txt"
level="$(yq '.levels[1]' "$ladder")"
[ "$level" = L5 ] || fail "the ladder has the stand-in levels (got: $level)"
set_data settings.yaml "target_level=$level"
git -C "$plug" add -A && git -C "$plug" -c user.name=t -c user.email=t@example.com commit -qm "feat: company plugin"
cb plugin refresh >/dev/null
# 5. Prove it.
HOME="$CAREERBREW_CLIENT_HOME" spy "$NATIVE" machine ready
t=${EPOCHREALTIME}; (cd "$SCRATCH/clone" && HOME="$CAREERBREW_CLIENT_HOME" "$NATIVE" privacy scan 2>&1 | tail -3 | sed "s/^/trace us-40 scan: /" >&2) || true
echo "trace us-40 privacy scan took $(awk -v a="$t" -v b="$EPOCHREALTIME" 'BEGIN{print b-a}') s; files $(git -C "$ROOT" ls-files | wc -l) bytes $(cd "$ROOT" && git ls-files -z | xargs -0 cat | wc -c); terms $(cat "$plug"/sensitive-terms.txt | awk '!/^#/ && NF {print length($0)}' | tr '\n' ' ')" >&2
ready="$(cb machine ready 2>&1)" || { printf '%s\n' "$ready" >&2; cb report latest >&2; fail "machine ready exits 0"; }
expect "$ready" "machine-ready: ok: " "no failing readiness check"
total="$(printf '%s' "$ready" | sed -n 's/.*corporate readiness: \([0-9]*\)\/\([0-9]*\).*/\1 \2/p')"
[ -n "$total" ] && [ "${total% *}" = "${total#* }" ] || fail "readiness is N/N (got: $total)"
refute "$ready" "$org" "company name redacted from output"
expect "$(cb jobs strategy 2>&1 || true)" "personal-only" "job hunt blocked on the corporate machine"
# 5. The runbook's push block passes the checkup (issue #13).
HOME="$CAREERBREW_CLIENT_HOME" CAREERBREW_REPO_DIR="$SCRATCH/clone" spy "$NATIVE" checkup --offline
CAREERBREW_REPO_DIR="$SCRATCH/clone" cb checkup --offline >/dev/null 2>&1 || { cb report latest >&2; fail "checkup --offline passes on a runbook clone"; }
expect "$(cb report latest)" "done     pull-only clone" "runbook push block accepted"
echo "ok US-40 corporate rehearsal (readiness ${total% *}/${total#* })"
