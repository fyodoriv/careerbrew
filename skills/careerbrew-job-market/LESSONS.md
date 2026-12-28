# Lessons: job-market

One dated line per run: what worked, what failed, why.

- 2026-12-21: skill created with `jobs market`.
- 2026-12-22: Levels.fyi figures taken from search summaries were up to 5% off the pages, so an answer had to drop them. Use the official service or leave them out. Also write down which places a posted range covers: three of five "same company" pairs were country-wide.
- 2026-12-22: a location filter dropped an ad that named San Francisco and also remote Canada, so Toronto had 9 companies, not 10. `tests/unit/test_job_market.py` now checks the sample against its written rules.
- 2026-12-28: the posting sample is one command (`job-sample`) with its rules in `config/job-sample.yaml`. The 2026-12-21 board list was not saved, so it starts from the boards behind the committed rows.
