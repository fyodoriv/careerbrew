# Job-search parity at the career-ops pin

candidate: 1c5d53d727254b30249f61c469dd9456414bb451

On 2026-12-15 I checked [the pinned engine](https://github.com/career-ops-hq/career-ops/tree/1c5d53d727254b30249f61c469dd9456414bb451)
through [careerbrew](career-ops.md). **Keep the careerbrew extras.** The
engine supplies the feeds and evaluation workflows. Careerbrew still supplies
alerts, pay bands, job choices, planning and progress measures.

A pass means the combined workflow preserved the stated behavior on synthetic
inputs. It says nothing about live board availability, sign-in, delivery of a
desktop notification or interview outcomes. No application was sent.

## Checks

I used a scratch checkout and data folder, a fictional Queue Engineer role at
Kite Orchard, and a CV with a Python retry queue and an unrelated marketing
page. The search called for remote work and a USD 250,000 floor. Commands
below omit the `careerbrew` prefix.

| Feature | Result | What I tried and observed |
|---|---|---|
| employer-board feeds | pass | Passed two jobs to the Greenhouse provider through a stubbed `fetchJson`. It kept posting 41 with its Remote location and dropped 42 without a URL. |
| remote-job feeds | pass | Gave the Remotive provider a Worldwide job and a broken link. Only the job with a valid URL survived, with its company and location. |
| compensation research | pass | Compared the fictional USD 280,000 total package with the synthetic E4 median of USD 260,000. It was USD 20,000 above that reference. |
| alerts | pass | Enabled `jobs_scan_daily` and called the day watcher twice on the same day with a scan receipt reporting one new job. The notification recorder captured one alert, with the count and the next command. |
| owner criteria | pass | Applied the remote rule and pay floor in `oferta` to the worldwide role. It cleared both. With `hardStop: true`, the engine’s recommendation for 4.2 changed from Apply to Skip. The agent checks the floor. |
| job scoring | pass | Rated the Python match and remote fit highly, with uncertainty about on-call duties. The 4.2/5 judgment landed in the engine’s Apply band. |
| tailored CV | pass | Used the `pdf` mode’s HTML builder. The rendered summary kept the Python queue result (30% fewer dropped events) and omitted the marketing page. The builder returned valid HTML with no warnings. |
| application tracking | pass | Put one Applied row in the career-ops tracker. The weekly funnel counted one application without a second entry in careerbrew. |
| interview preparation | pass | Used the `interview-prep` peer round prompts to pair a duplicate-event question with the retry story and identify idempotency as a practice topic. |
| jobs choose | pass | `jobs choose 1 target` saved one choice for report 001. |
| jobs unchoose | pass | `jobs unchoose 1` left zero choices. The next strategy listed report 1 as a suggestion again. |
| jobs interview-gaps | pass | With report 1 chosen and no interview sources, the command showed 0/1 covered and named Kite Orchard for research. |
| jobs levels | pass | Used the repository’s offline Levels.fyi replies for `jobs levels ExampleCo`. It printed E4, E5 and E6 medians of USD 260,000, 410,000 and 560,000. |
| jobs strategy | pass | With the 4.2/5 report, the plan suggested report 1 with Want 84 and left all tiers empty until a choice. |
| jobs log | pass | Added `jobs log CloudSeed practice applied` for a separate referral. The application count rose from one to two. |
| jobs search-start | pass | Started on 2026-12-14 with an 80-hour, 10-week baseline. The clock reported a six-hour weekly plan. |
| jobs hours | pass | Logged 1.5 hours with `jobs hours 1.5 --kind apply --date 2026-12-14`. The receipt kept the date and category. |
| jobs metric | pass | `jobs metric hours-total` returned 1.5 after the single entry. |
| jobs week | pass | Week 1 showed 1.5 hours and no offers. After both application entries, `jobs week --json` showed two applied and zero screens. |
| jobs plan | pass | Built a dated plan from the start and baseline. It scheduled 76 hours over 13 weeks with no week above six hours. |
| ops install | pass | Ran `ops install` on a scratch checkout fetched at the candidate SHA. It verified the revision, installed dependencies and linked the scratch data folder. |
| ops status | pass | Checked the short revision `1c5d53d72725`, scratch data path and Node 24.21. The scan summary showed one new posting after the alert check. |
| ops coverage | pass | Ran with `--checkout` against the pin. All 161 features mapped, 150 reachable and zero unmapped. |
| ops run | pass | Ran `ops run scan -- --json` twice with the pin’s local parser fixture and the title filter Engineer. It added one Queue Engineer posting, then skipped one duplicate and added zero. |
| ops mode | pass | Requested `oferta`, `pdf` and `interview-prep`. Each resolved to its own prompt in the pinned checkout. |

## Repeat the check

Use fresh `CAREERBREW_HOME` and `CAREERBREW_CAREER_OPS_DIR` directories.
Keep the test key outside both. Use `tests/fixtures/http` for
`CAREERBREW_HTTP_FIXTURES` and a placeholder token for the pay lookup.
Run the search clock checks before adding the tracker row and the referral.

After repeating the trials, run this from agentbrew with
`REVAMP_CAREERBREW` set to the absolute path of the careerbrew checkout.

```sh
heavy-run bats --filter '^S16 ' revamp/tests/stories.bats
```

S16 checks the tracked record against
[the inventory](https://github.com/fyodoriv/agentbrew/blob/main/revamp/data/job-search-features.txt).
It does not run the trials. Refresh the evidence when the pin or commands
change. Mark any gap as a failed row and keep that path until it passes.
