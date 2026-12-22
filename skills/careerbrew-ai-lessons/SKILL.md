---
name: careerbrew-ai-lessons
description: Teaches the person AI engineering in a chat, one short step at a time, as the lesson lane of `/work`. Asks the teacher for the next step (`careerbrew teach next --json`), explains it, waits for the person's own answer, records it (`careerbrew teach complete <id>`), and links what they learned to today's work. Use when the day plan's `growth.lane` is `open`, or the user says "/work teach", "/work lesson", "teach me AI engineering", or "today's AI lesson". Don't use to fix the teacher's content (use careerbrew-teacher), to practise for an interview (use careerbrew-interview-drill), or without a growth goal the person set.
---

# AI lessons

First, load `careerbrew-best-practices` (privacy, sources, machine role, never send, measure, iterate).

Run careerbrew from anywhere as `careerbrew …`.

## Start

1. Read `growth` from `careerbrew day run --json`.
2. `growth.goal` is null: offer `growth.suggest` in one line and stop. Only the person sets a goal, in their own terminal.
3. `growth.lane` is null: the goal does not teach AI engineering. Say so in one line and stop.
4. `lane.state` is `done for today`: say so and stop, unless the person asks for more.

## One session a day

- The main `/work` session opens it once, right after the day plan, and reuses it all day. Look for the title in the host's session list first.
- Title: `<emoji> AI lessons`. 🟢 while you teach, 🟡 while a step waits for the person, ⚪ when the day's minutes are used.
- It is not a project session: do not register it with `careerbrew work session open`. Record it with `careerbrew day loop add --kind session --id <id>`, so end of day stops it.
- A host that cannot open sessions: the main session teaches the first step inline, before its first long wait.
- A lesson never blocks a work step or a deadline.

## The loop

1. `careerbrew teach next --json` gives one step and its `id`.
2. Teach that one step (below).
3. The person answers.
4. `careerbrew teach complete <id> ... --seconds N`. `N` is the real time since you showed the step. `-` reads one file from standard input.
5. Show the message. Repeat until `lane.state` is `done for today` or the step's `kind` is `done`.

Each call to step 1 gives the current id. On "is not the current step", run it again.
Read `lane.minutes_left` again from the day plan after each step.

## How to teach each kind

Teach first, in plain words with one example. Then ask. One question at a time.

| `kind` | Teach and ask | Record |
|---|---|---|
| `lesson` | Explain the idea with one example. Ask them to explain it back in their own words. | `--confirm yes --explain-file -` with their words, or `--confirm not-yet` |
| `exercise` | Show the task, never a solution. The person writes the code. | `--code-file <file>` with their code, unchanged |
| `card` | Ask the question. Wait. Then show the answer and ask for their rating. | `--rating again\|hard\|good\|easy` |
| `drill` | Show `drill.teach` and `drill.prompt`. They answer in writing. Grade each criterion with a quote from their answer, or say there is none. Ask if the grade is right. | `--answer-file <file> --met id,id` |
| `mistake` | Explain the repeated mistake with one example and ask how they will avoid it. | no answer flag |
| `validate` | Ask whether their own card is still right. | `--confirm yes`, or their fix in `--answer-file` |
| `done` | Go to End of day. | nothing |
| `goal` | No upcoming goal: offer `growth.suggest` and stop. | nothing |
| `approve` | Only the person approves: give them the `careerbrew approvals decide` command. | nothing |

- Exercise: after a failed try, give one hint. Show a solution only when `teach complete` returns one.
- To skip a step the person does not want: `--skip`, only when they say so.

## Topics the teacher has no step for

MCP servers, agent memory, LLM gateways and cloud AI hosting are in the reading course, not in `teach next`.
Teach one when the person asks, or when a move in `growth.moves` names it.

1. First time only: set up the course with the "Ready-made course" steps in `skills/careerbrew-learn-project/SKILL.md`.
2. Read the concept in `$(careerbrew where)/knowledge/curricula/ai-engineering/concepts.yaml`: `ag-mcp`, `ag-tool-permissions`, `cx-memory`, `cx-memory-scope`, `pr-gateway`, `pr-host`, `ag-resume`.
3. Teach it from its cited lines, ask one of its questions, and wait.
4. Record their own answer: `careerbrew learn answer ai-engineering <id> --result correct|partial|wrong|dontknow --confidence low|medium|high --level <the question's bloom>`.

`careerbrew learn next ai-engineering` gives the course in order. These minutes do not change `lane.minutes_left`: keep them inside the day's minutes yourself.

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
