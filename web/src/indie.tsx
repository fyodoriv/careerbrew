import type { ReactNode } from "react";
import { useAct } from "./act";
import { ActStatus } from "./act-status";
import { api, type IndieBoard, type IndieFact, type IndieProject } from "./api";
import { friendlyDay } from "./dates";
import { useData } from "./useData";
import { DataTable, Empty, Section, State } from "./views";

// US-119: every personal project on one page. The summary table first (attention order, one row per project, a
// totals footer), then one card per project with every fact, its source, and why a fact is unknown. Money and
// user numbers show only here, on the owner's own page.

const num = (n: number) => (Number.isInteger(n) ? n.toLocaleString("en-US") : n.toLocaleString("en-US", { maximumFractionDigits: 2 }));
const money = (n: number) => `$${n.toLocaleString("en-US", { maximumFractionDigits: 0 })}`;
const month = (ym: string) => (/^\d{4}-\d{2}$/.test(ym) ? new Date(`${ym}-01T00:00:00Z`).toLocaleDateString("en-US", { month: "short", year: "numeric", timeZone: "UTC" }) : ym);
const day = (stamp: string | undefined) => (stamp ? friendlyDay(stamp.slice(0, 10)) : "");

// "+12%" or "−8%" against the earlier reading; nothing when there is none.
function Change({ pct }: { pct?: number | null }) {
  if (pct === null || pct === undefined) return null;
  const up = pct >= 0;
  return <span className={`tag ${up ? "tag-yes" : "tag-no"} indie-change`}>{up ? "+" : "−"}{Math.abs(pct).toFixed(0)}%</span>;
}

const ATTENTION_TAG: Record<IndieProject["attention"]["level"], string> = { now: "tag-no", soon: "tag-watch", ok: "tag-yes" };

function Attention({ a }: { a: IndieProject["attention"] }) {
  return <span className={`tag ${ATTENTION_TAG[a.level]}`} data-attention={a.level}>{a.label}</span>;
}

// One fact: its label, its value, and its source; or "Unknown" with the reason and the fix.
function Fact({ label, f, children, name }: { label: string; f: IndieFact; children?: ReactNode; name: string }) {
  const known = f.value !== null && f.value !== undefined;
  return (
    <div className="indie-fact" data-fact={name} data-known={known ? "yes" : "no"}>
      <dt>{label}</dt>
      <dd>
        {known ? children ?? String(f.value) : <span className="muted">Unknown</span>}
        {known ? f.source && <span className="muted small indie-source"> · {f.source_label ?? f.source}</span> : f.why && <span className="muted small indie-why">{f.why}</span>}
      </dd>
    </div>
  );
}

function ciText(p: IndieProject): string {
  const ci = p.ci;
  if (ci.value === "none") return "none";
  return `${ci.value_label ?? ci.value}, ${ci.status_label ?? ci.status ?? "unknown"}${ci.branch ? ` on ${ci.branch}` : ""}`;
}

function betText(p: IndieProject): string {
  const b = p.bet;
  const parts = [b.value_label ?? b.value ?? "proposed"];
  if (b.kind) parts.push(b.kind_label ?? b.kind);
  if (b.held) parts.push("held: two pivot readings in a row");
  return parts.join(" · ");
}

function deadlineText(p: IndieProject): string {
  const b = p.bet;
  if (!b.deadline) return "";
  if (b.days_left === null) return friendlyDay(b.deadline);
  const left = b.days_left < 0 ? `${-b.days_left} day${b.days_left === -1 ? "" : "s"} late` : `${b.days_left} day${b.days_left === 1 ? "" : "s"} left`;
  return `${friendlyDay(b.deadline)} (${left})`;
}

function Summary({ d }: { d: IndieBoard }) {
  const t = d.totals;
  return (
    <DataTable>
      <thead>
        <tr><th>Project</th><th>Needs</th><th>Users</th><th>MRR</th><th>Revenue</th><th>CI</th><th>Open tasks</th><th>Outcomes</th></tr>
      </thead>
      <tbody>
        {d.projects.map((p) => (
          <tr key={p.id} data-project={p.id}>
            <td><strong>{p.id_label ?? p.id}</strong>{p.id_label && <> <code className="small">{p.id}</code></>}</td>
            <td><Attention a={p.attention} /></td>
            <td>{p.users.value === null ? <span className="muted">unknown</span> : num(p.users.value)}</td>
            <td>{p.mrr.value === null ? <span className="muted">unknown</span> : money(p.mrr.value)}</td>
            <td>{p.revenue.value === null ? <span className="muted">unknown</span> : money(p.revenue.value)}</td>
            <td>{p.ci.status && p.ci.value !== "none" ? p.ci.status_label ?? p.ci.status : p.ci.value === "none" ? "none" : <span className="muted">unknown</span>}</td>
            <td>{p.tasks.open.value ?? <span className="muted">unknown</span>}</td>
            <td>{p.outcomes.value ?? <span className="muted">unknown</span>}</td>
          </tr>
        ))}
      </tbody>
      <tfoot>
        <tr data-totals>
          <th scope="row">Total ({t.projects})</th>
          <td data-label="Needs">{t.needs_you} need you now</td>
          <td data-label="Users">{t.users === null ? "unknown" : num(t.users)}</td>
          <td data-label="MRR">{t.mrr === null ? "unknown" : money(t.mrr)}</td>
          <td data-label="Revenue">{t.revenue === null ? "unknown" : money(t.revenue)}</td>
          <td data-label="CI">{`${t.ci_green} green`}</td>
          <td data-label="Open tasks">{t.open_tasks}</td>
          <td data-label="Outcomes">{t.outcomes}</td>
        </tr>
      </tfoot>
    </DataTable>
  );
}

function ProjectCard({ p }: { p: IndieProject }) {
  const b = p.bet;
  return (
    <article className="indie-card" data-project={p.id} aria-label={p.id_label ?? p.id}>
      <header className="indie-card-head">
        <div>
          <h3>{p.id_label ?? p.id}</h3>
          {p.id_label && <code className="small">{p.id}</code>}
        </div>
        <Attention a={p.attention} />
      </header>
      {p.attention.reasons.length > 0 && (
        <ul className="indie-reasons">{p.attention.reasons.map((r) => <li key={r}>{r}</li>)}</ul>
      )}
      <p className="indie-next"><strong>Next:</strong> {p.next.do}</p>
      <dl className="indie-facts">
        <Fact name="users" label="Users" f={p.users}>{p.users.value !== null && <>{num(p.users.value)} <Change pct={p.users.change_pct} /></>}</Fact>
        <Fact name="mrr" label="MRR" f={p.mrr}>{p.mrr.value !== null && <>{money(p.mrr.value)} <Change pct={p.mrr.change_pct} /></>}</Fact>
        <Fact name="revenue" label={`Revenue${p.revenue.month ? ` (${month(p.revenue.month)})` : ""}`} f={p.revenue}>{p.revenue.value !== null && <>{money(p.revenue.value)} <Change pct={p.revenue.change_pct} /></>}</Fact>
        <Fact name="bet" label="Bet" f={b}>{betText(p)}</Fact>
        <Fact name="deadline" label="Deadline" f={{ value: b.deadline || null, source: "indie bet", why: `no deadline: careerbrew indie bet ${p.id} --deadline YYYY-MM-DD` }}>{deadlineText(p)}</Fact>
        {b.hypothesis && <Fact name="hypothesis" label="Hypothesis" f={{ value: b.hypothesis, source: "", why: "" }} />}
        {b.metric && <Fact name="metric" label="Metric" f={{ value: b.metric, source: "", why: "" }}>{b.metric}{b.success !== null && b.pivot !== null ? ` (keep at ${num(b.success)}, pivot at ${num(b.pivot)})` : ""}</Fact>}
        <Fact name="reading" label="Latest reading" f={{ value: b.reading === "no-data" ? null : b.reading, source: day(b.reading_at), why: "no reading yet: careerbrew indie measure" }}>{b.reading_label ?? b.reading} <Change pct={b.reading_change_pct} /></Fact>
        {b.lacks.length > 0 && <Fact name="lacks" label="Bet lacks" f={{ value: b.lacks.join(", "), source: "", why: "" }} />}
        <Fact name="goal" label="Next goal" f={p.goal} />
        <Fact name="open_source" label="Open source" f={p.open_source}>{p.open_source.value ? "yes, public" : `no, ${p.open_source.visibility || "private"}`}</Fact>
        <Fact name="license" label="License" f={p.license} />
        <Fact name="ci" label="CI" f={p.ci}>{ciText(p)}</Fact>
        <Fact name="rust" label="Rust" f={p.rust}>{p.rust.value ? (p.rust.share_pct !== null && p.rust.share_pct !== undefined ? `yes, ${p.rust.share_pct}% of the code` : "yes") : "no"}</Fact>
        <Fact name="tasks" label="Tasks" f={p.tasks}>{p.tasks.value_label ?? p.tasks.value}{p.tasks.open.value !== null ? `, ${p.tasks.open.value} open` : ""}</Fact>
        {p.tasks.open.value === null && p.tasks.open.why && <Fact name="tasks_open" label="Open tasks" f={p.tasks.open} />}
        <Fact name="stars" label="Stars" f={p.stars}>{p.stars.value !== null && num(p.stars.value)}</Fact>
        <Fact name="open_prs" label="Open PRs" f={p.open_prs} />
        <Fact name="outside_authors" label="Outside issue authors" f={p.outside_authors} />
        <Fact name="release" label="Last release" f={p.release}>{p.release.value}{p.release.at ? `, ${day(p.release.at)}` : ""}</Fact>
        <Fact name="last_commit" label="Last commit" f={p.last_commit}>{day(p.last_commit.value ?? "")}{p.last_commit.days !== null && p.last_commit.days !== undefined ? ` (${p.last_commit.days} d ago)` : ""}</Fact>
        <Fact name="outcomes" label="Outcomes (28 d)" f={p.outcomes} />
        <Fact name="agent_hours" label="Agent hours (28 d)" f={p.agent_hours}>{p.agent_hours.value !== null && <>{num(p.agent_hours.value)}{p.agent_hours.per_outcome ? `, ${num(p.agent_hours.per_outcome)} per outcome` : ""}</>}</Fact>
      </dl>
    </article>
  );
}

export function IndieView() {
  const q = useData(api.indie, []);
  const act = useAct();
  const refresh = async () => {
    if (await act.run(() => api.runActionOrThrow("indie.dashboard", { refresh: true }))) q.reload();
  };
  const button = (
    <button type="button" className="secondary" disabled={act.busy} aria-busy={act.busy} onClick={refresh}>
      {act.busy ? "Refreshing…" : "Refresh"}
    </button>
  );
  return (
    <>
      <Section title="All projects" block="indie-summary" action={button}>
        <ActStatus act={act} label="Reading every repo again…" />
        <State q={q} label="your projects">
          {(d) => d.projects.length === 0
            ? <Empty>No personal projects yet. Run <code>careerbrew indie scan</code> to find your repos, then <code>careerbrew indie bet &lt;id&gt;</code> to set each bet.</Empty>
            : <>
                <Summary d={d} />
                <p className="muted small">Read {day(d.generated_at)}. Outcomes are merged feat, fix, and perf commits in 28 days. Repo facts are kept for {d.cache_hours} h; Refresh reads them again.</p>
              </>}
        </State>
      </Section>
      <Section title="Projects" block="indie-projects">
        <State q={q} label="the project cards">
          {(d) => d.projects.length === 0
            ? <Empty>Each project gets a card here once it has a bet.</Empty>
            : <div className="indie-cards">{d.projects.map((p) => <ProjectCard key={p.id} p={p} />)}</div>}
        </State>
      </Section>
    </>
  );
}
