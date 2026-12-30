---
name: careerbrew-ai-lessons
description: Teach a short AI lesson tied to today's work. Use when asked to "teach me AI engineering" or for "/work teach", "/work lesson" or "today's AI lesson". Don't use to fix the teacher.
---

# AI lessons

First, load `careerbrew-best-practices` (privacy, sources, machine role, never send, measure, iterate).

Use the open lesson lane for a goal the person set. Send content fixes to `careerbrew-teacher` and interview practice to `careerbrew-interview-drill`.

Run careerbrew from anywhere as `careerbrew …`.

## Start

1. Read `growth` from `careerbrew day run --json`.
2. `growth.goal` is null: offer `growth.suggest` in one line and stop. Only the person sets a goal, in their own terminal.
3. If `growth.lane` is null, there is no AI lesson now. The growth goal does not teach AI engineering or another study goal comes first. Give the reason in one line and name the leading goal if the output identifies it. If the reason is unclear, say only that no AI lesson is available now. Stop without starting a lesson.
4. `lane.state` is `done for today`: say so and stop. The person can raise the minutes with their own `careerbrew goals set` command.

## One session a day

Follow **Lanes** in `commands/work.md`. For a review card, ask first. Keep the reference hidden until the learner answers, then check and teach. For a new topic, teach one example before asking the printed question.
Stop after asking. Never poll. The person can say "teach me Rust ownership" or "10 minutes".
Pass that sentence on standard input with `--change -`. Never interpolate it into shell code.
Only a typed `Answer:` in that chat can earn credit. Never use the manual loop to finish a daily question.
Use `careerbrew work teacher --session <id> --grade confirmed` or `--grade not-yet` after the reply.
Only human turns typed or queued in the terminal count. If the transcript is unavailable, leave the question open and relay the recovery line.

## The loop for manual practice outside the daily chat

1. `careerbrew teach next --json` gives one step and its `id`.
2. Teach that one step (below).
3. The person answers.
4. `careerbrew teach complete <id> ... --seconds N`. `N` is the time the person worked on the step, not the time your question waited for them. When you cannot tell, ask them. `-` reads one file from standard input.
5. Show the message. Repeat until `lane.state` is `done for today` or the step's `kind` is `done`.

Each call to step 1 gives the current id. On "is not the current step", run it again.
Read `lane.minutes_left` again from the day plan after each step.

## How to teach each kind

Teach first, in plain words with one example. Then ask. One question at a time.

| `kind` | Teach and ask | Record |
|---|---|---|
| `lesson` | Explain the idea with one example. Then ask the step's `prompt`; they answer in their own words. | `--confirm yes --explain-file -` with their words, or `--confirm not-yet` |
| `exercise` | Show the task, never a solution. The person writes the code. | `--code-file <file>` with their code, unchanged |
| `card` | Ask the question. Wait. Then show the answer and ask for their rating. | `--rating again\|hard\|good\|easy` |
| `drill` | Show `drill.teach` and `drill.prompt`. They answer in writing. Grade each criterion with a quote from their answer, or say there is none. An answer about something else meets no criterion. Ask if the grade is right. | `--answer-file <file> --met <ids that have a quote>`. No quote at all: `--met ''` |
| `mistake` | Explain the repeated mistake with one example and ask how they will avoid it. | no answer flag |
| `validate` | Ask whether their own card is still right. | `--confirm yes`, or their fix in `--answer-file` |
| `done` | Go to End of day. | nothing |
| `goal` | No upcoming goal: offer `growth.suggest` and stop. | nothing |
| `approve` | Only the person approves: give them the `careerbrew approvals decide` command. | nothing |

- Exercise: after a failed try, give one hint. Show a solution only when `teach complete` returns one.
- To skip a step the person does not want: `--skip`, only when they say so.

## Go deeper

The daily cards teach MCP servers, agent memory, LLM gateways and cloud AI hosting with the other topics.
When the person asks for more, set up the reading course as in `skills/careerbrew-learn-project/SKILL.md`, then run `careerbrew learn next ai-engineering`.

## The person's answer is the only thing that counts

- Never confirm a lesson, rate a card, tick a criterion, or submit code for them.
- Never complete or rewrite their answer before you record it.
- They stop answering: leave the step open and say so. Do not record it.

## Tie it to today's work

After each finished step, read `growth.moves` and `growth.tasks` from the day plan.
The step's area is in `$(careerbrew where)/knowledge/curricula/ai-engineering/areas.yaml` (its `pattern`, `card_tag`, or `drills`).
When a move or a task has that area, name it in one sentence with a 30-minute first step (`first_step` of the move).
Offer to work on it next. The person decides. Never accept a proposed task or set a goal for them.

## At work

- No word about interviews or job hunting.
- No company text, code or data in an answer file, a card or a note. Use a made-up example. Ask the person to do the same.
- Lessons use paid time that the person agreed with their manager. Never suggest extra evenings.

## End of day

One line: minutes studied, steps finished, the next area, and one work task that used the skill (say "none yet" when none did).

<!-- careerbrew:dual-host-shared-memory -->
## Agent host contract

Use `careerbrew where` to locate this source checkout, then read
`docs/agent-hosts.md` before this workflow. Both Claude Code and ChatGPT Work/Codex
use its native-control/sequential fallback and shared-memory bootstrap, search
and session-record rules. Keep career records local under the plugin privacy policy.

## Iterate

Append one dated line to `skills/careerbrew-ai-lessons/LESSONS.md`: what worked, what failed, and why. If the behavior should change, update this skill and add a case in `evals/cases/`.

On a pull-only checkout (`git remote get-url --push origin` prints `DISABLED` or no real remote, or the machine role is corporate), never append to the tracked `LESSONS.md`. Write the line to a `lessons.md` file in the company plugin's own repo, then run `careerbrew plugin refresh`.
