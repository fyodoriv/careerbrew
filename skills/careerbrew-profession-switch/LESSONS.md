# Lessons

- 2026-12-21: first version. One-off scripts for the same question made seven counting mistakes (remote flag on hybrid jobs, pay read only from text, "Master's or PhD" read as a PhD, reposts counted as openings, a keyword inside another word, a pay condition with no input, a count with no check). Each one is now a test in `tests/unit/test_profession_rules.py`.
- 2026-12-21: tech company boards hold almost no jobs outside software, so an empty count must say "no opening found in the sources read", never 0%.
- 2026-12-21: independent reviewers found two more pay mistakes in a hand-run version. A job posted once per country kept the text of the wrong version and lost its pay for the asked country. A middle pay rested on one employer with very high ranges. Each one is now a test in `tests/unit/test_profession.py`.
- 2026-12-21: two jobs were first called a fit and were not: nobody had read their hard must-haves. Step 6 now asks for it.
- 2026-12-21: an independent review of the first version found that rows marked wrong still fed the pay table, that "Ph.D. preferred" read as required because the full stop split the sentence, and that a total outage was saved as "no opening found". Mark a few rows wrong on purpose and check that the numbers move.
