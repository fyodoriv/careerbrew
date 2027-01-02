import { Fragment, useEffect } from "react";
import type { ReactNode } from "react";
import { api, hhmm } from "./api";
import type { CanadaWord, JobSearch, JobSwitch, SearchAction, SwitchCompany, SwitchWeek } from "./api";
import { friendlyDay } from "./dates";
import { useData } from "./useData";
import { DataTable, Empty, Section, Stat, State } from "./views";

// US-117: the job-search command center. One page that answers "where is my search, and what do I do next?",
// built from what careerbrew already keeps (crates/career/src/center.rs). Every block always shows, so the page keeps
// one shape: an empty block says which command fills it. It only reads: no control here changes data.

const STAGE_NAMES: Record<string, string> = { applied: "Applied", screen: "Screen", onsite: "Onsite", offer: "Offer" };
const RATE_NAMES: Record<string, string> = { "applied-to-screen": "Applied → screen", "screen-to-onsite": "Screen → onsite", "onsite-to-offer": "Onsite → offer" };
const STATUS_NAMES: Record<string, string> = { "on-track": "On track", watch: "Watch", pivot: "Pivot", offer: "Offer" };

const pct = (v: number | null | undefined) => (v === null || v === undefined ? "–" : `${Math.round(v * 100)}%`);
const days = (n: number) => (n === 0 ? "today" : n > 0 ? `in ${n} day${n === 1 ? "" : "s"}` : `${-n} day${n === -1 ? "" : "s"} ago`);

// A target problem and the file that fixes it. A damaged file names itself.
// Files the page left out, so one of them does not stop the others.
export function Unread({ files }: { files?: string[] }) {
  return files?.map((file) => <p key={file} className="callout callout-warn"><code>{file}</code> cannot be read. Save it as UTF-8 text without control characters, then reload.</p>);
}

export function TargetProblem({ problem }: { problem: string }) {
  const named = /^(\S+\.yaml) (?:holds a second byte-order mark|cannot be read)/.exec(problem)?.[1];
  const file = named ?? "jobs/target.yaml";
  const line = named ? problem : `${file}: ${problem}`;
  return <p className="callout callout-warn">{line}. Fix it with <code>careerbrew data edit {file}</code>.</p>;
}

// The job switch (crates/career/src/center_switch.rs): companies ranked by goal fit, the Canada gate, and the study plan.
const CANADA_WORD: Record<CanadaWord, string> = { yes: "Yes", region: "Region", ask: "Ask", no: "No" };
const CANADA_BADGE: Record<CanadaWord, string> = { yes: "badge badge-yes", region: "badge badge-keep", ask: "badge", no: "badge" };
// Each goal-fit part by a name a newcomer reads without the rule; "How goal fit is scored" holds the rule.
const FIT_NAMES = [["pay", "Pay"], ["ai", "AI"], ["dev", "Dev tools"], ["world", "Good for the world"], ["remote", "Remote-first"]] as const;
const SHOWN_WEEKS = 4;

const fitParts = (c: SwitchCompany) => FIT_NAMES.map(([k, name]) => `${name} ${c.fit[k]}${k === "pay" && !c.pay_known ? "?" : ""}`).join(" · ");

// The phase that holds a week: its "weeks" text is "4–9" or "4".
function phaseHolds(weeks: string, week: number | null) {
  const n = weeks.match(/\d+/g)?.map(Number) ?? [];
  return week !== null && n.length > 0 && week >= n[0] && week <= (n[1] ?? n[0]);
}

function postDateLabel(c: SwitchCompany) {
  return c.post_date ? `posted ${friendlyDay(c.post_date)}` : "Post date unavailable";
}

// The day watcher's daily career-ops scan (issue #650), read from `careerbrew ops status --json`: counts, times and
// careerbrew's own error ids, never a posting. The command exits 1 when career-ops is not installed, and still prints.
interface ScanRun { day: string; at: string; result: string; added?: number | null; error?: string | null }
interface Scan { last: ScanRun | null; ok_days: number; failed_days: number }
const SCAN_LATE_DAYS = 3; // a weekend may skip the watcher
const SCAN_RELOAD_MS = 10 * 60_000;
const SCAN_ERRORS: Record<string, string> = { "not-installed": "career-ops is not installed", timeout: "it took over 20 minutes", "cannot-start": "it could not start", "no-receipt": "it returned no receipt" };

// The setting is read fresh before each run: a cached `true` never runs `ops status` after it was turned off.
async function loadScan(): Promise<Scan | null> {
  const { settings } = await api.config();
  if (!settings.some((s) => s.key === "jobs_scan_daily" && s.value === true)) return null;
  const { output } = await api.runAction("ops.status", { json: true });
  const line = output.split("\n").find((l) => l.startsWith("{"));
  const scan = line ? (JSON.parse(line) as { daily_scan?: Scan }).daily_scan : undefined;
  if (!scan) throw new Error("no daily scan in ops status");
  return scan;
}

// Loads again when the app's poll reports new data, and on a timer: the scan's record (`jobs/`) is not a folder
// that poll watches.
function DailyScan() {
  const q = useData(loadScan, [], { live: true });
  const { reload } = q;
  useEffect(() => {
    const timer = window.setInterval(() => document.visibilityState === "visible" && reload(), SCAN_RELOAD_MS);
    return () => window.clearInterval(timer);
  }, [reload]);
  const check = <>Check it: <code>careerbrew ops status</code></>;
  if (q.error) return <p className="callout callout-warn">Daily scan status could not be read. {check}</p>;
  if (!q.data) return null;
  const { last, ok_days, failed_days } = q.data;
  const week = `Last 7 days: ${ok_days} ok, ${failed_days} failed.`;
  if (!last) return <p className="callout callout-warn">Daily scan has not run yet: it runs on the day watcher's first cycle of each day. {check}</p>;
  const when = `${friendlyDay(last.day)} at ${hhmm(last.at)}`;
  if (last.result !== "ok") {
    return <p className="callout callout-warn">Daily scan failed {when}{last.error ? `: ${SCAN_ERRORS[last.error] ?? last.error}` : ""}. {week} {check}</p>;
  }
  const added = last.added ?? 0;
  const ran = `Daily scan ran ${when}: ${added} new posting${added === 1 ? "" : "s"} passed your filters.`;
  const today = new Date().toLocaleDateString("en-CA"); // the browser's day at this render, as YYYY-MM-DD
  const age = Math.round((Date.parse(today) - Date.parse(last.day)) / 86_400_000);
  return age >= SCAN_LATE_DAYS
    ? <p className="callout callout-warn">{ran} No run for {age} days: is the day watcher on? {week} {check}</p>
    : <p className="muted small">{ran} {week}</p>;
}

function CanadaCell({ c }: { c: SwitchCompany }) {
  return (
    <>
      <span className={CANADA_BADGE[c.canada]}>{CANADA_WORD[c.canada]}</span>
      {c.canada_url && <> <a href={c.canada_url} rel="noreferrer noopener" target="_blank">{c.canada_label || "Job post"}</a></>}
      <div className="muted small">{postDateLabel(c)}</div>
      {c.canada_note && <div className="muted small">{c.canada_note}</div>}
    </>
  );
}

function CompanyCard({ c }: { c: SwitchCompany }) {
  const rows: [string, ReactNode][] = [
    ["Role", c.role],
    ["Where you can work remotely", c.where_remote_cell && c.where_remote_cell !== c.where_remote ? c.where_remote : ""],
    ["When to apply", c.when_cell && c.when_cell !== c.when ? c.when : ""],
    ["Pay", c.pay],
    ["Why it fits", c.fit_note],
    ["Interview rounds", c.rounds],
    ["What they judge", c.judge],
    ["AI in interviews", c.ai],
    ["How to prepare", c.prep],
    ["Your story", c.story],
    ["Next step", c.next],
    ["Stage", c.stage],
    ["Proof", c.evidence ? <>“{c.evidence}” ({postDateLabel(c)})</> : ""],
    ["Loop source", c.loop_source ? <a href={c.loop_source} rel="noreferrer noopener" target="_blank">{c.loop_source_kind || "source"}</a> : ""],
    ["Checked", c.checked ? friendlyDay(c.checked) : ""],
  ];
  return (
    <details className="row-details">
      <summary>{c.rank ? `#${c.rank} ` : ""}{c.company}: rounds, prep and proof</summary>
      <dl>{rows.filter(([, v]) => v).map(([k, v]) => <Fragment key={k}><dt>{k}</dt><dd>{v}</dd></Fragment>)}</dl>
    </details>
  );
}

// A problem that starts with a job-switch file name is about that file, not the one shown (#709).
function SwitchProblem({ file, problem }: { file: string; problem: string }) {
  const own = /^job-switch-[^:]*\.json: /.test(problem);
  return (
    <p className="callout callout-warn">
      {own ? "out/reports/" : `${file}: `}{problem}. {own && problem.includes(": the date in its name ")
        ? "Rename or delete that file."
        : <>Ask your agent to run the <code>careerbrew-company-shortlist</code> skill again.</>}
    </p>
  );
}

function SwitchCompanies({ s }: { s: JobSwitch }) {
  const n = s.counts;
  return (
    <>
      <p>{n.yes + n.region} companies can hire you remote in Canada ({n.yes} name Canada, {n.region} name a region that holds it). {n.ask} to ask first, {n.no} excluded.</p>
      {s.problems.map((p, i) => <SwitchProblem key={i} file={s.file} problem={p} />)}
      {s.rule && (
        <details className="row-details">
          <summary>How goal fit is scored</summary>
          <p className="small">{s.rule}{s.date ? ` Checked ${friendlyDay(s.date)}.` : ""}</p>
        </details>
      )}
      {s.ranked.length > 0 && (
        <>
          <DataTable>
            <thead><tr><th className="num">#</th><th>Company</th><th>Goal fit</th><th>Where you can work remotely</th><th>Remote in Canada</th><th>When to apply</th></tr></thead>
            <tbody>{s.ranked.map((c, i) => (
              <tr key={i}>
                <td className="num">{c.rank}</td>
                <td><strong>{c.company}</strong>{c.role && <div className="muted small">{c.role}</div>}</td>
                <td><strong>{c.score}/10</strong><div className="muted small">{fitParts(c)}</div></td>
                <td>{c.where_remote_cell ?? c.where_remote}</td>
                <td><CanadaCell c={c} /></td>
                <td>{c.when_cell ?? c.when}</td>
              </tr>
            ))}</tbody>
          </DataTable>
          <h3>Each company</h3>
          {s.ranked.map((c, i) => <CompanyCard key={i} c={c} />)}
        </>
      )}
      {s.ask.length > 0 && (
        <>
          <h3>Ask first</h3>
          <p className="muted small">Their posts name neither Canada nor a region that holds it. Ask the recruiter; apply only on a yes.</p>
          <ul className="rows">{s.ask.map((c, i) => (
            <li key={i}><strong>{c.company}</strong>{c.ask_by ? `: ask by ${friendlyDay(c.ask_by)}${c.overdue ? " (passed: re-check)" : ""}` : ""}. Goal fit {c.score}/10. {c.canada_note || c.where_remote}{c.evidence && <>. Their post: “{c.evidence}” ({postDateLabel(c)})</>}{c.canada_url && <> <a href={c.canada_url} rel="noreferrer noopener" target="_blank">{c.canada_label || "Job post"}</a></>}</li>
          ))}</ul>
        </>
      )}
      {s.excluded.length > 0 && (
        <>
          <h3>Excluded: can't work from Canada</h3>
          <ul className="rows">{s.excluded.map((c, i) => (
            <li key={i}><strong>{c.company}</strong>{c.evidence && <>: {c.evidence} ({postDateLabel(c)})</>}{c.canada_url && <> <a href={c.canada_url} rel="noreferrer noopener" target="_blank">{c.canada_label || "Source"}</a></>}{c.checked ? <span className="muted small"> · checked {friendlyDay(c.checked)}</span> : null}</li>
          ))}</ul>
        </>
      )}
    </>
  );
}

function WeekRows({ weeks }: { weeks: SwitchWeek[] }) {
  return (
    <DataTable>
      <thead><tr><th className="num">Week</th><th>Starts</th><th>Main</th><th>Also</th><th>Done when</th></tr></thead>
      <tbody>{weeks.map((w, i) => (
        <tr key={i} className={w.now ? "row-now" : undefined} aria-current={w.now ? "step" : undefined}>
          <td className="num">{w.week}</td>
          <td>{friendlyDay(w.date)}{w.now && <span className="badge badge-keep">this week</span>}<div className="muted small">{w.stage_label ?? w.stage}{w.hours !== null ? ` · ${w.hours} h` : ""}</div></td>
          <td>{w.main}</td>
          <td>{w.side}</td>
          <td>{w.check}</td>
        </tr>
      ))}</tbody>
    </DataTable>
  );
}

export function StudyPlan({ s, today }: { s: JobSearch["switch"]; today: string }) {
  if (!s || !(s.plan_problems?.length || s.weeks.length || s.open_questions?.length || s.resources?.length)) {
    return <Empty>No study plan yet. Ask your agent to run the <code>careerbrew-switch-strategy</code> skill: it writes <code>out/reports/job-switch-&lt;date&gt;.json</code>.</Empty>;
  }
  const at = s.weeks.findIndex((w) => w.now);
  const next = s.weeks.findIndex((w) => w.date > today);
  // After the last week the plan is over: show its last weeks, never its first ones again.
  const from = at >= 0 ? at : s.ended ? Math.max(s.weeks.length - SHOWN_WEEKS, 0) : Math.max(next, 0);
  const shown = s.weeks.slice(from, from + SHOWN_WEEKS);
  const hours = s.weeks.reduce((t, w) => t + (w.hours ?? 0), 0);
  const notYet = s.starts !== null && s.starts > today;
  const heading = at >= 0 ? "This week and next" : s.ended ? "Last weeks" : "First weeks";
  return (
    <>
      {s.weeks.length > 0 && <p>
        {s.this_week !== null ? <>This is week <strong>{s.this_week}</strong> of {s.weeks.length}.</> : s.ended ? <>The plan ended {friendlyDay(s.ended)}: {s.weeks.length} weeks. Ask your agent to run the <code>careerbrew-switch-strategy</code> skill for the next plan.</> : notYet && s.starts ? <>Study starts <strong>{friendlyDay(s.starts)}</strong>: {s.weeks.length} weeks.</> : <>{s.weeks.length} weeks.</>}
        {hours > 0 && ` ${hours} h in all.`}{s.before_start && !s.ended && ` ${s.before_start}`}
      </p>}
      {(s.plan_problems ?? []).map((p, i) => <p key={i} className="callout callout-warn">{s.file}: {p}. Ask your agent to run the <code>careerbrew-switch-strategy</code> skill again.</p>)}
      {(s.open_questions ?? []).length > 0 && (
        <>
          <h3>Open questions</h3>
          <ul className="rows">{(s.open_questions ?? []).map((q, i) => (
            <li key={i}><strong>{q.question}</strong>{q.by ? ` By ${friendlyDay(q.by)}${q.overdue ? " (passed: re-check)" : ""}.` : ""}{q.next && <div className="muted small">{q.next}</div>}</li>
          ))}</ul>
        </>
      )}
      {s.phases.length > 0 && (
        <ol className="phases">{s.phases.map((p, i) => {
          const now = phaseHolds(p.weeks, s.this_week);
          return (
            <li key={i} className={now ? "phase phase-now" : "phase"} aria-current={now ? "step" : undefined}>
              <strong>{p.stage_label ?? p.stage}</strong>{now && <span className="badge badge-keep">now</span>}
              <div className="small">{p.do}</div>
              <div className="muted small">Weeks {p.weeks} · {p.dates}{p.check ? ` · done when: ${p.check}` : ""}</div>
            </li>
          );
        })}</ol>
      )}
      {shown.length > 0 && <><h3>{heading}</h3><WeekRows weeks={shown} /></>}
      {s.weeks.length > shown.length && (
        <details className="row-details">
          <summary>Show all {s.weeks.length} weeks</summary>
          <WeekRows weeks={s.weeks} />
        </details>
      )}
      {(s.loop_coverage ?? []).length > 0 && (
        <>
          <h3>Interview loop coverage</h3>
          <ul className="rows">{(s.loop_coverage ?? []).map((c) => (
            <li key={c.part}><strong>{c.name}</strong>: {c.weeks.length ? `week${c.weeks.length > 1 ? "s" : ""} ${c.weeks.join(", ")}` : "no week yet"}</li>
          ))}</ul>
        </>
      )}
      {(s.learning_rules ?? []).length > 0 && (
        <>
          <h3>Why the plan works this way</h3>
          <ul className="rows">{(s.learning_rules ?? []).map((r, i) => (
            <li key={i}>{r.rule}{(r.cite || r.source) && <div className="muted small">{r.source ? <a href={r.source} rel="noreferrer noopener" target="_blank">{r.cite || "Source"}</a> : r.cite}</div>}</li>
          ))}</ul>
        </>
      )}
      {(s.resources ?? []).length > 0 && (
        <>
          <h3>What to study</h3>
          <DataTable>
            <thead><tr><th>Gap</th><th>Resource</th><th>Cost</th><th>Time</th><th>Date checked</th></tr></thead>
            <tbody>{(s.resources ?? []).map((r, i) => (
              <tr key={i}><td>{r.gap}</td><td>{r.link ? <a href={r.link} rel="noreferrer noopener" target="_blank">{r.resource}</a> : r.resource}</td><td>{r.cost}</td><td>{r.hours}</td><td>{r.checked ? friendlyDay(r.checked) : "not saved"}</td></tr>
            ))}</tbody>
          </DataTable>
        </>
      )}
    </>
  );
}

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

function OpeningsTable({ rows }: { rows: JobSearch["openings"]["rows"] }) {
  const showWhere = rows.some((row) => row.where);
  const showPay = rows.some((row) => row.advertised_comp);
  return (
    <DataTable>
      <thead><tr><th className="num">Report</th><th className="num">Score / 100</th><th>Company</th><th>Role</th>{showWhere && <th>Where</th>}{showPay && <th>Pay</th>}<th>Source</th></tr></thead>
      <tbody>{rows.map((r) => (
        <tr key={r.id}><td className="num">{r.id}</td><td className="num">{r.want}</td><td>{r.company}{r.chosen && <span className="tag"> {r.chosen_label ?? r.chosen}</span>}{r.spent && <span className="muted small"> (spent this season)</span>}{r.expired && <span className="muted small"> (posting closed)</span>}</td><td><a href={r.url} rel="noreferrer noopener" target="_blank">{r.title}</a></td>{showWhere && <td>{r.where || "–"}</td>}{showPay && <td>{r.advertised_comp || "–"}</td>}<td className="muted">{r.source_label ?? r.source}</td></tr>
      ))}</tbody>
    </DataTable>
  );
}

function NextActions({ d }: { d: JobSearch }) {
  return (
    <Section title="Next 3 actions" block="search-next">
      {d.next.length ? <ol className="phases">{d.next.map((a) => <ActionLine key={a.id} a={a} />)}</ol> : <Empty>Nothing to do now: every block below is up to date.</Empty>}
    </Section>
  );
}

function Pipeline({ d }: { d: JobSearch }) {
  return (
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
  );
}

// The Jobs tab opens on the next actions and the pipeline, from the same answer the command center reads.
export function PipelineFirst() {
  const q = useData(api.jobSearch);
  return (
    <State q={q} label="your pipeline">
      {(d: JobSearch) => (
        <div className="stack">
          <NextActions d={d} />
          <Pipeline d={d} />
          <p className="more-link"><a href="#/search">Target, openings, news and hours</a></p>
        </div>
      )}
    </State>
  );
}

export function JobSearchView() {
  const q = useData(api.jobSearch);
  return (
    <State q={q} label="your job search">
      {(d: JobSearch) => (
        <div className="stack">
          {d.switch ? (
            <Section title="Companies to apply to" block="search-companies" className="switch" action={<span className="count">{d.switch.ranked.length} ranked</span>}>
              <SwitchCompanies s={d.switch} />
            </Section>
          ) : (
            <Section title="Target companies" block="search-companies" action={<span className="count">{d.companies_chosen ? "chosen" : "suggested"}</span>}>
              {d.companies.length ? (
                <DataTable>
                  <thead><tr><th>Company</th><th>Tier</th><th>Role</th><th className="num">EV</th><th>Stage</th></tr></thead>
                  <tbody>{d.companies.map((c) => (
                    <tr key={c.company}><td>{c.url ? <a href={c.url} rel="noreferrer noopener" target="_blank">{c.company}</a> : c.company}</td><td>{c.tier_label ?? c.tier}</td><td>{c.title ?? ""}{c.expired && <span className="muted small"> (posting closed)</span>}</td><td className="num">{c.ev ?? c.want ?? ""}</td><td>{c.stage_label ?? c.stage ?? ""}</td></tr>
                  ))}</tbody>
                </DataTable>
              ) : <Empty>No ranking yet: run <code>careerbrew jobs strategy</code>, then choose in <a href="#/jobs">Job hunt</a>.</Empty>}
            </Section>
          )}
          <Section title="Study plan" block="search-study" className="switch" action={d.switch?.this_week ? <span className="count">week {d.switch.this_week}</span> : undefined}>
            <StudyPlan s={d.switch} today={d.today} />
          </Section>
          <Section title="Measures" block="search-measures" className="switch">
            {d.switch?.measures.length ? (
              <DataTable>
                <thead><tr><th>Measure</th><th>Now</th><th>Target</th><th>If it misses</th><th>Check with</th></tr></thead>
                <tbody>{d.switch.measures.map((m, i) => (
                  <tr key={i}><td><strong>{m.metric}</strong></td><td>{m.baseline}</td><td>{m.target}</td><td>{m.pivot}</td><td>{m.command && <code>{m.command}</code>}</td></tr>
                ))}</tbody>
              </DataTable>
            ) : <Empty>No measures yet: the <code>careerbrew-switch-strategy</code> skill writes them with the study plan.</Empty>}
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
            ) : d.target.problems.some((p) => p.startsWith("goals.yaml "))
              ? <Empty>No target shown: goals.yaml is not read.</Empty>
              : <Empty>No target yet: run <code>careerbrew goals set "&lt;role&gt;" --kind job-search --date &lt;YYYY-MM-DD&gt;</code> with the day the new job starts.</Empty>}
            {d.target.problems.map((p) => <TargetProblem key={p} problem={p} />)}
          </Section>
          <Section title="Latest openings" block="search-openings" action={<span className="count">{d.openings.total}</span>}>
            <DailyScan />
            <Unread files={d.openings.unread} />
            {d.openings.rows.length ? (
              <>
                <p className="muted small">From your career-ops reports{d.openings.scanned ? `, the newest on ${friendlyDay(d.openings.scanned)}` : ""}. Best score first. {Object.entries(d.openings.by_source).map(([s, n]) => `${d.openings.by_source_labels?.[s] ?? s} ${n}`).join(" · ")}</p>
                <OpeningsTable rows={d.openings.rows} />
              </>
            ) : <Empty>No openings yet: run <code>careerbrew ops run scan</code>, then evaluate the best ones with career-ops.</Empty>}
          </Section>
          <Section title="This week's job news" block="search-news" action={d.news ? <span className="count">{friendlyDay(d.news.date)}</span> : undefined}>
            {d.news?.error ? (
              <p className="callout callout-warn"><code>{d.news.file}</code> {d.news.error}. Ask your agent to run the <code>careerbrew-job-hunt</code> skill again.</p>
            ) : d.news ? (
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
            {!d.hours.set && <Empty>The search clock is not started: run <code>careerbrew jobs plan --start &lt;YYYY-MM-DD&gt;</code> with week 1's Monday.</Empty>}
          </Section>
        </div>
      )}
    </State>
  );
}
