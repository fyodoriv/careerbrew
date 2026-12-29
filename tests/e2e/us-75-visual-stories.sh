#!/usr/bin/env bash
# e2e: weight: 184  (usual seconds on a hosted runner; scripts/e2e.sh E2E_SHARD)
# US-75: every story with web views has approved pictures of its key screens, at desktop and phone width, and the gate
# compares each screen with them on the synthetic seed with the clock pinned (web/playwright.visual.config.ts).
source "$(dirname "$0")/lib.sh"
browser_story  # own port and output folder: browser stories run in parallel
cd "$ROOT/web"
platform="$(node -p process.platform)"
# The linux pictures are the only approved set: the hosted Linux runner draws and compares them (docs/web.md, "Visual
# tests"). -quit, not a pipe into grep -q: under pipefail a closed pipe reads as "no pictures".
[ -n "$(find visual/__screenshots__ -name '*-linux.png' -print -quit)" ] || fail "approved linux pictures exist"
[ -z "$(find visual/__screenshots__ -name '*.png' ! -name '*-linux.png' -print -quit)" ] || fail "no picture of another platform is kept (only *-linux.png)"

# The story checker: a story with web views has a visual test and each picture it names at both widths.
check_stories="$(xtask_tool check-stories)"
out="$(cd "$ROOT" && "$check_stories")" || { echo "$out"; fail "every story with web views has its pictures"; }
expect "$out" "with web views and pictures, 0 problem(s)" "check-stories counts the stories with pictures"

total="$(pw_total visual -c playwright.visual.config.ts)"
[ "${total:-0}" -ge 90 ] || fail "Playwright lists every visual test at both widths (got: ${total:-none})"
# The pictures are compared, with no pixel of slack, only where they are drawn: the hosted Linux runner, which sets
# CAREERBREW_VISUAL_PICTURES=hosted (docs/ci.md). A Linux machine of your own has other fonts than the runner.
if [ "$platform" != linux ]; then
  # Off Linux the config refuses to run (or redraw) the pictures, so a Mac can never overwrite them.
  out="$(env -u CAREERBREW_HOME -u CAREERBREW_PUBLIC_CARDS npx playwright test -c playwright.visual.config.ts us-24-day-next --reporter=line 2>&1)" && {
    echo "$out"
    fail "a visual run off Linux stops before it compares or draws a picture"
  }
  expect "$out" "on the hosted runner only, not on $platform" "the refusal names the hosted drawing run"
  echo "skip US-75 pictures: the linux pictures are compared on the hosted Linux runner only ($total visual tests listed on $platform)"
  exit 0
fi
if [ "${CAREERBREW_VISUAL_PICTURES:-}" != hosted ]; then
  echo "skip US-75 pictures: this Linux machine is not the hosted runner (CAREERBREW_VISUAL_PICTURES=${CAREERBREW_VISUAL_PICTURES:-unset}; $total visual tests listed, none compared)"
  exit 0
fi
out="$(env -u CAREERBREW_HOME -u CAREERBREW_PUBLIC_CARDS npx playwright test -c playwright.visual.config.ts --reporter=line 2>&1)" || {
  echo "$out"
  fail "every screen matches its approved picture (a change on purpose: redraw with the visual-pictures.yml run, then open each picture: docs/web.md, Linux pictures)"
}
expect "$out" "$total passed" "every visual test ran and passed"
refute "$out" "skipped" "no visual test is skipped"
refute "$out" "flaky" "no visual test passed only on a retry"

# Error case: a picture that differs, and one that is missing, each fail the run, and the run writes no picture.
pictures="$SCRATCH/pictures/us-24-day-next.spec.ts"
mkdir -p "$pictures"
cp "visual/__screenshots__/us-24-day-next.spec.ts/next-step-phone-linux.png" "$pictures/next-step-desktop-linux.png"
out="$(env -u CAREERBREW_HOME -u CAREERBREW_PUBLIC_CARDS VISUAL_SNAPSHOTS="$SCRATCH/pictures" npx playwright test -c playwright.visual.config.ts us-24-day-next --reporter=line 2>&1)" && {
  echo "$out"
  fail "a screen that differs from its picture fails the run"
}
expect "$out" "2 failed" "the changed picture (desktop) and the missing one (phone) both fail"
expect "$out" "next-step-phone-linux.png" "the missing picture is named"
cmp -s "$pictures/next-step-desktop-linux.png" "visual/__screenshots__/us-24-day-next.spec.ts/next-step-phone-linux.png" || fail "a failed run never rewrites a picture"
[ ! -e "$pictures/next-step-phone-linux.png" ] || fail "a failed run never writes a missing picture"
echo "ok US-75 visual stories ($total visual tests on $platform)"
