import { api } from "./api";
import type { JobSearch, SearchAction } from "./api";
import { friendlyDay } from "./dates";
import { useData } from "./useData";
import { DataTable, Empty, Section, Stat, State } from "./views";

// US-117: the job-search command center. One page that answers "where is my search, and what do I do next?",
// built from what careerbrew already keeps (careerbrew.jobs.center). Every block always shows, so the page keeps
// one shape: an empty block says which command fills it. It only reads: no control here changes data.

const STAGE_NAMES: Record<string, string> = { applied: "Applied", screen: "Screen", onsite: "Onsite", offer: "Offer" };
const RATE_NAMES: Record<string, string> = { "applied-to-screen": "Applied → screen", "screen-to-onsite": "Screen → onsite", "onsite-to-offer": "Onsite → offer" };
const STATUS_NAMES: Record<string, string> = { "on-track": "On track", watch: "Watch", pivot: "Pivot", offer: "Offer" };

const pct = (v: number | null | undefined) => (v === null || v === undefined ? "–" : `${Math.round(v * 100)}%`);
const money = (n: number | null) => (n === null ? "" : n >= 1000 ? `${Math.round(n / 1000)}k` : String(n));
const days = (n: number) => (n === 0 ? "today" : n > 0 ? `in ${n} day${n === 1 ? "" : "s"}` : `${-n} day${n === -1 ? "" : "s"} ago`);

function ActionLine({ a }: { a: SearchAction }) {
  return (
    <li>
      <strong>{a.do}</strong>
      <div className="muted small">{a.why}{a.date ? ` · ${friendlyDay(a.date)}` : ""}</div>
      {a.command && <div className="small"><code>{a.command}</code></div>}
      {a.skill && <div className="small">Ask your agent to run the <code>{a.skill}</code> skill.</div>}
      {a.link && <div className="small"><a href={a.link}>Open</a></div>}
    </li>
  );
}

export function JobSearchView() {
  const q = useData(api.jobSearch);
  return (
    <State q={q} label="your job search">
      {(d: JobSearch) => (
        <div className="stack">
          <Section title="Next 3 actions" block="search-next">
            {d.next.length ? <ol className="phases">{d.next.map((a) => <ActionLine key={a.id} a={a} />)}</ol> : <Empty>Nothing to do now: every block below is up to date.</Empty>}
          </Section>
          <Section title="Target and timeline" block="search-target" action={d.target.weeks_left !== null ? <span className="count">{d.target.weeks_left} weeks left</span> : undefined}>
            {d.target.start ? (
              <>
                <p><strong>{d.target.role}</strong> · first day {friendlyDay(d.target.start)}</p>
                <ol className="phases">
                  {d.target.milestones.map((m) => (
                    <li key={m.id} className={m.state === "next" ? "phase phase-now" : "phase"} aria-current={m.state === "next" ? "step" : undefined}>
                      <strong>{m.label}</strong>{m.state === "next" && <span className="badge badge-keep">next</span>}
                      <div className="muted small">{friendlyDay(m.date)} · {m.state === "done" ? "past" : days(m.days)}</div>
                    </li>
                  ))}
                </ol>
                {d.target.plan_late_days > 0 && d.target.plan_end && <p className="callout callout-warn">Your week plan ends {friendlyDay(d.target.plan_end)}, {d.target.plan_late_days} days after the offer date. Start sooner or plan fewer weeks.</p>}
              </>
            ) : <Empty>No target yet: run <code>careerbrew goals set "&lt;role&gt;" --kind job-search --date &lt;YYYY-MM-DD&gt;</code> with the day the new job starts.</Empty>}
            {d.target.problems.map((p) => <p key={p} className="callout callout-warn">jobs/target.yaml: {p}. Fix it with <code>careerbrew data edit jobs/target.yaml</code>.</p>)}
          </Section>
          <Section title="Pipeline" block="search-pipeline" action={<span className="count">{STATUS_NAMES[d.pipeline.status] ?? d.pipeline.status}</span>}>
            <div className="stats">
              {Object.entries(d.pipeline.funnel).map(([stage, n]) => <Stat key={stage} label={STAGE_NAMES[stage] ?? stage} value={n} />)}
            </div>
            <p className="chips">{Object.entries(d.pipeline.rates).map(([k, v]) => <span key={k} className="tag">{RATE_NAMES[k] ?? k}: {pct(v)}</span>)}</p>
            {d.pipeline.lines.map((l) => <p key={l.id} className="callout callout-warn">{l.rule}</p>)}
            {d.pipeline.live.length ? (
              <DataTable>
                <thead><tr><th>Company</th><th>Stage</th><th>Last change</th><th>Follow up</th></tr></thead>
                <tbody>{d.pipeline.live.map((r) => (
                  <tr key={r.company}><td>{r.company}</td><td><span className="tag">{STAGE_NAMES[r.stage] ?? r.stage}</span></td><td>{r.at ? friendlyDay(r.at) : ""}</td><td>{r.follow_up ? `yes, quiet ${r.quiet_days} days` : "no"}</td></tr>
                ))}</tbody>
              </DataTable>
            ) : <Empty>No live applications. Log one with <code>careerbrew jobs log &lt;company&gt; &lt;tier&gt; applied</code>.</Empty>}
          </Section>
          <Section title="Latest openings" block="search-openings" action={<span className="count">{d.openings.total}</span>}>
            {d.openings.rows.length ? (
              <>
                <p className="muted small">From your last scan{d.openings.scanned ? ` on ${friendlyDay(d.openings.scanned)}` : ""}, that pass your criteria. Best Want first. {Object.entries(d.openings.by_source).map(([s, n]) => `${s} ${n}`).join(" · ")}</p>
                <DataTable>
                  <thead><tr><th className="num">Want</th><th>Company</th><th>Role</th><th>Where</th><th>Pay</th><th>Source</th></tr></thead>
                  <tbody>{d.openings.rows.map((r) => (
                    <tr key={r.id}><td className="num">{r.want}</td><td>{r.company}{r.chosen && <span className="tag"> {r.chosen}</span>}{r.spent && <span className="muted small"> (spent this season)</span>}</td><td><a href={r.url} rel="noreferrer noopener" target="_blank">{r.title}</a></td><td>{[r.remote ? "remote" : "", r.where].filter(Boolean).join(", ")}</td><td>{r.pay ? [money(r.pay[0]), money(r.pay[1])].filter(Boolean).join("–") : ""}</td><td className="muted">{r.source}</td></tr>
                  ))}</tbody>
                </DataTable>
              </>
            ) : <Empty>No openings yet: run <code>careerbrew jobs scan</code>.</Empty>}
          </Section>
          <Section title="Target companies" block="search-companies" action={<span className="count">{d.companies_chosen ? "chosen" : "suggested"}</span>}>
            {d.companies.length ? (
              <DataTable>
                <thead><tr><th>Company</th><th>Tier</th><th>Role</th><th className="num">EV</th><th>Stage</th></tr></thead>
                <tbody>{d.companies.map((c) => (
                  <tr key={c.company}><td>{c.url ? <a href={c.url} rel="noreferrer noopener" target="_blank">{c.company}</a> : c.company}</td><td>{c.tier}</td><td>{c.title ?? ""}</td><td className="num">{c.ev ?? c.want ?? ""}</td><td>{c.stage ?? ""}</td></tr>
                ))}</tbody>
              </DataTable>
            ) : <Empty>No ranking yet: run <code>careerbrew jobs strategy</code>, then choose in <a href="#/jobs">Job hunt</a>.</Empty>}
          </Section>
          <Section title="This week's job news" block="search-news" action={d.news ? <span className="count">{friendlyDay(d.news.date)}</span> : undefined}>
            {d.news ? (
              <>
                <p><strong>{d.news.title}</strong></p>
                {d.news.sections.map((s) => (
                  <div key={s.heading}>
                    <h3>{s.heading}</h3>
                    {s.items.length > 0 && <ul className="rows">{s.items.map((t) => <li key={t}>{t}</li>)}</ul>}
                  </div>
                ))}
                <p className="muted small">The full page: <code>{d.news.file}</code> in your data folder.</p>
              </>
            ) : <Empty>No job news yet. Ask your agent to run the <code>careerbrew-job-hunt</code> skill: it writes <code>out/reports/job-trends-&lt;date&gt;.html</code>.</Empty>}
          </Section>
          <Section title="Hours" block="search-hours">
            <div className="stats">
              <Stat label="This week" value={`${d.hours.week} h`} sub={`plan ${d.hours.plan} h, cap ${d.hours.cap} h`} />
              <Stat label="Total" value={`${d.hours.total} h`} sub={`target ${d.hours.target_total} h${d.hours.used_pct !== null ? ` (${d.hours.used_pct}% used)` : ""}`} />
              <Stat label="Income per hour" value={d.hours.income_per_hour.value !== null ? String(d.hours.income_per_hour.value) : "–"} sub={d.hours.income_per_hour.why ?? undefined} />
            </div>
            {!d.hours.set && <Empty>The search clock is not started: run <code>careerbrew jobs plan</code>.</Empty>}
          </Section>
        </div>
      )}
    </State>
  );
}
