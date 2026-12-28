#!/usr/bin/env bash
# US-126: careerbrew wraps career-ops. A fake career-ops release (made here) and fake git, node and npm
# stand in for the network: install checks the pinned commit, run passes the script to npm on the
# careerbrew data root, install and mode point the checkout at the data root, mode prints a prompt file (onboarding too: it writes portals.yml), coverage maps every feature, and posting scripts are refused.
source "$(dirname "$0")/lib.sh"
cb init >/dev/null
PIN="$(awk '/^commit:/ {print $2}' "$ROOT/config/career-ops.yaml")"
S="$(cd "$SCRATCH" && pwd)"  # macOS TMPDIR ends in /, so $SCRATCH has a //
FAKE="$S/bin"; CODE="$S/career-ops-code"; LOG="$S/calls.log"
mkdir -p "$FAKE"
cat >"$FAKE/node" <<'SH'
#!/usr/bin/env bash
echo "v22.13.0"
SH
cat >"$FAKE/git" <<SH
#!/usr/bin/env bash
case "\$*" in
  *" init "*|*" init") mkdir -p "\$2/.git" ;;  # like git init: ops status reads HEAD only in a git checkout
  *checkout*) d="\$2"; mkdir -p "\$d/modes/regional"; echo '{"scripts":{"scan":"node scan.mjs"}}' >"\$d/package.json"; echo "# Mode: oferta" >"\$d/modes/oferta.md"; echo "# First-run onboarding" >"\$d/modes/_onboarding.md"; echo "# shared" >"\$d/modes/_shared.md"; echo "checkout \$*" >>"$LOG" ;;
  *fetch*) echo "fetch \$*" >>"$LOG" ;;
  *rev-parse*) echo "\${GIT_FAKE_HEAD:-$PIN}" ;;
esac
SH
cat >"$FAKE/npm" <<SH
#!/usr/bin/env bash
echo "npm \$* root=\$CAREER_OPS_ROOT cwd=\$PWD" >>"$LOG"
# career-ops's scan --json receipt (synthetic): one board failed, so it exits 2 like the real scan.
case "\$*" in *"--json"*) echo "Scanning..."; echo '{"version":"careerops.scan.receipt@1","scanned":4,"found":20,"filtered":15,"duplicates":2,"added":3,"added_urls":["https://jobs.example.com/e2e-1"],"errors":[{"company":"ExampleCo","error":"HTTP 429"}],"failed_boards":[{"company":"ExampleCo","reason":"rate limit","kind":"http"}]}'; exit 2 ;; esac
SH
chmod +x "$FAKE"/*
export PATH="$FAKE:$PATH" CAREERBREW_CAREER_OPS_DIR="$CODE"

# 1. Coverage: every feature of the pinned release is mapped; the last line says so.
cov="$(cb ops coverage)" || fail "coverage of the pinned list must exit 0"
expect "$cov" "0 unmapped" "every pinned feature is mapped"

# 2. Before install: status says how to install, and run refuses.
st="$(cb ops status || true)"
expect "$st" "not installed" "status before install"
expect "$st" "next: careerbrew ops install" "status names the next step"
out="$(cb ops run scan 2>&1 || true)"
expect "$out" "run \`careerbrew ops install\`" "run before install says how to install"

# 3. Install: fetches the pinned commit, installs npm packages, turns off the community asks.
cb ops install >/dev/null
expect "$(cat "$LOG")" "origin $PIN" "install fetches the pinned commit"
expect "$(cat "$LOG")" "npm install" "install runs npm install"
[ -f "$CAREERBREW_HOME/career-ops/data/.community-asks/off" ] || fail "the community asks are off"
# career-ops reads this marker when an agent's shell has no CAREER_OPS_ROOT (issue #714).
# /var is a link to /private/var, and npm sees the resolved working folder.
root_dir="$(cd "$CAREERBREW_HOME" && pwd)/career-ops"; code_dir="$(cd "$CODE" && pwd -P)"
expect "$(cat "$CODE/.career-ops-data")" "$root_dir" "install points the checkout at the data root"
expect "$(cb ops status)" "installed" "status after install"

# 4. Run: npm gets the script, on the careerbrew data root, in the career-ops checkout.
cb ops run scan -- --dry-run
expect "$(tail -n1 "$LOG")" "npm run --silent scan -- --dry-run root=$root_dir cwd=$code_dir" "run passes the script and the data root"

# 5. Mode: prints the prompt file an agent follows, and repairs a missing data-root marker.
rm "$CODE/.career-ops-data"
expect "$(cb ops mode oferta)" "$CODE/modes/oferta.md" "mode prints its prompt file"
expect "$(cat "$CODE/.career-ops-data")" "$root_dir" "mode restores the data-root marker"

# 5b. Onboarding (issue #713): a fresh install has no portals.yml, so the first scan would fail;
# the onboarding mode is reachable and names the data root its writer puts portals.yml in.
[ ! -e "$CAREERBREW_HOME/career-ops/portals.yml" ] || fail "a fresh install has no portals.yml"
out="$(cb ops mode onboarding)"
expect "$out" "$CODE/modes/_onboarding.md" "onboarding prints upstream's first-run mode"
expect "$out" "sends every write to $root_dir" "onboarding names the data root for portals.yml"
out="$(cb ops mode _shared 2>&1 || true)"
expect "$out" "not a career-ops mode" "shared context is not a mode"

# 6. Refusals: posting scripts, unknown scripts, and a checkout at another commit.
out="$(cb ops run star 2>&1 || true)"
expect "$out" "never posts for you" "star is refused"
out="$(cb ops run no-such 2>&1 || true)"
expect "$out" "not a career-ops script" "an unknown script is refused"
out="$(GIT_FAKE_HEAD=0000000000000000000000000000000000000000 cb ops install 2>&1 || true)"
expect "$out" "not the pinned" "a checkout at another commit is refused"

# 7. Drift: a checkout with a new feature fails coverage and names it.
NEW="$SCRATCH/newer"; mkdir -p "$NEW/modes"; echo '{"scripts":{"brand-new":"node x.mjs"}}' >"$NEW/package.json"
out="$(cb ops coverage --checkout "$NEW" || true)"
expect "$out" "unmapped  script:brand-new" "a new upstream feature is reported"

# 8. Extra: levels.fyi pay bands for career-ops's offer modes, on a recorded synthetic reply (issue #317).
# Pay by level needs the user's own levels.fyi sign-in; the token here is a synthetic stand-in.
out="$(cb jobs levels ExampleCo --token env:CB_LEVELS_TOKEN || true)"
expect "$out" "careerbrew secret set levels-fyi" "error case: no sign-in asks for one and calls nothing"
out="$(CAREERBREW_HTTP_FIXTURES="$FIX/http" CB_LEVELS_TOKEN=e2e-synthetic-token cb jobs levels ExampleCo --token env:CB_LEVELS_TOKEN)"
expect "$out" "E5 Staff Engineer: 410,000 USD a year" "a company's level pay is fetched and shown"
expect "$(cb jobs levels)" "exampleco (united-states, software-engineer)" "saved bands show with no call"
# A fake Keychain with no sign-in (issue #414): revoke has nothing to do, and the real Keychain stays untouched.
printf '#!/usr/bin/env bash\nexit 44\n' >"$FAKE/security"; chmod +x "$FAKE/security"
out="$(cb jobs levels-sign-in --revoke 2>&1)" || fail "revoke with no sign-in: $out"
expect "$out" "not signed in" "revoke with no sign-in says so and calls nothing"

# 9. Daily scan (issue #644): off by default; turned on, the watcher runs the scan once a day and status shows its counts.
expect "$(cb ops status)" "daily scan: off" "the daily scan is off by default"
out="$(cb config set jobs_scan_daily true 2>&1)" || fail "config set jobs_scan_daily: $out"
out="$(cb day watch once 2>&1)" || fail "first watcher cycle: $out"
out="$(cb day watch once 2>&1)" || fail "second watcher cycle: $out"
[ "$(grep -cF -- "scan -- --json" "$LOG")" = 1 ] || fail "the daily scan runs once a day: $(cat "$LOG")"
st="$(cb ops status 2>&1)" || fail "ops status after the scan: $st"
expect "$st" "daily scan: on" "status says the daily scan is on"
expect "$st" "ok: 3 new posting(s) passed the filters" "status shows the last scan's new postings"
expect "$st" "last 7 days: 1 ok, 0 failed" "status counts the ok days"
refute "$(data_cat jobs/daily-scan.json)" "example.com" "the scan record keeps no URL"
event_seen jobs.scan.daily

event_seen cli.run
echo "PASS US-126"
