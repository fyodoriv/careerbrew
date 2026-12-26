# AI engineering track

This track takes a learner from calling a model to designing a system built on one.
It has cards, drills and a reading course that cites open-source guides.
The text is our own. No guide is copied.

## What it teaches, in order

| Order | Area id | Area |
|---|---|---|
| 1 | `python` | Python for AI work |
| 2 | `model-calls` | Calling a model |
| 3 | `context` | Prompts and context |
| 4 | `retrieval` | Search and RAG: the model looks things up first |
| 5 | `evals` | Evals: tests that score a model's answers |
| 6 | `agents` | Agents and tools |
| 7 | `safety` | Safety |
| 8 | `production` | Cost, speed and logs |
| 9 | `models` | How models work |
| 10 | `system-design` | LLM system design (drills only) |

[`areas.yaml`](../knowledge/curricula/ai-engineering/areas.yaml) holds, for each area, the exercise pattern, card tag, drill ids, guides and course section.

## What is in it

- **Cards**: [`ai-engineering.yaml`](../knowledge/cards/ai-engineering.yaml), at least 6 per area, tagged `ai-<area id>`.
  Context and agents have 8 and production has 10: the extra cards teach MCP servers, agent memory, LLM gateways and cloud AI hosting.
  Each card has `sources`: one to three `https://` pages that support its claim, with the day someone read them (`checked`).
  Prefer the guides below, provider docs, OWASP and papers.
  With the topic `ai engineering` on your goal, Teach me shows one new card after each exercise you solve.
- **Drills**: topics `llm system design`, `ai debugging` and `ai project deep-dive` in [`topics.yaml`](../knowledge/topics.yaml).
  The design drills use the rubric [`llm-system-design`](../knowledge/rubrics/llm-system-design.yaml).
- **Reading course**: [`concepts.yaml`](../knowledge/curricula/ai-engineering/concepts.yaml), cited concepts for `careerbrew learn` ([learn.md](learn.md)).
  It has 68 concepts. Seven of them teach the platform around an agent:

| Topic | Concepts | Graded practice |
|---|---|---|
| MCP server and tool permissions | `ag-mcp`, `ag-tool-permissions` | exercise `answer-mcp-call` |
| Agent memory, per user and deleted on time | `cx-memory`, `cx-memory-scope` | exercise `agent-memory` |
| LLM gateway: routing, limits, cost, backup model | `pr-gateway` | drill `ai-sd-gateway-1` |
| Cloud AI host: what it runs and what stays your job | `pr-host` | drill `ai-sd-host-1` |
| Continue after a crash without doing a step twice | `ag-resume` | none |

`platform_topics` in `areas.yaml` lists the graded practice of the first four topics.

## The text is also read at work

The course text does not talk about interviews or a job hunt.
`crates/exercises/tests/wrong_answers.rs`, `crates/cbcli/tests/lesson_names.rs` scans the cards, concepts, AI drills, their rubrics and the AI exercises.
The card heading `## In the interview` is the one exception: every deck shares it.
A line that points past the card starts with "To go deeper". The older label "Follow-ups ask" is a blocked word in [`work-safe-words.yaml`](../config/work-safe-words.yaml), and the hosted story test `us-136` fails on a card that has it.

## Exercise tests refuse a nearly right answer

`cargo xtask mutate-exercises` makes small changes to each reference solution and runs the exercise's tests on each one.
It changes comparisons, whole numbers, `and` and `or`, `not`, `min` and `max`.
The solutions run under `python3`; set `CAREERBREW_PYTHON` to use another one.

```
cargo xtask mutate-exercises                # all AI exercises
cargo xtask mutate-exercises fuse-rankings  # one exercise
```

The hosted tests (`xtask/tests/mutate_exercises.rs`) run the same check on every AI exercise, and no change may pass.
When one passes, add a test.
If the change answers like the reference, list it with one line of why in `scripts/mutate-exercises-equivalent.yaml`.

`crates/exercises/tests/wrong_answers.rs`, `crates/cbcli/tests/lesson_names.rs` also grades an empty answer and one that always returns the first expected value.
No exercise accepts either.

## How to start

From the careerbrew repo, pick a folder outside it for the guides:

```
knowledge/curricula/ai-engineering/start.sh ~/ai-guides
```

The script clones each guide at its pinned commit, without history, translations or pictures.
It needs git and a network, and no secret.
You can run it again.
It then prints two commands: `careerbrew learn start ...` and `careerbrew learn concepts ...`.
Run them, then ask your agent to teach you `ai-engineering`, or run `careerbrew learn next ai-engineering`.
Do not add `--consume` to `learn concepts`: it deletes the course file.

## Guides and licences

[`guides.yaml`](../knowledge/curricula/ai-engineering/guides.yaml) names each repository, licence, pinned commit, the date it was checked and the areas it serves.

| Licence | Guides |
|---|---|
| MIT | microsoft/ai-agents-for-beginners, microsoft/generative-ai-for-beginners, anthropics/claude-cookbooks, dair-ai/Prompt-Engineering-Guide, hamelsmu/evals-skills, alirezadir/AIMLInterviews, karpathy/minbpe |
| Apache-2.0 | huggingface/agents-course, huggingface/course, amitshekhariitbhu/ai-engineering-interview-questions |
| CC BY-SA 4.0 | humanlayer/12-factor-agents (code is Apache-2.0), OWASP Top 10 for LLM applications |
| Link only: no open licence | [chiphuyen/aie-book](https://github.com/chiphuyen/aie-book), [hamel.dev](https://hamel.dev) |

`links` in the same file gives the licence and check date of each site the exercises link to.
An exercise link with no entry fails `cargo xtask ai-coverage`.
An entry is a cloned guide, a checked site under `links`, or a `link_only` address.

We cite a line and explain it in our own words.
If you copy text from a CC BY-SA guide, you must keep its licence and name its authors.

## Check that the track is complete

```
cargo xtask ai-coverage
```

It prints one line per area, then `ready: N of 10 areas`, and exits 1 below 10.
An area is ready with all of these:

- a lesson (the first exercise's lesson, or a worked drill),
- at least 4 exercises or 4 drills,
- at least 5 cards,
- at least 1 guide with an open licence.

Then it prints one line per platform topic with its count of graded items: exercises with tests and drills with a rubric.
It exits 1 when a topic has none, and 2 when a listed item does not exist or nothing grades it.

Then it prints `card sources: N of M`.
It names each AI card without a source and exits 1.
A source needs an `https://` page and a `checked` date.
The check does not open the page. When you rewrite a card, open its pages again, put `sources` in the row you publish, and set the new date.
`careerbrew cards publish` drops the old sources of a rewritten card, because nobody checked the new text against them.

The hosted gate runs it as the step `ai-coverage`.

## Refresh the pinned commits

1. Open the guide's repository and read its `LICENSE` file again.
2. Put the new commit hash and today's date in `guides.yaml`.
3. Run `start.sh` on a new folder.
4. Read each cited line of that guide in `concepts.yaml`. Line numbers move, so correct them.
5. Stage the folder with `learn start`, then run `careerbrew learn concepts ai-engineering --check knowledge/curricula/ai-engineering/concepts.yaml`.
   The check proves that each cited file exists. It does not prove that the line still says it, so step 4 is needed.
