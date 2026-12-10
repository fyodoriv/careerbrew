# Day log suggestion filter verification

- Hypothesis — The existing wait eliminates the observed stale count.
- Measurement — Inspect the first 20 main-branch Ubuntu CI executions after the fix that report a Day log suite result. Count failures of the named test. Exclude skipped and cached runs.
- Success — 0 failures in 20 measured executions.
- Pivot — At 1 failure, investigate the filter and leave the issue open.
- Anchor — Original hosted failure (run 43992348423).

## Result

The test failed on Ubuntu at `src/daylog.test.tsx:181:52`. It expected four goal suggestions and saw ten rows. The fix changed that assertion to wait for the filtered list.

The first 20 subsequent main-branch Ubuntu jobs with a Day log suite result all passed (28 tests each, including the named test). The canceled run (run 44829196813) had no suite result and is excluded.

| Date (UTC) | Ubuntu job IDs in execution order by run creation time |
|---|---|
| 2026-11-20 | 136621450572, 136647369078 |
| 2026-11-21 | 136882550927, 136890516408, 136901667829, 136915674409, 136926130498, 137006221991 |
| 2026-11-22 | 137055905566, 137075426185, 137079042230, 137083299557, 137266841254, 137298384696, 137315509312, 137323924469, 137331942820, 137339496277, 137374768974 |
| 2026-11-23 | 137464083703 |

To check an individual job, substitute its numeric job ID in this command. Look for a passing suite result beside the file name.

```sh
gh api --allow-escape-sequences repos/fyodoriv/careerbrew/actions/jobs/136621450572/logs | rg 'src/daylog\.test\.tsx'
```
