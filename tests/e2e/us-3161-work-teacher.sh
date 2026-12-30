#!/usr/bin/env bash
# US-3161: an opt-in growth lesson waits for the learner.
source "$(dirname "$0")/lib.sh"
unset ORCA_AGENT_SESSION_ID ORCA_TERMINAL_HANDLE
export CLAUDE_CONFIG_DIR="$SCRATCH/teacher"
growth_home
expect "$(cb work teacher)" "goals set" "the person chooses a goal"
cb goals set "Grow" --kind grow --topics "ai engineering" --minutes 30 >/dev/null
out="$(cb work teacher)"
expect "$out" "15 minutes" "the lesson fits the growth budget"
expect "$out" "claude --session-id" "without Orca the person gets a command"
refute "$out" "interview" "general subjects at work"
expect "$(cb work teacher)" "No lesson chat was opened" "a manual command is not an open terminal"
expect "$(cb work teacher --grade confirmed)" "Lesson still open" "a flag cannot answer"
echo "ok US-3161 daily teacher"
