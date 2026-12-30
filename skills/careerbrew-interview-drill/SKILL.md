---
name: careerbrew-interview-drill
description: Grade answers and review flashcards. Use when the user says "mock interview", "practice", "drill" or "quiz me". Don't use for project quizzes or a company preparation plan.
---

# Interview drill

First, load `careerbrew-best-practices` (privacy, sources, machine role, never send, measure, iterate).

Stop on a corporate-role machine. Answer quick factual questions directly. Route company selection to `careerbrew-job-hunt`. Use spaced repetition (FSRS) and binary criteria for practice.

1. `careerbrew drill next --json`. In `learn` mode, teach the lesson first in 3–5 sentences.
2. Ask the question. Set a timer: coding 25 min, system design 35 min, behavioral 5 min.
3. **Withhold the solution** until the user has made a real attempt. Hints come in tiers: nudge, then approach, then solution, and only on request.
4. Grade each rubric criterion as met or not, quoting the part of the answer that shows it. Then run `careerbrew drill answer <id> --met <ids> --seconds <n>`.
5. Give the feedback lines and one concrete drill for the weakest missed criterion.
6. Every 5 attempts, run `careerbrew drill progress` and show the readiness trend.

For the user alone at a terminal: `careerbrew drill session`.

For every coding exercise use Interview Vim in the app running /work. Follow `docs/work-desktop.md` in the Careerbrew checkout. Run `node "$(careerbrew where)/web/src/desktop/work.ts" exercise` for a Teach exercise or use its `practice` option for another drill. Wait for the owner's submission.

## Voice practice

The user answers out loud; careerbrew transcribes on this machine and grades by the rubric.

1. Check `careerbrew config` for `stt_command` or `stt_model`. If both are empty, give the setup line (`brew install whisper-cpp`, download a ggml model, `careerbrew config set stt_model <file>`). If only the model is set, check `command -v whisper-cli` and check that the model file exists. For a missing executable, fix PATH or install with `brew install whisper-cpp`. For browser recordings, explain that ffmpeg converts them to WAV (`brew install ffmpeg` on macOS). A command that reads the recording directly can skip conversion. Offer `--text` while setup is incomplete. Never suggest a hosted speech API.
2. `careerbrew drill speak <id> --audio <file> [--aloud]` (or `--text "<answer>"` when there is no microphone).
3. Show the transcript, then the proposed criteria and feedback lines. `drill speak` records nothing: the keyword grader is a first pass (it skips negated cues, but it can still miss a paraphrase). Ask the user which criteria they really met, then record their choice with the `drill answer <id> --met <ids>` line it printed, changed to match.
4. In the web app: Interviews → Practice by voice. The user ticks the criteria they met and presses Record grade.

## Flashcards

For short facts and concepts, use cards instead of rubric drills (see `docs/practice.md`):

1. Read the queue from `.cards` in `careerbrew cards next --json`. Expect due reviews first, then today's new cards, mixed by topic.
2. Ask the question and **wait for the user's answer** before you show the card's answer.
3. After recall, run `careerbrew cards next --answer <id>` and show the saved answer and any explanation. Let the user grade: again, hard, good, easy. Then `careerbrew cards grade <id> <rating>`.
4. If a card becomes a leech, help the user rewrite it smaller (one fact per card), then `careerbrew cards unsuspend <id>`.
5. The user alone: the web Practice view, or `careerbrew cards review`.

<!-- careerbrew:dual-host-shared-memory -->
## Agent host contract

Use `careerbrew where` to locate this source checkout, then read
`docs/agent-hosts.md` before this workflow. Both Claude Code and ChatGPT Work/Codex
use its native-control/sequential fallback and shared-memory bootstrap, search
and session-record rules. Keep career records local under the plugin privacy policy.

## Iterate

Append one dated line to `skills/careerbrew-interview-drill/LESSONS.md`: what worked, what failed, and why. If the behavior should change, update this skill and add a case in `evals/cases/`.
