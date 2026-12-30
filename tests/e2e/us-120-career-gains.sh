#!/usr/bin/env bash
# US-120: career gains the owner's tools caused, confirmed by 3 blind judges; the measure of the /indie enabler bets.
# Synthetic data only; the --how text is a canary that must never print, reach a judge, or reach the event log.
source "$(dirname "$0")/lib.sh"
export CAREERBREW_NOW="2026-12-10T10:00+00:00"
cb init >/dev/null
HOW="CANARY-GAIN-HOW-117"
PR="https://github.com/example/agentbrew/pull/12"

# The model answers come from fixtures made here: one file per answer, swapped between rounds.
FX="$SCRATCH/fx"
mkdir -p "$FX/localhost:11434"
answer() { printf '{"choices":[{"message":{"content":"VERDICT: %s\\nCITE: %s\\nREASON: synthetic."}}]}' "$1" "$2" >"$FX/localhost:11434/v1_chat_completions.json"; }

# 1. No gains yet: the measure prints 0 on its last line.
out="$(cb career gains --tool agentbrew --confirmed --since 2026-12-01)"
expect "$(tail -n1 <<<"$out")" "0" "no gains: the last line is 0"

# 2. Add a gain: saved encrypted, the how text stays out of the output.
add="$(cb career gain add --stage reply --tool agentbrew --how "$HOW" --evidence "$PR" --spend-usd 80 --day 2026-12-09)"
expect "$add" "gain g001 added: agentbrew reply on 2026-12-09" "the gain is added"
expect "$(data_cat career/gains.jsonl)" "$HOW" "the how text is saved in the private data"
refute "$(cat "$CAREERBREW_HOME/career/gains.jsonl")" "$HOW" "the ledger is encrypted at rest"

# 3. No model: the round does not count.
nomodel="$(cb career gain judge g001)"
expect "$nomodel" "g001: no-model after 0 round(s)" "no model answered: no round counted"

# 4. Three judges say caused and cite the PR: confirmed, and the measure counts it.
answer caused "$PR"
judged="$(CAREERBREW_LLM=on CAREERBREW_HTTP_FIXTURES="$FX" cb career gain judge g001)"
expect "$judged" "g001: confirmed after 1 round(s): caused 3, helped 0, no 0, cited 3" "2 of 3 caused with a citation confirms"
expect "$(tail -n1 <<<"$(cb career gains --tool agentbrew --confirmed --since 2026-12-01)")" "1" "the measure counts the confirmed gain"
expect "$(tail -n1 <<<"$(cb career gains --tool careerbrew --confirmed --since 2026-12-01)")" "0" "another tool's measure is unchanged"
expect "$(tail -n1 <<<"$(cb career gains --tool agentbrew --confirmed --since 2026-12-10)")" "0" "--since leaves out an earlier gain"

# 5. Judges say helped but cite nothing: two rounds, then unconfirmed with a task in the inbox.
ev="event:career.gain@$(grep -m1 '"event": "career.gain"' "$CAREERBREW_HOME/logs/events.jsonl" | sed 's/.*"ts": "\([^"]*\)".*/\1/')"
cb career gain add --stage screen --tool dotfiles --how "$HOW" --evidence "$ev" --spend-usd 80 >/dev/null
answer helped none
r1="$(CAREERBREW_LLM=on CAREERBREW_HTTP_FIXTURES="$FX" cb career gain judge g002)"
expect "$r1" "g002: pending after 1 round(s)" "an uncited helped is not a confirmation"
r2="$(CAREERBREW_LLM=on CAREERBREW_HTTP_FIXTURES="$FX" cb career gain judge g002 --json)"
expect "$r2" '"result": "unconfirmed"' "after 2 rounds the gain stays unconfirmed"
expect "$(cb career gains --json)" '"task": "t001"' "a task waits in the inbox"
expect "$(cb career gain judge g002)" "g002: unconfirmed" "a final gain is not judged again"

# 6. The budget check: over the baseline pace or over $100 is rejected before any model call.
cb jobs hours 9 --kind apply --date 2026-12-08 >/dev/null
cb career gain add --stage screen --tool tasks-md --how "$HOW" --evidence "$PR" --spend-usd 80 --day 2026-12-08 >/dev/null
expect "$(cb career gain judge g003)" "g003: rejected after 1 round(s); hours over (9 of 6 h a week)" "more job-search hours: rejected"
cb career gain add --stage offer --tool careerbrew --how "$HOW" --evidence "$PR" --spend-usd 150 --day 2026-12-01 >/dev/null
expect "$(cb career gain judge g004)" "spend over \$100" "more spend: rejected"

# 7. Refusals record nothing.
expect "$(cb career gain add --stage reply --tool agentbrew --how x --evidence not-a-pointer --spend-usd 1 2>&1 || true)" "the evidence is a public PR or commit URL" "error case: a bad pointer"
expect "$(cb career gain add --stage reply --tool agentbrew --how x --evidence event:cli.run@2020-01-01T00:00:00Z --spend-usd 1 2>&1 || true)" "no such event" "error case: an event that does not exist"
expect "$(cb career gain add --stage hired --tool agentbrew --how x --evidence "$PR" --spend-usd 1 2>&1 || true)" "invalid choice" "error case: an unknown stage"
expect "$(tail -n1 <<<"$(cb career gains)")" "4" "a refused gain records nothing"

# 7b. A new enabler bet needs no code change: its VISION.md describes it.
synth="$SCRATCH/synth-tool"
mkdir -p "$synth"
printf '# Synth\n\nA synthetic tool.\n' >"$synth/VISION.md"
printf 'bets:\n  synth-tool:\n    state: candidate\n    kind: enabler\n    path: %s\n' "$synth" | data_write indie/bets.yaml
cb career gain add --stage reply --tool synth-tool --how "$HOW" --evidence "$PR" --spend-usd 80 --day 2026-12-07 >/dev/null
answer caused "$PR"
expect "$(CAREERBREW_LLM=on CAREERBREW_HTTP_FIXTURES="$FX" cb career gain judge g005)" "g005: confirmed" "a new enabler bet is judged"
expect "$(tail -n1 <<<"$(cb career gains --tool synth-tool --confirmed)")" "1" "and measured"
rm "$synth/VISION.md"
cb career gain add --stage screen --tool synth-tool --how "$HOW" --evidence "$PR" --spend-usd 80 --day 2026-12-07 >/dev/null
cb career gain add --stage screen --tool agentbrew --how "$HOW" --evidence "$PR" --spend-usd 80 --day 2026-12-07 >/dev/null
batch="$(CAREERBREW_LLM=on CAREERBREW_HTTP_FIXTURES="$FX" cb career gain judge || true)"
expect "$batch" "not judged" "error case: a tool with no description is named"
expect "$batch" "g007: confirmed" "and the other gains are still judged"
expect "$(cb career gains --tool nobody 2>&1 || true)" "invalid choice" "error case: an unknown tool"

# 8. Privacy: the how text never prints and never reaches the event log.
refute "$add$nomodel$judged$r1$r2$(cb career gains --json)" "$HOW" "privacy: the how text never prints"
refute "$(cat "$CAREERBREW_HOME/logs/events.jsonl")" "$HOW" "privacy: the how text never reaches the event log"

# 9. A corporate-role machine refuses these commands.
corp="$SCRATCH/corp"
mkdir -p "$corp"
CAREERBREW_HOME="$corp" cb init >/dev/null
CAREERBREW_HOME="$corp" cb machine set corporate >/dev/null
expect "$(CAREERBREW_HOME="$corp" cb career gains 2>&1 || true)" "corporate" "error case: refused on a corporate machine"

event_seen career.gain
event_seen career.judge
echo "ok US-120"
