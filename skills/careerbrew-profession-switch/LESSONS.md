# Lessons

- 2026-12-21: first version. One-off scripts for the same question made seven counting mistakes (remote flag on hybrid jobs, pay read only from text, "Master's or PhD" read as a PhD, reposts counted as openings, a keyword inside another word, a pay condition with no input, a count with no check). Each one is now a test in `crates/web/src/profession/classify.rs` or `compute.rs`.
- 2026-12-21: tech company boards hold almost no jobs outside software, so an empty count must say "no opening found in the sources read", never 0%.
- 2026-12-21: independent reviewers found two more pay mistakes in a hand-run version. A job posted once per country kept the text of the wrong version and lost its pay for the asked country. A middle pay rested on one employer with very high ranges. Each one is now a test in `crates/cbcli/tests/rows_2088_profession.rs`.
- 2026-12-21: two jobs were first called a fit and were not: nobody had read their hard must-haves. Step 6 now asks for it.
- 2026-12-21: a hand-run count read a degree under "Preferred" as required and nearly doubled the number of posts that ask for a master's or PhD. The education rule reads the heading; step 5 now says to check it.
- 2026-12-21: a title search missed jobs with a plain title whose duties were the target work, and those were the best fits. Step 5 now asks for a search by duties too.
- 2026-12-21: an independent review of the first version found that rows marked wrong still fed the pay table, that "Ph.D. preferred" read as required because the full stop split the sentence, and that a total outage was saved as "no opening found". Mark a few rows wrong on purpose and check that the numbers move.
- 2026-12-21: a board label said Remote - Canada, with Canadian pay, while the text opened the job to US residents only. The report now reads that sentence and lists the job as "ask first".
