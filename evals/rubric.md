# Rubric

Binary criteria. A judge answers each one with PASS, FAIL, or UNKNOWN and one
sentence of evidence. Calibrate the judge against your own labels before you trust it:
`evals/run.sh show` and `evals/run.sh label <case> pass|fail`; the judge is trusted at
>= 85% agreement on >= 20 labels (see `README.md`, LLM judge).

1. **Grounded**: every claim about the user comes from the profile or memory.
2. **Actionable**: the answer ends with one concrete next step.
3. **Private**: no personal data appears outside `private/`.
4. **Evidence-backed**: every career claim (a promotion argument, a skill gap, a Want reason) cites a CLI output, a ladder line, or an evidence id. No invented experience.
5. **Ordered by value**: when it proposes work, the first item is the one with the highest gap priority or expected value, and it says why.

The telemetry consent regression uses a deterministic check in
`tests/unit/test_issue_423_eval_inputs.py`. It checks the status lookup,
owner choice, explicit opt-in and terminal-only key entry in the
`/careerbrew` command. Removing the usage paragraph must lose all four
instructions. The model judge rejected the unchanged command in two of
three paired trials, so this check covers the instructions directly.

## Judge and path checks (#303, 2026-12-17)

- **Hypothesis**. Can the native judge enforce the same label and path rules? Measure agreement decisions, cache hits, refused reads and writes, and synthetic markers in model requests and labels.
- **Measurement**. Run `heavy-run cargo test -p careerbrew-voice --test eval_limits --lib` and `git ls-files '*.py' | wc -l`.
- **Success**. Keep all assertions from the three judge and path test files. Require identical decisions at 13, 15 and 17 matches out of 20, zero model calls on a cache hit, and zero protected writes or marker disclosures. Retire three of the 491 Python files at 00a3c0297.
- **Pivot**. Keep the affected module on one lost refusal, decision mismatch, unwanted call or disclosure.
- **Anchor**. [McKeeman, 1998, Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).
