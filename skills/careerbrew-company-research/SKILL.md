---
name: careerbrew-company-research
description: Researches a company's public interview loop, values, local presence, and remote policy, and writes a sourced knowledge/companies/<id>.yaml that passes scripts/check-sources.py. Every fact cites an official page first (careers site, interview guide, engineering blog), a well-known public guide second. Use when the user says "research how X interviews", "add X to the interview guides", or when `careerbrew interview` shows the shared default loop for a target company. Don't use for promotion criteria (use careerbrew-promo-research) or to guess a loop without sources.
---

# Company research

First, load `careerbrew-best-practices` (privacy, sources, machine role, never send, measure, iterate).

1. Search the company's careers site and official interview guide first. Open each page you cite. For pages that need JavaScript, follow the `careerbrew-browser-research` skill.
2. Build the loop from the shared step ids in `knowledge/interview/steps.yaml` only. Add 1–2 sentences of company notes per step.
3. Write the facts to a research batch file, `knowledge/research/interview-research-<batch>.yaml`, in the same shape as the existing batches, with `meta: {researched_on: <YYYY-MM-DD>}` set to the day you opened the pages (the importer refuses a batch without it; a file's modified time is never used). Each loop step, tip, `local_presence`, and `remote_policy` lists the exact source URLs that back that fact — the importer refuses an unsourced step or tip, and each company tip is a `{text: "...", sources: [...]}` mapping. Put AI-in-interview rules in a batch file, `knowledge/research/ai-policy-research-<batch>.yaml`; never edit the base `ai-policy-research.yaml`. Git ignores both batch files and the files the importer builds from them, so your target list never reaches the public repo. Check with `git status --porcelain knowledge/`: it prints nothing.
4. Never hand-edit `knowledge/sources.yaml` or `knowledge/companies/*.yaml`. `scripts/import-research.py` generates them, and a rerun drops hand edits.
5. Run `uv run python scripts/import-research.py`, then `uv run python scripts/check-sources.py`. Fix every FAIL line.
6. Facts you cannot source are left out. Say which ones in your report. Add `complete: true` to the company only when a source confirms the whole loop. Without it, careerbrew calls the loop partial and keeps coding, system design and behavioral study for the rounds the sources do not name.

- To plan the whole switch (strategy, a company list with loops, a study plan), use `careerbrew-switch-strategy`, `careerbrew-company-shortlist` and `careerbrew-study-plan`.

<!-- careerbrew:dual-host-shared-memory -->
## Agent host contract

Use `careerbrew where` to locate this source checkout, then read
`docs/agent-hosts.md` before this workflow. Both Claude Code and ChatGPT Work/Codex
use its native-control/sequential fallback and shared-memory bootstrap, search
and session-record rules. Keep career records local under the plugin privacy policy.

## Iterate

Append one dated line to `skills/careerbrew-company-research/LESSONS.md`: what worked, what failed, and why. If the behavior should change, update this skill and add a case in `evals/cases/`.
