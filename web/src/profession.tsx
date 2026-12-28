import { useState } from "react";
import type { ReactNode } from "react";
import { useAct } from "./act";
import { ActStatus } from "./act-status";
import { api, webUrl } from "./api";
import type { ProfessionCell, ProfessionSample, ProfessionSwitch } from "./api";
import { useData } from "./useData";
import { DataTable, Empty, Section, State } from "./views";

// US-131: is a switch to another profession realistic? One question in, one report out. The numbers and tables come
// from careerbrew.jobs.profession, the same ones as the CLI's report page; this file only asks, shows and labels.

type Letter = "r" | "w" | "-";
const LETTER: Record<string, Letter> = { right: "r", wrong: "w" };
const PLACE_NAMES: Record<string, string> = { remote: "Remote", hybrid: "Hybrid", office: "Office", any: "Any" };
const LEVEL_NAMES: Record<string, string> = { none: "No degree", diploma: "Diploma", bachelor: "Bachelor's", master: "Master's", phd: "PhD" };
const STATES: Record<string, string> = { "not shown": "Not shown", "not checked": "No estimate yet" };

function ruleName(rule: string): string {
  if (rule === "ask-first") return "Ask first";
  const [kind, meaning] = rule.split(":");
  return meaning ? `Openings for ${meaning.replace(/-/g, " ")}` : `${kind[0].toUpperCase()}${kind.slice(1)}`;
}

function Cell({ cell }: { cell: ProfessionCell }) {
  if (typeof cell === "string") return <>{cell}</>;
  const url = webUrl(cell[1]);
  return url ? <a href={url} rel="noreferrer noopener" target="_blank">{cell[0]}</a> : <>{cell[0]}</>;
}

function Ask({ d, busy, onAsk }: { d: ProfessionSwitch; busy: boolean; onAsk: (body: Record<string, unknown>) => void }) {
  const q = d.report?.question;
  const [f, setF] = useState({
    from: q?.from ?? "", to: q?.to ?? "", country: q?.country ?? "CA", place: q?.place ?? "remote", meanings: (q?.meanings ?? []).join("\n"),
    education: String(d.me.education ?? ""), pay_floor: String(d.me.pay_floor ?? ""), current_base: String(d.me.current_base ?? ""), currency: String(d.me.currency ?? ""),
  });
  const set = (key: keyof typeof f) => (e: { target: { value: string } }) => setF({ ...f, [key]: e.target.value });
  const submit = () => {
    // A new target job drops the old meanings, unless the owner wrote new ones.
    const kept = q && f.to.trim() !== q.to && f.meanings === q.meanings.join("\n") ? "" : f.meanings;
    const me = Object.fromEntries((["education", "pay_floor", "current_base", "currency"] as const).filter((k) => f[k].trim() !== String(d.me[k] ?? "")).map((k) => [k, f[k].trim()]));
    onAsk({ action: "check", from: f.from, to: f.to, country: f.country, place: f.place, meanings: kept.split("\n").map((m) => m.trim()).filter(Boolean), me });
  };
  return (
    <form className="goal-form" aria-label="Ask about a profession" onSubmit={(e) => { e.preventDefault(); submit(); }}>
      <label className="field-block">Your job now<input aria-label="Your job now" value={f.from} maxLength={80} onChange={set("from")} placeholder="e.g. Software developer" /></label>
      <label className="field-block">The job you want<input aria-label="The job you want" value={f.to} maxLength={80} onChange={set("to")} placeholder="e.g. Data scientist" /></label>
      <label className="field-block">Country<select aria-label="Country" value={f.country} onChange={set("country")}>{d.countries.map(([code, name]) => <option key={code} value={code}>{name}</option>)}</select></label>
      <label className="field-block">Where you work<select aria-label="Where you work" value={f.place} onChange={set("place")}>{d.places.map((p) => <option key={p} value={p}>{PLACE_NAMES[p] ?? p}</option>)}</select></label>
      <details className="row-details">
        <summary>Your side: education and pay (stays on this machine)</summary>
        <div className="goal-form">
          <label className="field-block">Education<select aria-label="Education" value={f.education} onChange={set("education")}>{!d.me.education && <option value="">Not set</option>}{d.levels.map((l) => <option key={l} value={l}>{LEVEL_NAMES[l] ?? l}</option>)}</select></label>
          <label className="field-block">Lowest yearly base pay you accept<input aria-label="Lowest yearly base pay you accept" type="number" min={1} value={f.pay_floor} onChange={set("pay_floor")} /></label>
          <label className="field-block">Your yearly base pay now<input aria-label="Your yearly base pay now" type="number" min={1} value={f.current_base} onChange={set("current_base")} /></label>
          <label className="field-block">Currency of your pay<input aria-label="Currency of your pay" value={f.currency} maxLength={3} onChange={set("currency")} placeholder="e.g. CAD" /></label>
        </div>
      </details>
      <details className="row-details">
        <summary>What the job can mean (optional)</summary>
        <label className="field-block">One meaning per line: name=job title, job title<textarea aria-label="One meaning per line: name=job title, job title" rows={3} value={f.meanings} onChange={set("meanings")} placeholder="AI engineer=ai engineer, applied ai engineer" /></label>
      </details>
      <p className="muted small">Only the job names and the country go to public job sites.</p>
      <div className="buttons"><button className="primary" type="submit" disabled={busy || !f.from.trim() || !f.to.trim()}>Check this switch</button></div>
    </form>
  );
}

type Marks = Record<string, Letter>;
interface SampleProps { s: ProfessionSample; busy: boolean; status: ReactNode; onSave: (marks: Marks) => void }

// The rows of one sample: each says what careerbrew read, and the owner marks it. Only the marks made here are kept and
// sent; every other row shows its saved label, so a mark made in the CLI or in another tab is never overwritten.
// State scope: component-instance; the key in Sample starts it again when a saved label or a row changes.
function SampleRows({ s, busy, status, onSave }: SampleProps) {
  const [marks, setMarks] = useState<Marks>({});
  const [early, setEarly] = useState(false);  // "Save marks" was pressed before any row was marked: nothing is sent
  const none = Object.keys(marks).length === 0;
  const name = ruleName(s.rule);
  const shown = (r: ProfessionSample["rows"][number]): Letter => marks[r.id] ?? LETTER[r.label] ?? "-";
  return (
    <>
      <ol className="rows">{s.rows.map((r, i) => {
        const url = webUrl(r.url);
        const mark = (letter: Letter) => setMarks({ ...marks, [r.id]: shown(r) === letter ? "-" : letter });
        return (
          <li key={r.id} className="wrap-anywhere">
            <strong>{r.company}</strong>: {url ? <a href={url} rel="noreferrer noopener" target="_blank">{r.title}</a> : r.title}
            <div className="small">{r.claim}</div>
            <div className="buttons">
              <button type="button" className="chip" aria-label={`${name} row ${i + 1}: right`} aria-pressed={shown(r) === "r"} disabled={busy} onClick={() => mark("r")}>Right</button>
              <button type="button" className="chip" aria-label={`${name} row ${i + 1}: wrong`} aria-pressed={shown(r) === "w"} disabled={busy} onClick={() => mark("w")}>Wrong</button>
            </div>
          </li>
        );
      })}</ol>
      <div className="buttons"><button type="button" aria-label={`Save marks: ${name}`} disabled={busy} onClick={() => none ? setEarly(true) : onSave(marks)}>Save marks</button></div>
      {early && none ? <p className="small" role="status">Mark at least one row first.</p> : status}
    </>
  );
}

function Sample(props: SampleProps) {
  const { s } = props;
  const name = ruleName(s.rule);
  return (
    <details className="row-details">
      <summary>{name}: {s.status === "checked" ? `checked, ${s.right} of ${s.labelled} right` : s.status === "too many wrong" ? `not shown, ${s.labelled - s.right} of ${s.labelled} wrong` : `${s.labelled} of ${s.rows.length} rows marked`}</summary>
      <SampleRows key={s.rows.map((r) => `${r.id}:${r.label}`).join()} {...props} />
    </details>
  );
}

export function ProfessionSwitchBlock() {
  const q = useData(api.professionSwitch);
  const act = useAct();
  const [where, setWhere] = useState("ask");  // the sample being saved, or the question: its status shows beside its button
  const send = (body: Record<string, unknown>, at: string) => {
    setWhere(at);
    void act.run(() => api.askProfession(body)).then((r) => r && q.reload());
  };
  return (
    <State q={q} label="the profession check">
      {(d) => {
        const r = d.report;
        const waiting = r?.samples.filter((s) => s.rows.length > 0 && s.status === "not checked").length ?? 0;
        const withheld = r?.verdicts.filter((v) => v.state === "not shown").length ?? 0;
        const count = [waiting && `${waiting} to check`, withheld && `${withheld} not shown`].filter(Boolean).join(", ") || "checked";
        return (
          <Section title="Is another profession realistic?" block="profession" action={r ? <span className="count">{count}</span> : undefined}>
            <div className="stack">
              {r ? (
                <>
                  <p><strong>{r.question.from} to {r.question.to}</strong></p>
                  <ul className="tiles">{r.verdicts.map((v) => (
                    <li key={v.name} className="tile">
                      <div className="row-head"><strong>{v.name}</strong><span className="tag">{v.estimate ? `Estimate: ${v.estimate}` : STATES[v.state] ?? "No estimate"}</span></div>
                      <div>{v.text}</div>
                      {v.first_step && <div className="small">First step: {v.first_step}</div>}
                      {v.stop_after !== null && <div className="small">Change course after {v.stop_after} applications with no interview.</div>}
                    </li>
                  ))}</ul>
                  {waiting > 0 && <p className="callout">Mark each sample row right or wrong. An estimate shows only after its samples are complete.</p>}
                  <h3>Check the samples</h3>
                  {r.samples.filter((s) => s.rows.length > 0).map((s) => (
                    <Sample key={`${r.id}-${s.rule}`} s={s} busy={act.busy} status={where === s.rule && <ActStatus act={act} label="Saving your marks…" />} onSave={(marks) => send({ action: "label", id: r.id, rule: s.rule, marks }, s.rule)} />
                  ))}
                  <h3>Behind the answer</h3>
                  {r.tables.map((t) => (
                    <details key={t.title} className="row-details">
                      <summary>{t.title}</summary>
                      {t.rows.length ? (
                        <DataTable>
                          <thead><tr>{t.headers.map((h) => <th key={h}>{h}</th>)}</tr></thead>
                          <tbody>{t.rows.map((row, i) => <tr key={i}>{row.map((c, j) => <td key={j}><Cell cell={c} /></td>)}</tr>)}</tbody>
                        </DataTable>
                      ) : <Empty>{t.empty}</Empty>}
                    </details>
                  ))}
                  <h3>Ask again</h3>
                </>
              ) : <Empty>Ask one question: can you move from your job to another one? careerbrew counts live postings and shows the rows behind each number.</Empty>}
              <Ask key={r ? `${r.id}-${r.at}` : "first"} d={d} busy={act.busy} onAsk={(body) => send(body, "ask")} />
              {where === "ask" && <ActStatus act={act} label="Reading public job sites. This can take a few minutes…" />}
            </div>
          </Section>
        );
      }}
    </State>
  );
}
