import { useEffect, useRef, useState } from "react";
import { About } from "./about";
import { api, ApiError, localStamp } from "./api";
import type { Goal, Goals, GrowthReport, Rating, Step, SubmitResult } from "./api";
import { explain, useAct } from "./act";
import { ActStatus } from "./act-status";
import { useData } from "./useData";
import { friendlyDay } from "./dates";
import { capturePanel } from "./desktop/panel";
import { InterviewVim } from "./desktop/WorkPanel";
import { cardKey, keepDates, withCode } from "./text";
import { DataTable, Empty, Loading, Markdown, RefreshError, ReportProblem, Section, Stat, State } from "./views";

// ---------- teacher mode: one step at a time ----------

function Elapsed({ since }: { since: string }) {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const t = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(t);
  }, []);
  const s = Math.max(0, Math.round((now - Date.parse(since)) / 1000));
  return <span className="count" aria-label="Time on this step">{Math.floor(s / 60)}:{String(s % 60).padStart(2, "0")}</span>;
}

function CodeEditor({ value, onChange }: { value: string; onChange: (v: string) => void }) {
  const ref = useRef<HTMLTextAreaElement>(null);
  const leave = useRef(false); // Escape was the last key: the next Tab leaves the editor (WCAG 2.1.2)
  return (
    <>
    <textarea
      ref={ref} className="code-editor" aria-label="Your solution" spellCheck={false} value={value}
      aria-describedby="code-editor-keys"
      onChange={(e) => onChange(e.target.value)}
      onBlur={() => { leave.current = false; }}
      onKeyDown={(e) => {
        if (e.key === "Shift") return; // Escape, then Shift+Tab, goes back
        const out = leave.current;
        leave.current = e.key === "Escape";
        if (e.key !== "Tab" || out) return;
        e.preventDefault(); // Tab indents, like an editor
        const el = e.currentTarget;
        const { selectionStart: a, selectionEnd: b } = el;
        onChange(value.slice(0, a) + "    " + value.slice(b));
        requestAnimationFrame(() => { if (ref.current) ref.current.selectionStart = ref.current.selectionEnd = a + 4; });
      }}
    />
    <p id="code-editor-keys" className="muted small">Tab indents. To leave the editor, press Escape, then Tab.</p>
    </>
  );
}

// Code typed for an exercise survives failed attempts, reloads, and restarts: it is saved to the
// encrypted data folder (teach/drafts.json) through the API, never in browser storage. A failed save
// shows "Not saved" by the editor until a later save succeeds (issue #857).
const drafts = new Map<string, string>();
const saveTimers = new Map<string, ReturnType<typeof setTimeout>>();
const saveErrors = new Map<string, string>();
const saveListeners = new Map<string, (error: string | null) => void>();
function saveDraft(id: string, code: string) {
  clearTimeout(saveTimers.get(id));
  saveTimers.set(id, setTimeout(() => {
    api.teachDraft(id, code).then(
      () => {
        if (drafts.get(id) !== code) return;
        saveErrors.delete(id);
        saveListeners.get(id)?.(null);
      },
      (e: unknown) => {
        if (drafts.get(id) !== code) return;
        const reason = explain(e);
        saveErrors.set(id, reason);
        saveListeners.get(id)?.(reason);
      },
    );
  }, 500));
}

// The panel key of the link that loaded this page. Browser-page scope. With tab storage disabled it is
// the only trace of a desktop panel once the owner moves to another view.
const openedAsPanel = capturePanel();

// The browser's own code field. A desktop panel uses DesktopAnswer instead.
function BrowserAnswer({ ex, onDone }: { ex: NonNullable<Step["exercise"]>; onDone: (r: Record<string, unknown>) => Promise<void> }) {
  const [code, setCodeState] = useState(() => drafts.get(ex.id) ?? ex.starter);
  const [saveError, setSaveError] = useState<string | null>(() => saveErrors.get(ex.id) ?? null);
  useEffect(() => {
    const onSave = (error: string | null) => setSaveError(error);
    saveListeners.set(ex.id, onSave);
    const current = saveErrors.get(ex.id) ?? null;
    setSaveError((prev) => (prev === current ? prev : current));
    return () => { if (saveListeners.get(ex.id) === onSave) saveListeners.delete(ex.id); };
  }, [ex.id]);
  const setCode = (v: string) => { drafts.set(ex.id, v); setCodeState(v); saveDraft(ex.id, v); };
  const [busy, setBusy] = useState(false);
  return (
    <>
      <CodeEditor value={code} onChange={setCode} />
      {saveError && <p className="error" role="alert">Not saved: {withCode(saveError)}</p>}
      <div className="buttons">
        <button className="primary" disabled={busy} onClick={() => { setBusy(true); void onDone({ code }).finally(() => setBusy(false)); }}>{busy ? "Running…" : "Run and submit"}</button>
        <span className="muted small">Runs locally with time and memory limits. Graded on correctness, then complexity, then readability.</span>
      </div>
    </>
  );
}

// A desktop panel: the answer is written in Interview Vim and graded from the chat that runs /work. The page
// sends no code, saves no draft and names no path to the server.
function DesktopAnswer({ ex, onReload }: { ex: NonNullable<Step["exercise"]>; onReload: () => void }) {
  const overview = useData(api.overview);
  const role = overview.data?.role;
  if (!role && overview.loading) return <Loading label="the machine role" />;
  return (
    <>
      {/* The panel button opens this exercise on a personal machine only. Elsewhere it opens general practice. */}
      {role === "personal"
        ? <InterviewVim expected={ex.id} />
        : <p className="callout">To write your answer, type in your /work chat: <code>Open exercise {ex.id} in Interview Vim</code></p>}
      <p>When your answer is ready, save and close Vim with <code>:wq</code>. Then type in your /work chat: <code>Grade my saved exercise {ex.id}</code></p>
      <p className="muted small">Only you decide when to submit. Saving or closing Vim sends nothing.</p>
      <div className="buttons"><button type="button" onClick={onReload}>Load the current step</button></div>
    </>
  );
}

function ExerciseStep({ step, onDone, onReload }: { step: Step; onDone: (r: Record<string, unknown>) => Promise<void>; onReload: () => void }) {
  const ex = step.exercise!;
  const desktop = !!(capturePanel() || openedAsPanel);
  return (
    <div className="stack">
      <Markdown text={ex.statement} />
      <pre className="code">{ex.signature}</pre>
      {ex.tests.length > 0 && (
        <DataTable><thead><tr><th>Example input</th><th>Expected</th><th>Note</th></tr></thead>
          <tbody>{ex.tests.map((t, i) => <tr key={i}><td><code>{JSON.stringify(t.args)}</code></td><td><code>{JSON.stringify(t.expected)}</code></td><td className="muted small">{t.note}</td></tr>)}</tbody></DataTable>
      )}
      {ex.watch_out && ex.watch_out.length > 0 && (
        <div className="callout"><strong>Watch out</strong> (mistakes you have made before):<ul>{ex.watch_out.map((w, i) => <li key={i}>{w}</li>)}</ul></div>
      )}
      {ex.worked_example && (
        <details className="callout" open><summary><strong>Worked example: {ex.worked_example.title}</strong> (same pattern, already solved)</summary>
          <Markdown text={ex.worked_example.statement} /><pre className="code">{ex.worked_example.solution}</pre>
          <p className="muted small">Read it line by line: what does each line do, and why? Then use the same idea here.</p>
        </details>
      )}
      {ex.hints.length > 0 && <div className="callout"><strong>Hints unlocked</strong><ol className="list small">{ex.hints.map((h) => <li key={h}>{h}</li>)}</ol></div>}
      {desktop ? <DesktopAnswer ex={ex} onReload={onReload} /> : <BrowserAnswer ex={ex} onDone={onDone} />}
    </div>
  );
}

function Result({ r }: { r: SubmitResult }) {
  const g = r.grade;
  return (
    <div className="stack">
      <div className="stats">
        <Stat label="Tests" value={`${g.passed}/${g.total}`} />
        <Stat label="Score" value={`${Math.round(g.score * 100)}%`} />
        <Stat label="Complexity" value={g.complexity ? (g.complexity.ok ? "ok" : "too slow") : "—"} sub={g.complexity?.expected} />
        {!g.correct || g.style_checked === false
          ? <Stat label="Style" value="Not checked" />
          : <Stat label="Style" value={g.style.length ? g.style.length : "clean"} sub={g.style.join(", ")} />}
      </div>
      {r.error && <p className="callout callout-error">{r.error}</p>}
      {r.failing.length > 0 && (
        <DataTable><thead><tr><th>Input</th><th>Expected</th><th>Got</th></tr></thead>
          <tbody>{r.failing.map((f) => <tr key={f.i}><td><code>{JSON.stringify(f.args)}</code></td><td><code>{JSON.stringify(f.expected)}</code></td><td><code>{f.error ? `${f.error}${f.line ? ` (line ${f.line})` : ""}` : f.got}</code></td></tr>)}</tbody></DataTable>
      )}
      {r.solution && <details><summary>Reference solution</summary><pre className="code">{r.solution}</pre></details>}
    </div>
  );
}

function CardStep({ step, onDone }: { step: Step; onDone: (r: Record<string, unknown>) => Promise<void> }) {
  const [shown, setShown] = useState(false);
  const c = step.card!;
  useEffect(() => {
    const on = (e: KeyboardEvent) => {
      const key = cardKey(e);
      if (!shown && key === " ") { e.preventDefault(); setShown(true); return; }
      const r = ({ "1": "again", "2": "hard", "3": "good", "4": "easy" } as Record<string, Rating>)[key ?? ""];
      if (shown && r) void onDone({ rating: r });
    };
    window.addEventListener("keydown", on);
    return () => window.removeEventListener("keydown", on);
  });
  return (
    <div className="flashcard">
      <p className="question">{c.question}</p>
      {shown ? (
        <>
          <pre className="answer">{c.answer}</pre>
          {c.explanation && <details className="explain"><summary>Explanation</summary><Markdown text={c.explanation} />{c.explanation_id && <ReportProblem id={c.explanation_id} />}</details>}
          <div className="grades">{(["again", "hard", "good", "easy"] as Rating[]).map((r, i) => <button key={r} className={`grade grade-${r}`} onClick={() => void onDone({ rating: r })}><kbd>{i + 1}</kbd> {r[0].toUpperCase() + r.slice(1)}</button>)}</div>
        </>
      ) : <button className="primary reveal" aria-label="Show answer (Space)" onClick={() => setShown(true)}>Show answer <kbd>Space</kbd></button>}
    </div>
  );
}

// A drill: read, answer, then tick what your answer covered. The criteria show only after the answer is sent.
function DrillStep({ step, onDone }: { step: Step; onDone: (r: Record<string, unknown>) => Promise<void> }) {
  const d = step.drill!;
  const [answer, setAnswer] = useState("");
  const [sent, setSent] = useState(false);
  const [met, setMet] = useState<string[]>([]);
  const tick = (id: string) => setMet((m) => (m.includes(id) ? m.filter((x) => x !== id) : [...m, id]));
  return (
    <div className="stack">
      {d.teach && <Markdown text={d.teach} />}
      <label className="field-block">{d.prompt}<textarea aria-label="Your answer" readOnly={sent} value={answer} onChange={(e) => setAnswer(e.target.value)} placeholder={`Answer in your own words (about ${d.minutes} min)`} /></label>
      {sent ? (
        <>
          <fieldset className="plain stack">
            <legend>Tick each point your answer covered</legend>
            {d.criteria.map((c) => <label key={c.id}><input type="checkbox" checked={met.includes(c.id)} onChange={() => tick(c.id)} /> {c.text}</label>)}
          </fieldset>
          <div className="buttons"><button className="primary" onClick={() => void onDone({ answer, met })}>Save score</button></div>
        </>
      ) : (
        <div className="buttons"><button className="primary" disabled={!answer.trim()} onClick={() => setSent(true)}>Show checklist</button><button onClick={() => void onDone({ skip: true })}>Skip this drill</button></div>
      )}
    </div>
  );
}

function StepBody({ step, onDone, onReload }: { step: Step; onDone: (r: Record<string, unknown>) => Promise<void>; onReload: () => void }) {
  const [text, setText] = useState("");
  switch (step.kind) {
    case "goal":
      return <p className="callout">Set your upcoming goal in <a href="#/goals">Goals</a>, or run <code>{step.setup}</code>. Lessons start once a goal is set.</p>;
    case "lesson":
      return (
        <div className="stack">
          <Markdown text={step.lesson ?? ""} />
          {step.guides?.length ? (
            <ul className="guides" aria-label="Read more">
              {step.guides.map((g) => <li key={g.url}><a href={g.url} target="_blank" rel="noreferrer noopener">Read more: {g.title}</a></li>)}
            </ul>
          ) : null}
          {step.example && (
            <details className="callout" open><summary><strong>Example: {step.example.title}</strong></summary>
              <Markdown text={step.example.statement} /><pre className="code">{step.example.solution}</pre></details>
          )}
          <label className="field-block">{step.prompt}<textarea aria-label="Explain it back" value={text} onChange={(e) => setText(e.target.value)} placeholder="Explain it in your own words" /></label>
          <div className="buttons"><button className="primary" disabled={!text.trim()} onClick={() => void onDone({ confirmed: true, explanation: text })}>I understand it</button><button onClick={() => void onDone({ confirmed: false })}>Not yet</button></div>
        </div>
      );
    case "exercise":
      return <ExerciseStep key={step.exercise!.id} step={step} onDone={onDone} onReload={onReload} />;
    case "drill":
      return <DrillStep key={step.drill!.id} step={step} onDone={onDone} />;
    case "card":
      return <CardStep key={step.card!.id} step={step} onDone={onDone} />;
    case "validate":
      return (
        <div className="stack">
          <p><strong>Your answer:</strong> {step.card!.answer}</p>
          {step.card!.explanation ? <details open><summary>Explanation to compare with</summary><Markdown text={step.card!.explanation} /></details> : <p className="muted small">No public explanation yet; check it against what you know.</p>}
          <textarea aria-label="Corrected answer" value={text} onChange={(e) => setText(e.target.value)} placeholder="If your answer is wrong or unclear, write the fix here" />
          <div className="buttons"><button className="primary" onClick={() => void onDone({ decision: "keep" })}>It is right: keep</button><button disabled={!text.trim()} onClick={() => void onDone({ decision: "fix", answer: text })}>Save my fix</button><button onClick={() => void onDone({ decision: "drop" })}>Drop it</button></div>
        </div>
      );
    case "approve":
      return (
        <div className="stack">
          <p className="muted small">Requested by {step.approval!.by} · {keepDates(localStamp(step.approval!.at))}</p>
          {step.approval!.detail && <Markdown text={step.approval!.detail} />}
          <input aria-label="Note for the agent" value={text} onChange={(e) => setText(e.target.value)} placeholder="Optional note for the agent" />
          <div className="buttons"><button className="primary" onClick={() => void onDone({ decision: "approved", note: text })}>Approve</button><button onClick={() => void onDone({ decision: "rejected", note: text })}>Reject</button></div>
        </div>
      );
    case "resume":
      return (
        <div className="stack">
          <p><strong>{step.job!.title}</strong> at {step.job!.company}{step.job!.url && <> · <a href={step.job!.url} target="_blank" rel="noreferrer noopener">open the posting</a></>}</p>
          <ol className="list">{(step.checklist ?? []).map((c) => <li key={c}>{c}</li>)}</ol>
          <div className="buttons"><button className="primary" onClick={() => void onDone({ sent: true })}>I sent it</button><button onClick={() => void onDone({ sent: false })}>Skip for now</button></div>
        </div>
      );
    case "mistake":
      return (
        <div className="stack">
          <p className="callout callout-warn">{step.mistake!.detail}</p>
          <p><strong>How to prevent it:</strong> {step.mistake!.tip}</p>
          <div className="buttons"><button className="primary" onClick={() => void onDone({})}>Got it</button></div>
        </div>
      );
    default:
      return step.summary ? <p className="muted">Today: {step.summary.steps} step(s), {step.summary.minutes} min.</p> : null;
  }
}

// What a step is, without the time the server read it: the cached and the fresh answer of one step share it.
function stepId(s: Step): string {
  return `${s.kind}:${s.card?.id ?? s.exercise?.id ?? s.approval?.id ?? s.mistake?.at ?? s.drill?.id ?? s.job?.posting_id ?? s.pattern ?? s.title}`;
}

export function TeachView() {
  const q = useData(api.teach);
  const [step, setStep] = useState<Step | null>(null);
  const [message, setMessage] = useState("");
  const [result, setResult] = useState<SubmitResult | null>(null);
  const [fb, setFb] = useState("");
  const [fbSent, setFbSent] = useState(false);
  const current = step ?? q.data?.step ?? null;
  // The step this view loaded shows from the page's cache first (issue #142), and the server stamps `started` on
  // every read, so it is keyed on what it is: the fresh answer keeps what the owner typed. A step the teacher hands
  // out after an answer is always new.
  const stepKey = step ? `next:${step.started}` : current ? `loaded:${stepId(current)}` : "";
  const act = useAct();
  const fbAct = useAct();
  // The previous reply takes precedence over the GET until it is cleared.
  const reload = () => {
    setStep(null);
    setMessage("");
    setResult(null);
    q.reload();
  };
  const done = async (r: Record<string, unknown>) => {
    if (!current) return;
    const reply = await act.run(async () => {
      try {
        return await api.teachComplete(current, r);
      } catch (error) {
        if (error instanceof ApiError && error.status === 400 && error.message.includes("This is no longer the current step")) {
          reload();
        }
        throw error;
      }
    });
    if (!reply) return;
    setMessage(reply.message);
    setResult(reply.result ?? null);
    setStep(reply.next);
    q.reload(); // refresh today's steps and minutes
  };
  return (
    <div className="split split-main">
      <div className="stack" data-block="step">
        <State q={q} label="your next step">
          {() => current && <>
            <About block="step" />
            {message && <p className="callout teacher-says" role="status"><strong>Teacher:</strong> {message}</p>}
            {result && <Section title="Your last attempt"><Result r={result} /></Section>}
            {/* a card shows its question once, in the card itself; the block is named for what you do */}
            <Section title={current.kind === "card" ? "Recall this card" : current.title} className="study" action={current.kind !== "done" ? <Elapsed key={current.started} since={current.started} /> : undefined}>
              <p className="muted small step-why"><span className="tag">{current.kind_label ?? current.kind}</span> {current.why}</p>
              <fieldset className="plain" disabled={act.busy}><StepBody key={stepKey} step={current} onDone={done} onReload={reload} /></fieldset>
              <ActStatus act={act} label="Checking…" />
            </Section>
          </>}
        </State>
      </div>
      <div className="stack">
        <GoalCard />
        {!q.data && q.loading && <Loading label="today’s steps" />}
        {q.data && <Section title="Today" block="today-steps">
          <div className="stats">
            <Stat label="Steps" value={q.data.summary.steps} />
            <Stat label="Minutes" value={q.data.summary.minutes} />
          </div>
          <p className="muted small">Mistakes that repeated: {q.data.summary.mistake_repeat_rate === null ? "none yet" : `${Math.round(q.data.summary.mistake_repeat_rate * 100)}%`}</p>
        </Section>}
        <Section title="Help the teacher improve" block="feedback">
          {!current && q.error && <p className="muted small">Retry the next step to send feedback about it.</p>}
          {current && (fbSent ? <p className="muted small" role="status">Thanks. It becomes a fix in the next teacher update; most fixes come from what the teacher notices on its own.</p> : (
            <form className="stack" onSubmit={(e) => { e.preventDefault(); void fbAct.run(() => api.teachFeedback(fb, current.kind)).then((r) => r !== undefined && setFbSent(true)); }}>
              <textarea aria-label="Feedback for the teacher" value={fb} onChange={(e) => setFb(e.target.value)} placeholder="What should the teacher do differently?" />
              <button type="submit" disabled={fbAct.busy || !fb.trim()}>Send feedback</button>
              <ActStatus act={fbAct} label="Sending…" />
            </form>
          ))}
          <Improvements />
        </Section>
      </div>
    </div>
  );
}

function Improvements() {
  const q = useData(api.improvements);
  if (!q.data && q.error) return <State q={q} label="what the teacher noticed" compact>{() => null}</State>;
  const warning = <RefreshError q={q} label="what the teacher noticed" />;
  if (!q.data?.improvements.length) return warning;
  return (
    <>
    {warning}
    <details><summary>What the teacher noticed ({q.data.improvements.length})</summary>
      <ul className="list small">{q.data.improvements.slice(0, 10).map((i, n) => <li key={n}><span className="tag">{i.signal}</span> {i.proposal}{i.auto && <span className="muted"> ({i.auto})</span>}</li>)}</ul>
    </details>
    </>
  );
}

function GoalCard() {
  const q = useData(api.goals);
  return (
    <Section title="Upcoming goal" block="goal" action={<a className="small" href="#/goals">Change</a>}>
      <State q={q} label="your upcoming goal">
        {(d) => d.upcoming ? (
          <>
            <p className="next-how"><strong>{d.upcoming.title}</strong></p>
            <p className="muted small">{d.days_left !== null ? `${d.days_left} ${d.days_left === 1 ? "day" : "days"} left · ` : ""}{d.upcoming.minutes_per_day} min a day · focus: {d.focus.why}</p>
          </>
        ) : <Empty>No upcoming goal yet. <a href="#/goals">Set one</a>; the teacher and your schedule follow it.</Empty>}
      </State>
    </Section>
  );
}

// ---------- goals: only the owner sets them ----------

export function GoalsView() {
  const q = useData(api.goals);
  // The page's cache shows the last answer first (issue #142). The fresh answer reaches the same form, which keeps
  // what the owner typed and takes the fresh lists: a save never drops a goal added elsewhere in the meantime.
  return <State q={q} label="your goals">{(d: Goals) => <GoalsForm data={d} reload={q.reload} />}</State>;
}

const KIND_LABELS: Record<string, string> = {
  interview: "Prepare for an interview",
  learn: "Learn a topic",
  "job-search": "Run a job search",
  promotion: "Get promoted",
  custom: "Something else",
  grow: "Grow into a skill at my current job",
};

const GROW_GOAL: Goal = { kind: "grow", title: "Grow into AI engineering", date: "", company: "", topics: ["ai engineering"], minutes_per_day: 30 };

// US-133: the offer on a corporate machine with no grow goal, else the growth report. Saving stays the owner's click.
function Growth({ report, corporate, fill }: { report: GrowthReport; corporate: boolean; fill: () => void }) {
  const s = report.share;
  if (report.error) {
    return (
      <Section title="Growing into AI engineering" block="growth">
        <p className="muted small" role="alert">{report.error}</p>
      </Section>
    );
  }
  if (!report.goal || !s) {
    return corporate ? (
      <Section title="Growing into AI engineering" block="growth">
        <p className="muted small">Set a growth goal, and your work priorities move toward AI engineering step by step.</p>
        <button type="button" onClick={fill}>Fill in this goal</button>
      </Section>
    ) : null;
  }
  return (
    <Section title="Growing into AI engineering" block="growth">
      <p className="next-how"><strong>{s.now === null ? s.now_why : `${s.now}% AI work`}</strong></p>
      <p className="muted small">Finished in the last 28 days. Target: {s.target}%. Open tasks: {s.open === null ? s.open_why : `${s.open}%`}.</p>
      {report.tasks && report.tasks.length > 0 && (
        <>
          <h3>Top AI tasks</h3>
          <ul className="list small">{report.tasks.map((t) => <li key={t.id}><span className="tag">{t.area_label ?? t.area}</span> {t.title ?? t.id_label ?? t.id}</li>)}</ul>
        </>
      )}
      <h3>Next moves</h3>
      <ul className="list small">{report.moves?.map((m) => <li key={m.area}><strong>{m.move}</strong>. {m.benefit}. First step: {m.first_step}</li>)}</ul>
      <details><summary>Areas</summary>
        <ul className="list small">{report.areas?.map((a) => <li key={a.id}>{a.title}: {a.lesson ? "learned" : "not learned yet"}, {a.solved}/{a.exercises} exercises, {a.done_tasks} work tasks</li>)}</ul>
      </details>
    </Section>
  );
}

function GoalsForm({ data, reload }: { data: Goals; reload: () => void }) {
  const blank: Goal = { kind: "interview", title: "", date: "", company: "", topics: [], minutes_per_day: 90 };
  const [queue, setQueue] = useState<Goal[]>(data.queue);
  const [editing, setEditing] = useState<number | null>(data.queue.length ? null : -1); // -1 = new goal
  const [g, setG] = useState<Goal>(blank);
  const [topics, setTopics] = useState("");
  const [lt, setLt] = useState(data.long_term);
  const [newLt, setNewLt] = useState("");
  const [msg, setMsg] = useState("");
  const [plan, setPlan] = useState(data.plan ?? null);
  const [currentId, setCurrentId] = useState(data.upcoming?.id ?? null);
  // A new answer (the fresh one after the cached one, or a reload) replaces the lists the server owns. The draft
  // stays; an edit stays on its goal, found by id, and becomes a new goal if that goal is gone.
  const [shown, setShown] = useState(data);
  if (data !== shown) {
    setShown(data);
    setQueue(data.queue);
    setLt(data.long_term);
    setCurrentId(data.upcoming?.id ?? null);
    if (editing !== null && editing >= 0) setEditing(data.queue.findIndex((x) => x.id === queue[editing]?.id));
  }
  const open = (i: number) => {
    const src = i >= 0 ? queue[i] : blank;
    setG({ ...blank, ...src });
    setTopics((src.topics ?? []).join(", "));
    setEditing(i);
  };
  const act = useAct();
  const ltAct = useAct();
  const overview = useData(api.overview);
  const growth = useData(api.growth);
  const titleInput = useRef<HTMLInputElement>(null);
  const fillGrowth = () => {
    setG(GROW_GOAL);
    setTopics(GROW_GOAL.topics?.join(", ") ?? "");
    setEditing(-1);
    setTimeout(() => titleInput.current?.focus()); // after the form is on screen
  };
  // Every save sends a whole list, so it names the list it was built on. An old one is refused: show the new one.
  const save = (body: Parameters<typeof api.saveGoals>[0]) => api.saveGoals(body).catch((e: unknown) => {
    if (e instanceof ApiError && e.status === 409) reload();
    throw e;
  });
  const saveQueue = async (next: Goal[]) => {
    setMsg("");
    const r = await act.run(() => save({ queue: next, seen: { queue } }));
    if (!r) return;
    setQueue(r.queue);
    setCurrentId(r.upcoming?.id ?? null);
    setPlan(r.plan ?? null);
    setEditing(null);
    growth.reload();
    setMsg("Saved. Today's schedule and the teacher now follow " + (r.upcoming ? `"${r.upcoming.title}"` : "your plan") + ".");
  };
  const savedDate = editing !== null && editing >= 0 ? queue[editing]?.date : null;
  const minDate = savedDate && g.date === savedDate ? undefined : data.today;
  const submit = () => {
    const goal = { ...g, topics: topics.split(",").map((t) => t.trim()).filter(Boolean), date: g.date || null, company: g.company || null };
    void saveQueue(editing !== null && editing >= 0 ? queue.map((x, i) => (i === editing ? goal : x)) : [...queue, goal]);
  };
  const saveLt = async (items: Goals["long_term"]) => {
    const r = await ltAct.run(() => save({ long_term: items, seen: { long_term: lt } }));
    if (!r) return false;
    setLt(r.long_term);
    reload();
    return true;
  };
  return (
    <div className="split">
      <Section title="Upcoming goals" block="upcoming" action={<button type="button" onClick={() => open(-1)}>Add a goal</button>}>
        <p className="muted small">The nearest goal still ahead drives today's schedule and the teacher; when its date passes, the next one takes over.</p>
        <ul className="rows">{queue.map((x, i) => (
          <li key={x.id ?? i}>
            <div className="row-head">
              <span><strong>{x.title}</strong> {x.id === currentId && <span className="badge badge-keep">drives today</span>}<span className="muted small meta-line">{x.kind_label ?? x.kind}{x.date ? <>, <span className="nowrap">{friendlyDay(x.date)}</span></> : ""}, <span className="nowrap">{x.minutes_per_day} min/day</span></span></span>
              <span className="buttons"><button type="button" aria-label={`Edit ${x.title}`} onClick={() => open(i)}>Edit</button><button type="button" aria-label={`Remove ${x.title}`} disabled={act.busy} onClick={() => void saveQueue(queue.filter((_, j) => j !== i))}>Remove</button></span>
            </div>
          </li>
        ))}</ul>
        {queue.length === 0 && editing === null && <Empty>No upcoming goals. Add one; the teacher and your schedule follow it.</Empty>}
        {editing !== null && (
          <form className="goal-form" onSubmit={(e) => { e.preventDefault(); submit(); }}>
            <h3>{editing >= 0 ? "Edit goal" : "New goal"}</h3>
            <label className="field-block">What is it?<select aria-label="Goal kind" value={g.kind} onChange={(e) => setG({ ...g, kind: e.target.value })}>{data.kinds.map((k) => <option key={k} value={k}>{KIND_LABELS[k] ?? k}</option>)}</select></label>
            <label className="field-block">Title<input ref={titleInput} aria-label="Goal title" value={g.title} onChange={(e) => setG({ ...g, title: e.target.value })} placeholder="e.g. Onsite at Datadog" /></label>
            <label className="field-block">Date<input aria-label="Goal date" type="date" min={minDate} value={g.date ?? ""} onChange={(e) => setG({ ...g, date: e.target.value })} /></label>
            {g.kind === "interview" && <label className="field-block">Company<input aria-label="Company" value={g.company ?? ""} onChange={(e) => setG({ ...g, company: e.target.value })} /></label>}
            <label className="field-block">Topics (comma separated)<input aria-label="Topics" value={topics} onChange={(e) => setTopics(e.target.value)} placeholder="e.g. graphs, system design" /></label>
            <label className="field-block">Minutes a day<input aria-label="Minutes a day" type="number" min={10} max={600} value={g.minutes_per_day ?? 90} onChange={(e) => setG({ ...g, minutes_per_day: Number(e.target.value) })} /></label>
            <div className="buttons"><button className="primary" type="submit" disabled={act.busy}>Save and re-plan</button>{queue.length > 0 && <button type="button" onClick={() => setEditing(null)}>Cancel</button>}</div>
          </form>
        )}
        <ActStatus act={act} label="Saving and re-planning…" />
        {msg && <p className="muted small" role="status">{msg}</p>}
        {plan && (
          <details open><summary>Today, re-planned</summary>
            <ul className="rows">{plan.schedule.map((s) => <li key={s.task}><div className="row-head"><span>{s.title}</span><span className="muted small">{s.start.slice(11, 16)}–{s.end.slice(11, 16)}</span></div></li>)}</ul>
          </details>
        )}
      </Section>
      <div className="stack">
        <RefreshError q={growth} label="Growing into AI engineering" />
        {growth.data && <Growth report={growth.data} corporate={overview.data?.role === "corporate"} fill={fillGrowth} />}
        {!growth.data && growth.error && <State q={growth} label="Growing into AI engineering">{() => null}</State>}
        <Section title="Long-term goals" block="long-term">
          <ul className="rows">{lt.map((x, i) => <li key={x.text}><div className="row-head"><span>{x.text}{x.by ? <span className="muted small"> · by {x.by}</span> : null}</span><button type="button" disabled={ltAct.busy} onClick={() => void saveLt(lt.filter((_, j) => j !== i))}>Remove</button></div></li>)}</ul>
          {lt.length === 0 && <Empty>Only you set these. Add the outcomes you are working toward.</Empty>}
          <form className="search" onSubmit={(e) => { e.preventDefault(); if (newLt.trim()) void saveLt([...lt, { text: newLt.trim() }]).then((ok) => ok && setNewLt("")); }}>
            <input aria-label="New long-term goal" value={newLt} onChange={(e) => setNewLt(e.target.value)} placeholder="e.g. Staff engineer by 2027" />
            <button type="submit" disabled={ltAct.busy || !newLt.trim()}>Add</button>
          </form>
          <ActStatus act={ltAct} label="Saving…" />
        </Section>
      </div>
    </div>
  );
}
