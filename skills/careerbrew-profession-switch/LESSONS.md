# Lessons

- 2026-12-21: first version. One-off scripts for the same question made seven counting mistakes (remote flag on hybrid jobs, pay read only from text, "Master's or PhD" read as a PhD, reposts counted as openings, a keyword inside another word, a pay condition with no input, a count with no check). Each one is now a test in `tests/unit/test_profession_rules.py`.
- 2026-12-21: tech company boards hold almost no jobs outside software, so an empty count must say "no opening found in the sources read", never 0%.
