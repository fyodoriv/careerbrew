# Day log suggestion filter verification

- Hypothesis — The existing wait eliminates the observed stale count.
- Measurement — Inspect the first 20 main-branch Ubuntu CI executions after the fix that report a Day log suite result. Count failures of the named test. Exclude skipped and cached runs.
- Success — 0 failures in 20 measured executions.
- Pivot — At 1 failure, investigate the filter and leave the issue open.
- Anchor — [Original hosted failure](https://github.com/fyodoriv/careerbrew/actions/runs/43992348423).

## Result

The test failed on Ubuntu at `src/daylog.test.tsx:181:52`. It expected four goal suggestions and saw ten rows. [PR #198](https://github.com/fyodoriv/careerbrew/pull/198) changed that assertion to wait for the filtered list.

The first 20 subsequent main-branch Ubuntu jobs with a Day log suite result all passed (28 tests each, including the named test). The [canceled run](https://github.com/fyodoriv/careerbrew/actions/runs/44829196813) had no suite result and is excluded.

| Date (UTC) | Ubuntu job logs in execution order by run creation time |
|---|---|
| 2026-11-20 | [1](https://github.com/fyodoriv/careerbrew/actions/runs/44829631493/job/136621450572), [2](https://github.com/fyodoriv/careerbrew/actions/runs/44840327921/job/136647369078) |
| 2026-11-21 | [3](https://github.com/fyodoriv/careerbrew/actions/runs/44916307951/job/136882550927), [4](https://github.com/fyodoriv/careerbrew/actions/runs/44916341524/job/136890516408), [5](https://github.com/fyodoriv/careerbrew/actions/runs/44920160337/job/136901667829), [6](https://github.com/fyodoriv/careerbrew/actions/runs/44927163811/job/136915674409), [7](https://github.com/fyodoriv/careerbrew/actions/runs/44930107741/job/136926130498), [8](https://github.com/fyodoriv/careerbrew/actions/runs/44956678358/job/137006221991) |
| 2026-11-22 | [9](https://github.com/fyodoriv/careerbrew/actions/runs/44972760011/job/137055905566), [10](https://github.com/fyodoriv/careerbrew/actions/runs/44979095580/job/137075426185), [11](https://github.com/fyodoriv/careerbrew/actions/runs/44979272384/job/137079042230), [12](https://github.com/fyodoriv/careerbrew/actions/runs/44981087900/job/137083299557), [13](https://github.com/fyodoriv/careerbrew/actions/runs/45041532135/job/137266841254), [14](https://github.com/fyodoriv/careerbrew/actions/runs/45051819256/job/137298384696), [15](https://github.com/fyodoriv/careerbrew/actions/runs/45057383634/job/137315509312), [16](https://github.com/fyodoriv/careerbrew/actions/runs/45058360044/job/137323924469), [17](https://github.com/fyodoriv/careerbrew/actions/runs/45060967213/job/137331942820), [18](https://github.com/fyodoriv/careerbrew/actions/runs/45064246642/job/137339496277), [19](https://github.com/fyodoriv/careerbrew/actions/runs/45076494354/job/137374768974) |
| 2026-11-23 | [20](https://github.com/fyodoriv/careerbrew/actions/runs/45104984140/job/137464083703) |

To check an individual job, substitute its numeric job ID in this command. Look for a passing suite result beside the file name.

```sh
gh api --allow-escape-sequences repos/fyodoriv/careerbrew/actions/jobs/136621450572/logs | rg 'src/daylog\.test\.tsx'
```
