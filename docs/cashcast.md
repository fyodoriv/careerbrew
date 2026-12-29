# careerbrew and cashcast

cashcast is a second local app for your money.
The two apps answer one question together, for example "would I save more as an AI engineer in San Francisco than in Toronto?".
Each fact has one owner, and neither app keeps a copy of the other's facts.

## Who owns what

| careerbrew | cashcast |
|---|---|
| Pay by role, level, city and company | Tax |
| Postings | Rent and price ratios |
| Hiring demand | The person's budget and take-home pay |
| Work-permit facts | Yearly savings |
| The person's offers | Break-even pay |

careerbrew never computes tax, rent, living costs or savings.
`crates/cbcli/tests/port_job_market.rs` fails when such a field enters the public data.

## The contract

cashcast runs `careerbrew jobs market --json --show [--role R] [--level L] [--city C]`, with `CAREERBREW_READER=cashcast` in that process's environment, and reads one JSON object.
`--show` adds your own rows with their real values; cashcast shows them only behind its own consent gate.
An agent never passes `--show` itself and never sets the variable.

### When `--show` prints your rows

| Caller | Your rows |
|---|---|
| your own terminal or the web app | shown |
| a plugin policy sets `agent_may_read_business: true` | shown |
| piped, with `--json` and `CAREERBREW_READER=cashcast` | shown: the one exception to the output rule in `crates/cbcli/src/steps/jobs_market.rs` |
| any other piped call | hidden: `--show` is ignored, the command exits 0 and counts them |

```json
{"schema": "careerbrew.jobs-market/1", "as_of": "...", "review_by": "...", "pay": [], "postings": [], "hiring": [], "permits": []}
```

| Field | Meaning |
|---|---|
| `schema` | contract name and version |
| `as_of` | the day the public facts were checked |
| `review_by` | after this day the facts are stale |
| `pay` | yearly pay before tax, one row per city, role and level, or per company |
| `postings` | the job posts behind the medians |
| `hiring` | demand facts; a row with no `city` covers every city |
| `permits` | work-permit facts; filters never remove them |
| `private_hidden` | optional: how many of your rows were left out |

Row fields keep the names in [`knowledge/job-market.yaml`](../knowledge/job-market.yaml):

| Field | Meaning |
|---|---|
| `id` | stable row id |
| `city`, `role`, `level` | for example `toronto`, `ai-engineer`, `staff` |
| `currency` | the currency of every amount in the row |
| `low`, `mid`, `high` | total pay, or salary alone when `salary_only` is true |
| `base_low`, `base_mid`, `base_high` | salary alone |
| `salary_only` | true when the amounts hold no bonus or stock |
| `company` | set when the row is one company's pay |
| `basis` | where the figure comes from: `postings` (posted salary ranges), `recruiter` (a recruiter's published figures), `offer` (your own offer, private only) or `levels.fyi` (private only) |
| `reports` | how many companies a median covers |
| `title`, `date` | a posting's title and the day it was open |
| `fact`, `country` | a hiring or permit fact and the country of a permit |
| `source`, `rule_source` | links |
| `confidence` | `verified` or `estimate` |
| `notes` | what to know before you compare |
| `private` | true when the row comes from your own file |

A removed or renamed field needs `careerbrew.jobs-market/2`.
A new optional field does not.

An unknown role, level or city exits 2 and lists the ones on file.

## Your own rows

`jobs/market.yaml` in the data root holds your own rows, with the same sections.
It is encrypted at rest; edit it with `careerbrew data edit jobs/market.yaml`.
A row with the same `id` replaces the public row; a new `id` is added.
They print only with `--show`, under the rules above. Otherwise careerbrew prints the public rows and the number of hidden ones.

```yaml
pay:
  - {id: "my-offer-exampleco", city: "toronto", role: "ai-engineer", level: "staff", company: "exampleco", currency: "CAD", low: 200000, mid: 200000, high: 200000, salary_only: true, basis: "offer"}
```

A `pay` row needs `id`, `city`, `role`, `level`, `currency`, `low`, `mid` and `high`.
A `postings` row needs the same without `mid`.
A `hiring` row needs `id`, `role`, `fact` and `source`.
A `permits` row needs `id`, `country`, `fact` and `source`.
Offers and Levels.fyi figures go only here: Levels.fyi allows personal use only.

## Who can read your file

`careerbrew data show jobs/market.yaml` is business data, although other files in `jobs/` are not.
It prints in your own terminal or the web app, or to an agent when a plugin policy sets `agent_may_read_business: true`.
`--keys` prints its structure without a value.
An agent can still write it, and no write prints its content.
A file careerbrew cannot read is reported by name, never by content.

Whenever `jobs market --json --show` shows your rows, it prints them unredacted, so ids and company names stay real.
That is true in your terminal, the web app, under the policy and for cashcast.
The plain table is redacted like other output.

## What crosses between the apps

Everything stays on this machine.
careerbrew prints public facts to the local process that asks, and your own rows only under the `--show` rules above.
careerbrew gets no budget back into its store.
`jobs market` makes no network call.
On a corporate-role machine it is blocked, like every job-hunt command.

## When one app is missing

- No cashcast: the agent says cashcast is not installed, gives the pay facts, and never estimates tax or savings.
- No careerbrew: cashcast says that pay facts come from careerbrew and that careerbrew is not installed. It keeps no pay rows of its own.
