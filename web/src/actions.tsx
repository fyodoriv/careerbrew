import { useEffect, useMemo, useState } from "react";
import { explain } from "./act";
import { actionFailure, api } from "./api";
import type { Action, ActionArg, ActionResult } from "./api";
import { friendlyDay } from "./dates";
import { withCode, withIds } from "./text";
import { useData } from "./useData";
import { CachedNote, Empty, RefreshError, Section, State } from "./views";

// Every careerbrew action, generated from the CLI: pick one, fill its form, run it. The CLI and agents run the same list.

function splitItems(text: string): string[] {
  return text.split(",").map((x) => x.trim()).filter(Boolean);
}

function ManyField({ arg, label, value, set }: { arg: ActionArg; label: string; value: unknown; set: (v: unknown) => void }) {
  const id = `arg-${arg.name}`;
  if (Array.isArray(value)) {
    const rows = value.map(String);
    return (
      <fieldset className="plain many-field">
        <legend>{label}</legend>
        {rows.map((row, i) => (
          <div className="many-row" key={i}>
            <input aria-label={`${fieldName(arg)} ${i + 1}`} aria-required={(i === 0 && arg.required) || undefined} type="text" value={row} placeholder={arg.help || undefined}
              onChange={(e) => set(rows.map((r, j) => (j === i ? e.target.value : r)))} />
            <button type="button" className="secondary" aria-label={`Remove ${fieldName(arg)} ${i + 1}`} disabled={rows.length === 1}
              onClick={() => set(rows.filter((_, j) => j !== i))}>Remove</button>
          </div>
        ))}
        <button type="button" className="secondary" onClick={() => set([...rows, ""])}>Add {fieldName(arg)}</button>
      </fieldset>
    );
  }
  const text = String(value ?? "");
  return (
    <div className="field many-field">
      <label htmlFor={id}>{label}</label>
      <input id={id} aria-label={fieldName(arg)} aria-required={arg.required || undefined} type="text" value={text} placeholder="comma-separated" onChange={(e) => set(e.target.value)} />
      <button type="button" className="secondary" onClick={() => set([text, ""])}>Add {fieldName(arg)}</button>
    </div>
  );
}

// One name for a field, seen and read aloud. aria-required says what "(required)" shows.
const fieldName = (arg: ActionArg) => arg.name_label ?? arg.name.replace(/_/g, " ");

function Field({ arg, value, set }: { arg: ActionArg; value: unknown; set: (v: unknown) => void }) {
  const label = `${fieldName(arg)}${arg.required ? " (required)" : ""}`;
  if (arg.kind === "flag") {
    return <label className="field"><input data-arg={arg.name} type="checkbox" aria-required={arg.required || undefined} checked={Boolean(value)} onChange={(e) => set(e.target.checked)} /> {label}</label>;
  }
  if (arg.kind === "choice" && arg.choices) {
    return (
      <label className="field">{label}
        <select data-arg={arg.name} aria-label={fieldName(arg)} aria-required={arg.required || undefined} value={String(value ?? "")} onChange={(e) => set(e.target.value)}>
          <option value="">—</option>
          {arg.choices.map((c) => <option key={c} value={c}>{arg.choices_labels?.[c] ?? c}</option>)}
        </select>
      </label>
    );
  }
  if (arg.many) return <ManyField arg={arg} label={label} value={value} set={set} />;
  const event = arg.name === "event_on";
  const numeric = arg.kind === "int" || arg.kind === "number";
  return (
    <label className="field">{label}
      <input data-arg={arg.name} aria-label={fieldName(arg)} aria-required={arg.required || undefined} title={event ? arg.help : undefined} type={numeric ? "number" : "text"} step={arg.kind === "number" ? "any" : numeric ? 1 : undefined} inputMode={arg.kind === "number" ? "decimal" : undefined} value={String(value ?? "")} placeholder={event ? "YYYY-MM-DD[THH:MM]" : arg.help}
        onChange={(e) => set(e.target.value)} />
    </label>
  );
}

function Runner({ action }: { action: Action }) {
  const [values, setValues] = useState<Record<string, unknown>>({});
  const [confirm, setConfirm] = useState(false);
  const [result, setResult] = useState<ActionResult | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [promiseChoices, setPromiseChoices] = useState<{ id: string; label: string }[] | null>(null);
  const [promiseNotes, setPromiseNotes] = useState<string[]>([]);
  const [promiseError, setPromiseError] = useState("");
  useEffect(() => {
    if (action.name !== "work.promise.accept") return;
    let active = true;
    void api.runAction("work.promise.outcomes", { json: true }).then((result) => {
      if (!active) return;
      if (result.exit !== 0) throw new Error("Could not load promise outcomes.");
      const rows: unknown = JSON.parse(result.output)?.outcomes;
      if (!Array.isArray(rows)) throw new Error("Could not load promise outcomes.");
      const choices: { id: string; label: string }[] = [];
      const notes: string[] = [];
      for (const row of rows) {
        if (!row || typeof row.promise !== "string") continue;
        if (row.state === "decision-needs-review" && typeof row.prior_state === "string" && typeof row.current_state === "string") {
          const priorDue = typeof row.prior_due === "string" && row.prior_due ? `, due ${friendlyDay(row.prior_due)}` : "";
          const currentDue = typeof row.current_due === "string" && row.current_due ? `, due ${friendlyDay(row.current_due)}` : "";
          notes.push(`${row.promise}: prior ${row.prior_state}${priorDue}; current ${row.current_state}${currentDue}.`);
        }
        if (typeof row.id === "string" && row.id && (row.state === "done" || row.state === "moved")) {
          choices.push({ id: row.id, label: `${row.promise}: ${row.state === "done" ? "Mark done" : `Move${row.due ? `, due ${friendlyDay(row.due)}` : ""}`}` });
        }
        if (Array.isArray(row.resolutions)) for (const option of row.resolutions) {
          if (!option || typeof option.id !== "string" || !option.id) continue;
          const label = option.choice === "keep" ? `Keep the prior decision${option.due ? `, due ${friendlyDay(option.due)}` : ""}` : option.choice === "reopen" ? `Reopen${option.due ? `, due ${friendlyDay(option.due)}` : ""}` : option.choice === "drop" ? "Mark dropped" : "";
          const separate = option.separate_due ? `; ${option.separate_existing ? "keep" : "create"} a separate promise due ${friendlyDay(option.separate_due)}` : "";
          if (label) choices.push({ id: option.id, label: `${row.promise}: ${label}${separate}` });
        }
      }
      setPromiseNotes(notes);
      setPromiseChoices(choices);
    }).catch(() => { if (active) setPromiseError("Could not load promise outcomes. Try again."); });
    return () => { active = false; };
  }, [action.name]);
  if (action.terminal_only) {
    return <p className="callout">Terminal only: {action.terminal_only}. Run <code>{action.command}</code> in your terminal.</p>;
  }
  const run = async () => {
    // Each run of a hard-to-undo action needs its own fresh tick, as the CLI's --yes does per call (#845).
    // A submit can reach here without an enabled Run (a script, or a second submit before React re-renders), so check here too.
    if (busy || (action.confirm && !confirm)) return;
    if (action.confirm) setConfirm(false);
    setBusy(true);
    setResult(null);
    setError(null);
    try {
      const lists = new Set(action.args.filter((a) => a.many).map((a) => a.name));
      // An erased field is an unsent field: only the API itself clears a stored value.
      const sent = Object.fromEntries(Object.entries(values).filter(([, v]) => v !== "").map(([k, v]) => [
        k,
        lists.has(k) ? (Array.isArray(v) ? v.map((x) => String(x).trim()).filter(Boolean) : splitItems(String(v ?? ""))) : v,
      ]));
      const answer = await api.runAction(action.name, sent, confirm);
      if (answer.exit !== 0) setError(actionFailure(action.name, answer));
      else setResult(answer);
    } catch (e) {
      setError(explain(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <form className="stack" onSubmit={(e) => { e.preventDefault(); void run(); }} aria-label={`Run ${action.name_label ?? action.name}`} data-action={action.name}>
      <p className="muted small">Same as <code>{action.command}</code>{action.help && <> — {withIds(action.help)}</>}</p>
      {action.name === "work.promise.accept" && (promiseError ? <p className="error" role="alert">{promiseError}</p> : promiseChoices === null ? <p>Loading promise outcomes…</p> : <>{promiseNotes.map((note) => <p key={note}>{note}</p>)}{promiseChoices.length ? <fieldset className="stack"><legend>Choose an outcome</legend>{promiseChoices.map((choice) => <label className="field" key={choice.id}><input type="radio" name="promise-outcome" value={choice.id} checked={values.proposal_id === choice.id} onChange={() => { setValues({ ...values, proposal_id: choice.id }); setConfirm(false); }} /> {choice.label}</label>)}</fieldset> : <p>No current promise decisions to review.</p>}</>)}
      {action.args.filter((a) => !((action.name === "work.promise.accept" && a.name === "proposal_id") || (action.confirm && a.name === "yes" && a.flag === "--yes" && a.kind === "flag"))).map((a) => <Field key={a.name} arg={a} value={values[a.name]} set={(v) => setValues({ ...values, [a.name]: v })} />)}
      {action.confirm && <label className="field"><input type="checkbox" checked={confirm} onChange={(e) => setConfirm(e.target.checked)} /> I understand: it {action.confirm}</label>}
      <div className="quick-add"><button type="submit" disabled={busy || (Boolean(action.confirm) && !confirm) || (action.name === "work.promise.accept" && !values.proposal_id)}>Run</button>{busy && <span className="muted small working" aria-live="polite">Running…</span>}</div>
      {error && (error.includes("\n")
        ? <pre className="page error" role="alert">{error}</pre>
        : <p className="error" role="alert">{withCode(error)}</p>)}
      {result && (
        <div aria-label="Result">
          <p className="muted small">exit 0 · <code>{result.argv.join(" ")}</code></p>
          <pre className="page">{result.output || "(no output)"}</pre>
        </div>
      )}
    </form>
  );
}

export function ActionsView({ name }: { name?: string }) {
  const q = useData(api.actions);
  const [filter, setFilter] = useState("");
  const [picked, setPicked] = useState<string | undefined>(name);
  // A new address while the view is open (typed, back or forward) picks its action.
  useEffect(() => setPicked(name), [name]);
  const list = useMemo(() => {
    const needle = filter.trim().toLowerCase();
    return (q.data?.actions ?? []).filter((a) => !needle || a.name.toLowerCase().includes(needle) || (a.name_label ?? "").toLowerCase().includes(needle) || a.help.toLowerCase().includes(needle));
  }, [q.data, filter]);
  if (!q.data) return <State q={q} label="actions">{() => null}</State>;
  const current = q.data.actions.find((a) => a.name === picked);
  return (
    <div className="split">
      <Section title={`Actions (${q.data.actions.length})`} block="list">
        <RefreshError q={q} label="actions" />
        <CachedNote q={q} />
        <input className="filter" aria-label="Filter actions" placeholder="Filter, e.g. day or backup" value={filter} onChange={(e) => setFilter(e.target.value)} />
        {list.length ? (
          <ul className="rows">{list.map((a) => (
            <li key={a.name}><button type="button" className="link" data-action={a.name} aria-current={a.name === picked ? "true" : undefined} onClick={() => setPicked(a.name)}>{a.name_label ?? a.name}</button>
              <span className="muted small"> {withIds(a.help)}{a.terminal_only ? " · terminal only" : ""}{a.confirm ? " · asks to confirm" : ""}</span></li>
          ))}</ul>
        ) : <Empty>No action matches.</Empty>}
      </Section>
      <Section title={current ? current.name_label ?? current.name : "Pick an action"} block="runner">
        {current ? <Runner key={current.name} action={current} /> : <Empty>Choose one on the left. Agents run the same actions with <code>careerbrew actions --json</code>.</Empty>}
      </Section>
    </div>
  );
}
