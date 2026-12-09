# career-ops: the job-search engine careerbrew wraps

careerbrew does not build its own job search. It wraps
[career-ops](https://github.com/career-ops-hq/career-ops) (MIT), the open-source
job-search engine for AI coding agents, and adds only what career-ops lacks
(docs/VISION.md, "Wrap the best tool that fits").

## What careerbrew does

- **Installs one pinned release** outside the repo: `careerbrew ops install`.
  - Code: `~/.local/share/careerbrew/career-ops/<tag>-<commit 12>` (or `CAREERBREW_CAREER_OPS_DIR`).
  - Data: `<data root>/career-ops`, through career-ops's own `CAREER_OPS_ROOT`.
  - It refuses a checkout at any other commit, needs Node 22.13 or newer, and
    turns off career-ops's community asks (`data/.community-asks/off`).
- **Runs every feature** of that release:
  - an npm script: `careerbrew ops run <script> [-- args]` (scan, tracker, liveness, pdf, doctor, …);
  - an agent mode: `careerbrew ops mode <name>` prints the prompt file an agent follows (oferta, deep, apply, interview-prep, patterns, calibrate, …).
- **Adds extras on top**, named `extra:` in the manifest: rank results in the
  job-switch plan, put the pipeline next to the plan's measures, turn upskill
  gaps into study cards, and check pay against the owner's floor.

## The contract (like a lockfile)

| File | What it holds |
|---|---|
| `config/career-ops.yaml` | The pinned release (`tag`, `commit`) and, for every upstream feature, `via: run`, `via: mode`, or `via: skip` with a `why`; `extra:` where careerbrew adds a step |
| `config/career-ops-features.txt` | The feature list of the pinned release, one per line |

A feature is an npm script (`script:scan`), a routable mode (`mode:oferta`,
`mode:interview/practice`, `mode:eu-swe`) or a language mode set (`lang:de`).

`careerbrew ops coverage` compares the two files. It exits 1 on an unmapped,
stale or invalid feature. `tests/unit/test_career_ops.py` runs it in the gate.

Skipped on purpose (each with its `why`): `star`, `manifesto` (they post for
you), `update`, `rollback`, `mode:update` (careerbrew moves the pin in a PR),
and upstream's own lint and test scripts.

## Keep it integrated

- `.github/workflows/career-ops-drift.yml` runs every Monday. It reads the
  newest career-ops release, runs `careerbrew ops coverage --checkout <clone>`,
  and files one `tasks.md` issue when the release adds or drops a feature.
- Moving the pin is a normal PR:
  1. `git clone --depth 1 --branch <tag> https://github.com/career-ops-hq/career-ops.git <dir>`
  2. `uv run careerbrew ops coverage --checkout <dir> --write-lock`
  3. Map each new feature in `config/career-ops.yaml` (run, mode, or skip with a why).
  4. Set `tag` and `commit` to the new release.
- The pin may be a commit ahead of its tag, when an upstream fix lands before
  the next release (2026-12-09: `cd3a80d7`, PR #6557, the US-only location fix
  on top of `career-ops-v1.41.0`). `careerbrew ops install` fetches the exact
  commit, so clone with `git fetch --depth 1 origin <commit>` in that case.
- Never write a careerbrew copy of a career-ops feature. Report a gap upstream
  (`report-upstream` skill) or mark it `skip` with a why.

## Privacy

career-ops writes plaintext files (CV, profile, reports, tracker) under
`<data root>/career-ops`. careerbrew does not encrypt them and never syncs or
backs them up to another place. They are gitignored like the rest of `private/`
(docs/privacy.md, "Where data lives"). career-ops itself calls job boards and
company sites when you run scan or liveness; it never submits an application.

## Proof

- Story: US-126 in `docs/user-stories.md`; e2e `tests/e2e/us-126-career-ops.sh`.
- Skill: `skills/careerbrew-career-ops`; eval `evals/cases/034-career-ops.yaml`.
