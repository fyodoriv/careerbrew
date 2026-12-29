import { useEffect, useState, type ReactNode } from "react";
import { api, localDate } from "./api";
import type { WorkDay, WorkDayStep } from "./api";
import { friendlyDay } from "./dates";
import { keepDates } from "./text";
import { useData } from "./useData";
import { BlockError, Empty, Loading, Section, State } from "./views";

const FINISHED = ["done", "skipped"];
const WAITS = ["blocked", "failed", "stale"];

function clock(at: string): string {
  const d = new Date(at);
  return Number.isNaN(d.getTime()) ? "" : d.toTimeString().slice(0, 5);
}

function duration(seconds: number): string {
  return seconds < 60 ? `${seconds} s` : `${Math.round(seconds / 60)} min`;
}

// A saved link is text an agent wrote: only a web address becomes a link.
function Open({ link }: { link: string }) {
  return /^https?:\/\//.test(link) ? <a className="workday-open" href={link} target="_blank" rel="noreferrer noopener">Open</a> : null;
}

function Age({ day }: { day: WorkDay }) {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const timer = window.setInterval(() => setNow(Date.now()), 30_000);
    return () => window.clearInterval(timer);
  }, []);
  const at = Date.parse(day.updated_at);
  if (Number.isNaN(at)) return <p className="muted" role="status">No update time is saved for {friendlyDay(day.day)}. The next <code>careerbrew day update</code> adds it.</p>;
  const minutes = Math.max(0, Math.floor((now - at) / 60_000));
  const text = `Updated ${clock(day.updated_at)}, ${minutes} min ago`;
  return minutes >= day.stale_after_minutes
    ? <p className="callout callout-warn" role="status">{text}. This may be out of date: run <code>/work</code> to refresh it.</p>
    : <p className="muted" role="status">{text}.</p>;
}

function StepRow({ step }: { step: WorkDayStep }) {
  const times = [clock(step.started), clock(step.ended)].filter(Boolean).join("–");
  const facts = [times, step.seconds === null ? "" : duration(step.seconds)].filter(Boolean).join(" · ");
  return (
    <li>
      <span className={`tag workday-${step.status}`}>{step.status_label ?? step.status}</span> <strong>{step.step}</strong>
      {facts && <span className="muted small"> {facts}</span>} <Open link={step.link} />
      {(step.summary || step.next) && (
        <details open={WAITS.includes(step.status)}>
          <summary>Details of {step.step}</summary>
          {step.summary && <p>{step.summary}</p>}
          {step.next && <p>Next: {step.next}</p>}
        </details>
      )}
    </li>
  );
}

function NeedsYou({ day }: { day: WorkDay }) {
  if (!day.needs_you.length) return <Empty>Nothing needs you now.</Empty>;
  return (
    <ul className="rows">
      {day.needs_you.map((n, i) => (
        <li key={`${n.step}-${i}`}>
          <p><strong>{n.text || `${n.step} is stopped`}</strong></p>
          <span className="muted small">{n.draft ? `draft, not sent${n.age && ` · saved ${n.age} ago`}` : <>{n.step}{n.age && ` · asked ${n.age} ago`}</>}</span> <Open link={n.link} />
        </li>
      ))}
    </ul>
  );
}

function Steps({ day }: { day: WorkDay }) {
  if (!day.steps.length) return <Empty>No steps yet today: run <code>/work</code>.</Empty>;
  const open = day.steps.filter((s) => !FINISHED.includes(s.status));
  const finished = day.steps.filter((s) => FINISHED.includes(s.status));
  const running = day.steps.filter((s) => s.status === "running").length;
  return (
    <>
      <p className="muted">{finished.length} of {day.steps.length} finished · {running} running · {day.needs_you.length} need you</p>
      {open.length > 0 && <ul className="rows">{open.map((s) => <StepRow key={s.step} step={s} />)}</ul>}
      {finished.length > 0 && (
        <details>
          <summary>Finished steps ({finished.length})</summary>
          <ul className="rows">{finished.map((s) => <StepRow key={s.step} step={s} />)}</ul>
        </details>
      )}
    </>
  );
}

const NO_GOAL = "Not under a goal";

// A project may be named like an Object member ("constructor").
const own = (map: Record<string, string>, key: string) => Object.prototype.hasOwnProperty.call(map, key) ? map[key] : "";

// The rows of each goal, by goal name, with the rest last. None when no row
// is under a goal: the section then looks as it did before goals.
function byGoal<T extends { name: string }>(rows: T[], of: Record<string, string>): [string, T[]][] | null {
  const groups = new Map<string, T[]>();
  for (const row of rows) {
    const goal = own(of, row.name);
    groups.set(goal, [...(groups.get(goal) ?? []), row]);
  }
  if (rows.every((row) => !own(of, row.name))) return null;
  return [...groups].sort(([a], [b]) => Number(!a) - Number(!b) || a.localeCompare(b));
}

const goalTitle = (goal: string, lines: Record<string, string>) => `${goal || NO_GOAL}${own(lines, goal) ? ` · ${own(lines, goal)}` : ""}`;

function Goals() {
  const q = useData(api.goals, [], { live: true });
  return (
    <State q={q} label="your goals" compact>
      {(d) => d.upcoming || d.long_term.length ? (
        <ul className="rows">
          {d.upcoming && <li><strong>{d.upcoming.title}</strong>{d.days_left !== null && <span className="muted small"> · {d.days_left} days left</span>}</li>}
          {d.long_term.map((g) => <li key={g.text}>{g.text}{g.by && <span className="muted small"> · by {friendlyDay(g.by)}</span>}</li>)}
        </ul>
      ) : <Empty>No goal saved: <a href="#/goals">set one</a>.</Empty>}
    </State>
  );
}

function Commitments({ day }: { day: WorkDay | null }) {
  const q = useData(api.promises, [], { live: true });
  return (
    <State q={q} label="your commitments" compact>
      {(d) => {
        const open = d.promises.filter((p) => !p.closed);
        if (!open.length) return <Empty>No open commitment.</Empty>;
        const list = (rows: typeof open) => (
          <ul className="rows">
            {rows.map((p) => (
              <li key={p.name}>
                <strong>{p.title}</strong>
                <span className="muted small">{p.to && ` · to ${p.to}`}{p.due && ` · due ${friendlyDay(p.due)}`}</span>
                {p.overdue && <span className="tag tag-no">overdue</span>} <Open link={p.url} />
              </li>
            ))}
          </ul>
        );
        const groups = byGoal(open, day?.goal_of ?? {});
        // An open promise never folds: it may be overdue.
        return day && groups ? <>{groups.map(([goal, rows]) => <div key={goal}><h3>{goalTitle(goal, day.goal_lines)}</h3>{list(rows)}</div>)}</> : list(open);
      }}
    </State>
  );
}

function Projects({ day }: { day: WorkDay | null }) {
  const q = useData(api.workProjects, [], { live: true });
  return (
    <State q={q} label="your projects" compact>
      {(d) => {
        const active = d.projects.filter((p) => p.status === "active");
        if (!active.length) return <Empty>No active project: <a href="#/work/projects">add one</a>.</Empty>;
        const list = (rows: typeof active) => <ul className="rows">{rows.map((p) => <li key={p.name}>{p.title}<span className="muted small"> · last update {p.last_update ? keepDates(localDate(p.last_update)) : "never"}</span></li>)}</ul>;
        const groups = byGoal(active, day?.goal_of ?? {});
        if (!day || !groups) return <details><summary>Active projects ({active.length})</summary>{list(active)}</details>;
        // A goal with no status line and no project update today stays folded.
        return (
          <>
            {groups.map(([goal, rows]) => (
              <details key={goal} open={own(day.goal_lines, goal) !== "" || rows.some((p) => p.last_update?.startsWith(day.day))}>
                <summary>{goalTitle(goal, day.goal_lines)} ({rows.length})</summary>
                {list(rows)}
              </details>
            ))}
          </>
        );
      }}
    </State>
  );
}

function Updates() {
  const q = useData(api.daylog, [], { live: true });
  return (
    <State q={q} label="today's updates" compact>
      {(d) => {
        const done = Object.entries(d.log.done).filter(([, lines]) => lines.length);
        return done.length ? (
          <ul className="rows">{done.map(([project, lines]) => <li key={project}><strong>{project}</strong><ul>{lines.map((line, i) => <li key={`${line}-${i}`}>{line}</li>)}</ul></li>)}</ul>
        ) : <Empty>Nothing logged as done yet today.</Empty>;
      }}
    </State>
  );
}

// Issues #1 and #2: one page for the work day. The server names the sections and their order, so the page has the
// same shape every day. Needs you comes first; finished steps and project lists fold away. It reads only: `day update`
// and the commands of each feature write. `careerbrew day render` still writes the static page as an export.
export function WorkDayView() {
  const q = useData(api.workday, [], { live: true });
  const { data, reload } = q;
  // A step turns stale and the day ends with no write, so the server says when to look again.
  useEffect(() => {
    if (!data?.refresh_in_seconds) return;
    const timer = window.setInterval(reload, Math.max(60, data.refresh_in_seconds) * 1000);
    return () => window.clearInterval(timer);
  }, [data, reload]);
  // Keep the same section keys when the server supplies the titles and grouping.
  const sections: WorkDay["sections"] = data?.sections ?? [
    { id: "needs_you", title: "Needs you" },
    { id: "goals", title: "Goals" },
    { id: "commitments", title: "Commitments" },
    { id: "projects", title: "Projects" },
    { id: "steps", title: "Steps" },
    { id: "updates", title: "Updates" },
  ];
  const unavailable = (label: string) => q.loading
    ? <Loading label={label} compact />
    : <p className="muted small">Retry the work day above to see {label}.</p>;
  const bodies: Record<string, ReactNode> = {
    needs_you: data ? <NeedsYou day={data} /> : unavailable("what needs you"),
    goals: <Goals />,
    commitments: <Commitments day={data} />,
    projects: <Projects day={data} />,
    steps: data ? <Steps day={data} /> : unavailable("today’s steps"),
    updates: <Updates />,
  };
  return (
    <div className="stack workday">
      <State q={q} label="your work day">{(day) => <Age day={day} />}</State>
      {sections.map((s) => bodies[s.id] && (
        <Section key={s.id} title={s.title} block={`workday-${s.id.replace("_", "-")}`}>
          {s.warning && <BlockError label={s.title} error={s.warning} retry={reload} busy={q.loading} />}
          {!(s.warning && (s.id === "steps" || (s.id === "needs_you" && !data?.needs_you.length))) && bodies[s.id]}
        </Section>
      ))}
    </div>
  );
}
