import { useEffect, useRef, useState } from "react";
import { api, ApiError, hhmm, localStamp, pmCopyPayload, webUrl } from "./api";
import type { DayLogView, InboxGroup, InboxGroupResult, InboxItem, InboxView, PmCutCandidate, RowDetail } from "./api";
import { About } from "./about";
import { explain, useAct } from "./act";
import { ActStatus } from "./act-status";
import { TaskLinks } from "./links";
import { PAGE_SIZE } from "./order";
import { Paged } from "./pager";
import type { Choice, Sort } from "./pager";
import { slug } from "./paging";
import { pmEdits, type PmEdit } from "./useDayLog";
import { useData } from "./useData";
import type { Loadable } from "./useData";
import { friendlyDay, longDay, shortDay } from "./dates";
import { keepDates, withCode, withIds } from "./text";
import { CopyResult } from "./copy";
import { useCopy } from "./useCopy";
import { timeDone, useOpened } from "./timing";
import { CachedNote, DataTable, Empty, RefreshError, Section, State } from "./views";
import { Decision } from "./disclosure";

// The daily log: done today, plan for tomorrow, the PM draft (copy or send), and what careerbrew needs from you.

function mailto(to: string, subject: string, body: string): string {
  return `mailto:${encodeURIComponent(to)}?subject=${encodeURIComponent(subject)}&body=${encodeURIComponent(body)}`;
}

// The PM box's current text per day while Today shows it. Lifecycle: module scope of this browser page; PmReport
// sets the entry on every keystroke and deletes it when the box unmounts, so the map is empty on every other view.
// The top Copy update button reads it, so a copy right after an edit copies the edit, before the save on blur lands.
const pmBoxText = new Map<string, string>();

const dayLogFresh = (q: Loadable<DayLogView>) => q.data !== null && !q.loading && !q.error && q.cached === null;

// Dashboard has no PM box, so it needs its own day-log read.
export function DashboardCopyBar() {
  const log = useData(api.daylog, [], { live: true });
  // Today already has this warning in the editor. Dashboard has only the copy bar.
  return <><RefreshError q={log} label="the PM update" /><PmCopyBar log={log} dashboard /></>;
}

// On Today the heading and PM box share one answer, including its cache status.
export function PmCopyBar({ log: q, dashboard = false }: { log: Loadable<DayLogView>; dashboard?: boolean }) {
  const { copied, copy, clear } = useCopy();
  const d = q.data;
  useOpened("pm_update", d !== null);
  return (
    <div className="day-head" data-block="copy-update" data-daylog-fresh={dayLogFresh(q)}>
      <h2>{d ? longDay(d.log.day) : "Today"}</h2>
      <button type="button" className="primary" disabled={!d || (dashboard && !dayLogFresh(q))} onClick={() => { if (!d) return; timeDone("pm_update", "copy"); const payload = pmCopyPayload(d.pm, dashboard ? d.pm.body : pmBoxText.get(d.log.day) ?? d.pm.body); copy(payload.text, payload.html); }}>Copy update</button>
      {dashboard && d && q.loading && <span role="status" className="muted small">New data, refreshing…</span>}
      {d ? (
        <span className="muted small" data-pm-source={d.pm.edited ? "edit" : "draft"}>
          {d.pm.edited ? "your edit" : "generated draft"}{d.pm.updated_at ? ` · updated ${hhmm(d.pm.updated_at)}` : ""}
        </span>
      ) : <State q={q} label="the PM update" compact>{() => null}</State>}
      <CopyResult copied={copied} via={d?.pm.via ?? "slack"} onClose={clear} />
      <About block="copy-update" />
    </div>
  );
}

function scanPmLabel(content: string, spellings: Map<string, string>, present: Set<string>): boolean {
  const colon = content.indexOf(":");
  const prefix = colon < 0 ? "" : content.slice(0, colon);
  const label = prefix.replace(/[*_`]+/g, "").trim();
  const known = spellings.get(label);
  if (!label || /^(?:[#>]|\d+[.)]\s)/.test(label) || /[[\]<>|]/.test(prefix)) return true;
  if (known !== undefined) present.add(known);
  else if (/^[ -~]+$/.test(label)) present.add(label.toLowerCase());
  else return true;
  return false;
}

function scanPmLabels(body: string, spellings: Map<string, string>) {
  const present = new Set<string>();
  let uncertain = false;
  let fence = "";
  for (const raw of body.split(/\r\n?|\n/)) {
    const content = raw.trim().replace(/^[-•◦+ ]+/, "").trim();
    if (!content) continue;
    if (fence) {
      if (content[0] === fence[0] && content.length >= fence.length && [...content].every((char) => char === fence[0])) fence = "";
      continue;
    }
    const marker = content.match(/^(`{3,}|~{3,})/)?.[0];
    if (marker) {
      fence = marker;
      uncertain = true;
    } else if (scanPmLabel(content, spellings, present)) uncertain = true;
  }
  return { present, uncertain };
}

function pmCuts(pm: DayLogView["pm"], body: string) {
  const context = pm.cut_context;
  if (context?.schema !== 1) {
    return { cuts: body === pm.body ? (pm.left_out ?? []).map((label) => ({ label, date: null })) : [], unknown: body !== pm.body };
  }
  if (context.candidates.length === 0) return { cuts: [], unknown: false };
  const spellings = new Map(context.candidates.flatMap(({ aliases }) => aliases.map(({ spelling, norm }) => [spelling, norm] as const)));
  const { present, uncertain } = scanPmLabels(body, spellings);
  const absent = context.candidates.filter(({ aliases }) => !aliases.some(({ norm }) => present.has(norm)));
  return { cuts: uncertain ? [] : absent.map((candidate) => ({ label: candidate.label, date: cutDate(candidate) })), unknown: uncertain && absent.length > 0 };
}

function cutDate({ date_basis, recorded_at, report_day }: PmCutCandidate): string {
  if (date_basis === "saved" && recorded_at && /(?:Z|[+-]\d{2}:\d{2})$/i.test(recorded_at) && !Number.isNaN(Date.parse(recorded_at))) {
    const stamp = localStamp(recorded_at);
    return `Cut recorded ${friendlyDay(stamp.slice(0, 10))} ${hhmm(stamp)}`;
  }
  if (date_basis === "report-day" && report_day) {
    const day = friendlyDay(report_day);
    if (day !== report_day) return `Cut in update for ${day} (record time unavailable)`;
  }
  return "Date unavailable";
}

function PmReport({ pm, day }: { pm: DayLogView["pm"]; day: string }) {
  const [previous] = useState(() => pmEdits.get(day));
  const [body, setBody] = useState(previous?.text ?? pm.body);
  const [refusal, setRefusal] = useState(previous?.error);
  useEffect(() => {
    if (previous) void previous.done.then(() => {
      if (pmEdits.get(day) === previous) setRefusal(previous.error);
    });
  }, [day, previous]);
  const [saved, setSaved] = useState<string | null>(!previous && pm.edited ? "Your edits are saved for this day." : null);
  // Edits are kept per day on the server (issue #52), so a reload keeps them; an empty box resets to the draft.
  const act = useAct();
  const uncertain = "Slack delivery is uncertain. Check the conversation before you send again.";
  const sendAct = useAct((e) => {
    if (e instanceof TypeError) return "careerbrew is not answering. Fix: start it with `careerbrew`. " + uncertain;
    if (!(e instanceof ApiError) || e.status < 400) return uncertain;
    if (e.status === 502) {
      return e.message.startsWith("Slack could not be reached: ") && e.message.endsWith(`. ${uncertain}`) ? e.message : uncertain;
    }
    return explain(e);
  });
  // What the server holds. Saves run one after another, so a later text is never dropped behind a running save.
  const stored = useRef(pm.body);
  // What the box holds now: a save answer speaks only for this text.
  const box = useRef(body);
  useEffect(() => { box.current = body; }, [body]);
  useEffect(() => { stored.current = pm.body; }, [pm.body]);
  const saving = useRef(previous?.done ?? Promise.resolve());
  const waiting = useRef(0); // saves asked for and not yet answered
  const write = async (text: string, edit: PmEdit) => {
    if (text === stored.current && !(pm.edited && text === "")) return;
    const r = await act.run(() => api.savePmDraft(day, text).catch((e: unknown) => {
      edit.error = explain(e);
      throw e;
    }));
    if (!r) return;
    stored.current = edit.text;
    // Typing invalidates the pending edit even if the box ends up empty again.
    if (waiting.current !== 1 || pmEdits.get(day) !== edit) return;
    if (!text && !r.edited && box.current === "") setBody(edit.text);
    if (box.current === text || box.current === edit.text) setSaved(r.edited ? "Your edits are saved for this day." : "Back to the generated draft.");
  };
  const save = (text: string) => {
    waiting.current += 1;
    setRefusal(undefined);
    const edit: PmEdit = { text: text || (pm.draft ?? pm.body), done: saving.current };
    pmEdits.set(day, edit);
    edit.done = saving.current.then(() => write(text, edit)).finally(() => {
      waiting.current -= 1;
      if (!edit.error && pmEdits.get(day) === edit) pmEdits.delete(day);
    });
    return saving.current = edit.done;
  };
  // A short pause in typing saves too: a reload while the box has the focus fires no blur. An empty box waits for
  // the blur, so clearing it to type again does not reset it to the draft.
  const pause = useRef<number | undefined>(undefined);
  const hold = () => { window.clearTimeout(pause.current); pause.current = undefined; };
  // A box that goes away before the pause ends (a new day, another view) saves its text now, for its own day.
  const flush = useRef(() => {});
  flush.current = () => { if (pause.current === undefined) return; hold(); void save(box.current); };
  useEffect(() => () => flush.current(), []);
  const typed = (text: string) => {
    hold();
    box.current = text;
    pmEdits.delete(day);
    setRefusal(undefined);
    act.clear();
    setSaved(null);
    if (text) pause.current = window.setTimeout(() => { pause.current = undefined; void save(text); }, 800);
  };
  const reset = async () => {
    hold();
    setBody(pm.draft ?? pm.body);
    await save("");
  };
  const { copied, copy, clear } = useCopy();
  const message = `*${pm.subject}*\n${body}`;
  type Submission = { message: string; to: string };
  const submission = { message, to: pm.to };
  const matches = (request: Submission | null) => request?.message === message && request.to === pm.to;
  const [receipt, setReceipt] = useState<(Submission & { warning?: string }) | null>(null);
  const sent = matches(receipt) ? receipt : null;
  // This editor arms a repeat after a duplicate warning or an explicit Slack check.
  const [repeat, setRepeat] = useState<Submission | null>(null);
  const again = matches(repeat);
  useOpened("pm_update", true);
  // A new answer (the fresh one after the page's cached one, issue #142, or a live refresh) brings the server's text.
  // The box takes it, unless it holds typing the server does not have yet: what the owner types is never dropped.
  const [base, setBase] = useState(pm.body);
  if (pm.body !== base) {
    setBase(pm.body);
    setRepeat(null);
    if (body === base) {
      setBody(pm.body);
      setSaved(pm.edited ? "Your edits are saved for this day." : null);
    }
  }
  useEffect(() => {
    pmBoxText.set(day, body);
    return () => { pmBoxText.delete(day); };
  }, [day, body]);
  const slackReady = Boolean(pm.to) && pm.slack_configured === true;
  const checkSlack = Boolean(receipt?.warning || sendAct.error?.endsWith(uncertain));
  const deliveryWarning = receipt?.warning
    ? "Sent, but the receipt was not saved. Check the conversation before you send again."
    : sendAct.error;
  const sendSlack = async () => {
    if (!slackReady || !body.trim() || (checkSlack && !again)) return;
    if (checkSlack) {
      setReceipt(null);
      setRepeat(null);
    }
    timeDone("pm_update", "send");
    const r = await sendAct.run(() => api.sendPm(message, pm.to, again).catch((e: unknown) => {
      setRepeat(e instanceof ApiError && e.status === 409 ? submission : null);
      throw e;
    }));
    if (r) {
      setRepeat(null);
      setReceipt({ ...submission, warning: r.sent.warning });
    }
  };
  const { cuts, unknown } = pmCuts(pm, body);
  return (
    <Section title="Update for your PM" action={<span className="muted small">a draft: edit it, then copy or send</span>}>
      {/* under the card's title, not above the card: there it stacked under Copy update's own line */}
      <About block="pm-update" />
      <label className="sr-only" htmlFor="pm-body">PM update</label>
      <textarea id="pm-body" aria-label="PM update" className="pm-body" rows={6} value={body} onChange={(e) => { setBody(e.target.value); typed(e.target.value); setRepeat(null); clear(); }} onBlur={() => { hold(); void save(body); }} />
      <div className="quick-add">
        <button type="button" onClick={() => { timeDone("pm_update", "copy"); const payload = pmCopyPayload(pm, body); copy(payload.text, payload.html); }}>{copied?.ok ? "Copied" : "Copy"}</button>
        {pm.via === "slack" ? (
          <>
            {receipt && !sent && <span role="status" className="muted small">Changes not sent</span>}
            {checkSlack && <label><input type="checkbox" checked={again} onChange={(e) => setRepeat(e.target.checked ? submission : null)} /> I checked Slack and the update is missing</label>}
            <button type="button" onClick={sendSlack} disabled={sendAct.busy || !slackReady || !body.trim() || (checkSlack ? !again : sent !== null)}>
              {checkSlack ? (again ? "Send again" : "Check Slack") : sent ? `Sent to ${sent.to}` : pm.to ? `Send to Slack ${pm.to}${again ? " again" : ""}` : "Send to Slack"}
            </button>
          </>
        ) : (
          <a className="button" href={mailto(pm.to, pm.subject, body)} onClick={() => timeDone("pm_update", "send")}>{pm.to ? `Email ${pm.to}` : "Email…"}</a>
        )}
        {pm.edited && pm.draft !== undefined && <button type="button" disabled={act.busy} onClick={reset}>Reset to draft</button>}
        {saved && !act.busy && <span className="muted small" role="status">{saved}</span>}
        <ActStatus act={{ busy: act.busy, error: null }} label="Saving…" />
        <ActStatus act={{ busy: sendAct.busy, error: null }} label="Sending…" />
        {pm.via === "slack" && pm.to && pm.slack_configured === false && <span className="muted small">Connect Slack to send: <code>careerbrew connect slack</code>.</span>}
        {!pm.to && <span className="muted small">{pm.via === "slack" ? <>Set where it goes: <code>careerbrew config set pm_slack #channel-or-member-id</code></> : <>Set your PM's address: <code>careerbrew config set pm_email you@example.com</code></>}, or in Setup (<code>pm_send_via</code> switches Slack or email).</span>}
      </div>
      {unknown && <p className="muted small pm-cuts">Cannot verify which previously cut labels are absent from this text.</p>}
      {cuts.length > 0 && (
        <div className="muted small pm-cuts" data-pm-left-out>
          <p>Left out because you cut it before:</p>
          <ul>{cuts.map(({ label, date }) => <li key={label}>{label}{date && <> · <span>{date}</span></>}</li>)}</ul>
          <p>Bring one back: <code>careerbrew signals reset cut {cuts[0].label}</code></p>
        </div>
      )}
      {pm.why && pm.why.length > 0 && (
        <div className="pm-why" data-pm-why>
          <p className="muted small">Why it matters, per line (for you only: never copied or sent)</p>
          <ul className="small">{pm.why.map((w) => <li key={w.label}><strong>{w.label}</strong>: {withIds(w.note)}</li>)}</ul>
        </div>
      )}
      {pm.checks && pm.checks.length > 0 && (
        <div className="pm-why" data-pm-checks>
          <p className="muted small">Content checks (for you only: fix the line, or keep it as it is)</p>
          <ul className="small">{pm.checks.map((c) => <li key={c.rule + c.line}><strong>{c.fix}</strong>: {c.line}</li>)}</ul>
        </div>
      )}
      <CopyResult copied={copied} via={pm.via} onClose={clear} />
      <ActStatus act={{ busy: false, error: act.error ?? refusal ?? null }} />
      <ActStatus act={{ busy: false, error: deliveryWarning }} />
    </Section>
  );
}

// Click a Plan or Done row to see where it came from and why it is there (issue #61).
function Row({ text, d }: { text: string; d?: RowDetail }) {
  if (!d) return <li>{text}</li>;
  return (
    <li>
      <details className="row-details">
        <summary>{text}</summary>
        <dl className="small">
          {d.url && <><dt>Source</dt><dd><a href={d.url} target="_blank" rel="noreferrer noopener">{d.url}</a></dd></>}
          {d.project && <><dt>Project</dt><dd>{d.project}</dd></>}
          <dt>Why</dt><dd>{keepDates(d.why)}</dd>
          {d.related.length > 0 && <><dt>Related</dt><dd>{d.related.join(", ")}</dd></>}
          {d.history.length > 0 && <><dt>History</dt><dd><ul className="rows">{d.history.map((h) => <li key={h.at + h.event}>{keepDates(localStamp(h.at))} {h.event}</li>)}</ul></dd></>}
          {d.task && <><dt>Task id</dt><dd><code>{d.task}</code></dd></>}
        </dl>
      </details>
    </li>
  );
}

// Issue #147: a suggestion's links (http and https only, in a new tab) and the view Accept lands it in.
function RowLinks({ links, lands }: { links?: InboxItem["links"]; lands?: InboxItem["lands"] }) {
  return (
    <>
      {links && links.length > 0 && <><dt>Links</dt><dd><TaskLinks links={links} /></dd></>}
      {lands && <><dt>Lands in</dt><dd><a href={lands.url}>{lands.label}</a></dd></>}
    </>
  );
}

// A signal's link (a PR, a review): only a full http(s) address becomes a link (webUrl), in a new tab.
function Out({ url, children }: { url: string; children: string }) {
  const href = webUrl(url);
  return href ? <a href={href} target="_blank" rel="noreferrer noopener">{children}</a> : <>{children}</>;
}

// A typed answer lives in the block, not in its row (issue #1877): a live refresh or a dismissal elsewhere removes the row.
interface Draft { ask: string; text: string; sending?: boolean; error?: string }
type SetDraft = (id: string, change: (now?: Draft) => Draft | null) => void;

// The answer whose question left the open list: to read and copy. Nothing here writes to the question.
function KeptAnswer({ draft, onDiscard }: { draft: Draft; onDiscard: () => void }) {
  const box = useRef<HTMLTextAreaElement>(null);
  const { copied, copy } = useCopy();
  useEffect(() => {
    if (copied && !copied.ok) box.current?.select();
  }, [copied]);
  return (
    <li data-kept-answer="">
      <p className="callout callout-warn small">This question left the list before your answer was saved: {draft.ask}</p>
      {draft.error && <p className="error" role="alert">{withCode(draft.error)}</p>}
      <textarea ref={box} readOnly aria-label={`Kept answer: ${draft.ask}`} className="pm-body" rows={3} value={draft.text} onFocus={(e) => e.currentTarget.select()} />
      <div className="quick-add">
        <button type="button" onClick={() => copy(draft.text)}>{copied?.ok ? "Copied" : "Copy answer"}</button>
        <button type="button" className="secondary" onClick={onDiscard}>Discard</button>
      </div>
      {copied && !copied.ok && <p className="muted small" role="status">The browser did not allow the copy. The text is selected: press Cmd+C (Ctrl+C).</p>}
    </li>
  );
}

function Item({ item, onDone, draft, onDraft }: { item: InboxItem; onDone: (v: DayLogView) => void; draft?: Draft; onDraft?: SetDraft }) {
  const text = draft?.text ?? "";
  const a = useAct();
  const act = async (fn: () => Promise<DayLogView>) => {
    const v = await a.run(fn);
    if (v) onDone(v);
  };
  // Answer and Skip: the draft goes only when the server takes the decision; a refusal stays with it.
  const decide = (action: "answer" | "dismiss") => act(async () => {
    onDraft?.(item.id, () => ({ ask: item.text, text, sending: true }));
    try {
      const v = await api.inbox(item.id, action, action === "answer" ? text : undefined);
      onDraft?.(item.id, (now) => now && now.text !== text ? { ask: item.text, text: now.text } : null);
      return v;
    } catch (e) {
      // The box stays open to typing while the request runs: keep what it holds now, not what was sent.
      onDraft?.(item.id, (now) => ({ ask: item.text, text: now?.text ?? text, error: explain(e) }));
      throw e;
    }
  });
  const accept = item.kind === "goal" ? "Approve goal" : "Accept";
  return (
    <li data-inbox={item.kind}>
      {item.type === "proposal" && item.what ? (
        <>
          {item.maybe_done && <p className="callout small maybe-done" role="note">Maybe done already: <Out url={item.maybe_done.url}>{item.maybe_done.what}</Out>. Check, then Dismiss it if so.</p>}
          <dl className="explain">
            <dt>What</dt><dd>{keepDates(item.what)}</dd>
            <dt>Why this is suggested</dt><dd>{keepDates(item.why)}</dd>
            {item.added_by && <><dt>Source</dt><dd>{item.added_by}</dd></>}
            <RowLinks links={item.links} lands={item.lands} />
            <dt>{accept} will</dt><dd>{item.accept}</dd>
            <dt>Dismiss will</dt><dd>{item.dismiss}</dd>
          </dl>
        </>
      ) : <div>{item.text}</div>}
      {item.type === "proposal" ? (
        <div className="quick-add">
          <button type="button" disabled={a.busy} onClick={() => { timeDone("inbox", "accept"); act(() => api.inbox(item.id, "accept")); }}>{accept}</button>
          <button type="button" className="secondary" disabled={a.busy} onClick={() => act(() => api.inbox(item.id, "dismiss"))}>Dismiss</button>
        </div>
      ) : (
        <form className="quick-add" onSubmit={(e) => { e.preventDefault(); decide("answer"); }}>
          <input aria-label={`Answer: ${item.text}`} value={text} onChange={(e) => { const typed = e.target.value; onDraft?.(item.id, (now) => ({ ask: item.text, text: typed, sending: now?.sending })); }} placeholder="Your answer" />
          <button type="submit" disabled={a.busy || !text.trim()}>Answer</button>
          <button type="button" className="secondary" disabled={a.busy} onClick={() => decide("dismiss")}>Skip</button>
        </form>
      )}
      <ActStatus act={a} />
    </li>
  );
}

// Issue #147: alike suggestions (the children of one tracker, one agent's tasks for one reason) as one row. Accept all
// and Dismiss all are hard to undo, so each asks first; Review each shows every row with its own buttons.
// Issue #848: rows that failed stay open; the group names each failure (the first three past three) and rows added since.
interface GroupOutcome { result: InboxGroupResult; action: "accept" | "dismiss" }

function GroupFailures({ result, action }: GroupOutcome) {
  const shown = result.failed.slice(0, 3);
  const more = result.failed.length - shown.length;
  return (
    <div className="callout callout-error group-failures" role="alert">
      <p>{result.decided} {action}ed, {result.failed.length} failed (still open){result.left > 0 ? `, ${result.left} added since (still open)` : ""}</p>
      <ul>{shown.map((f) => <li key={f.id}><strong>{f.id_label ?? f.id}</strong>: {withCode(f.error)}</li>)}</ul>
      {more > 0 && <p>and {more} more</p>}
    </div>
  );
}

function GroupRow({ g, members, onDone, outcome, setOutcome }: {
  g: InboxGroup; members: InboxItem[]; onDone: (v: DayLogView) => void;
  outcome?: GroupOutcome | null; setOutcome: (value: GroupOutcome | null) => void;
}) {
  const [open, setOpen] = useState(false);
  const [ask, setAsk] = useState<"accept" | "dismiss" | null>(null);
  const a = useAct();
  const decide = async (action: "accept" | "dismiss") => {
    if (action === "accept") timeDone("inbox", "accept");
    setOutcome(null);
    const v = await a.run(() => api.inboxGroup(g.id, action, g.ids));  // the rows the confirm counted, not ones added since
    if (v) {
      setAsk(null);
      if (v.result?.failed?.length) setOutcome({ action, result: v.result });
      onDone(v);
    }
  };
  return (
    <li data-inbox-group={g.kind} data-group={g.id}>
      <dl className="explain">
        <dt>What</dt><dd><strong>{g.label}</strong></dd>
        <dt>Why this is suggested</dt><dd>{keepDates(g.why)}</dd>
        <dt>Source</dt><dd>{g.added_by}</dd>
        <RowLinks links={g.links} lands={g.lands} />
        <dt>Accept all will</dt><dd>{g.accept}</dd>
        <dt>Dismiss all will</dt><dd>{g.dismiss}</dd>
      </dl>
      <div className="quick-add">
        <button type="button" disabled={a.busy} onClick={() => setAsk("accept")}>Accept all</button>
        <button type="button" className="secondary" aria-expanded={open} onClick={() => setOpen(!open)}>Review each</button>
        <button type="button" className="secondary" disabled={a.busy} onClick={() => setAsk("dismiss")}>Dismiss all</button>
      </div>
      {ask && (
        <div className="callout callout-warn confirm" role="group" aria-label={ask === "accept" ? "Confirm Accept all" : "Confirm Dismiss all"}>
          <p>{ask === "accept" ? `Accept all ${g.count}? ${g.accept}` : `Dismiss all ${g.count}? ${g.dismiss}`} This is hard to undo.</p>
          <div className="quick-add">
            <button type="button" className="primary" disabled={a.busy} onClick={() => decide(ask)}>{ask === "accept" ? "Yes, accept all" : "Yes, dismiss all"}</button>
            <button type="button" className="secondary" disabled={a.busy} onClick={() => setAsk(null)}>Cancel</button>
          </div>
        </div>
      )}
      <ActStatus act={a} label={ask === "dismiss" ? "Dismissing…" : "Accepting…"} />
      {outcome && <GroupFailures result={outcome.result} action={outcome.action} />}
      {open && (
        <Paged id={`review-${g.id}`} rows={members} size={PAGE_SIZE.suggestions} noun={`rows in ${g.label}`}>
          {(shown) => <ul className="rows group-rows">{shown.map((i) => <Item key={i.id} item={i} onDone={onDone} />)}</ul>}
        </Paged>
      )}
    </li>
  );
}

// A suggestion careerbrew hid because its source shows it done: kept, with the signal, and Bring back.
function Expired({ item, onDone }: { item: InboxItem; onDone: (v: DayLogView) => void }) {
  const a = useAct();
  const back = async () => {
    const v = await a.run(() => api.inbox(item.id, "reopen"));
    if (v) onDone(v);
  };
  return (
    <li data-expired={item.kind}>
      <div>{keepDates(item.what ?? item.text)}</div>
      <div className="muted small">Done elsewhere: <Out url={item.expired?.url ?? ""}>{item.expired?.what ?? ""}</Out></div>
      <div className="quick-add"><button type="button" className="secondary" disabled={a.busy} onClick={back}>Bring back</button></div>
      <ActStatus act={a} />
    </li>
  );
}

function DoneElsewhere({ rows, onDone }: { rows: InboxItem[]; onDone: (v: DayLogView) => void }) {
  if (!rows.length) return null;
  return (
    <details className="fold-sub" data-done-elsewhere="">
      <summary><h3>Done elsewhere ({rows.length})</h3></summary>
      <p className="muted small">careerbrew hid these because data it already reads shows them done: a PR merged, a review you gave, CI green. They are kept. Bring back shows one again, for good.</p>
      <Paged id="done-elsewhere" rows={rows} size={PAGE_SIZE["done-elsewhere"]} noun="rows done elsewhere">
        {(shown) => <ul className="rows">{shown.map((i) => <Expired key={i.id} item={i} onDone={onDone} />)}</ul>}
      </Paged>
    </details>
  );
}

// Issue #146: Today shows the day log's parts as blocks of their own, in the order the owner acts on them (the PM
// update near the top, the asks, then the log). They share the reads of `useDayLog` (useDayLog.ts).

// The PM update draft: second on Today, under Copy update.
export function PmUpdate({ log }: { log: Loadable<DayLogView> }) {
  return (
    <div className="stack" data-block="pm-update" data-daylog-fresh={dayLogFresh(log)}>
      <State q={log} label="the PM update" reserveNote>{(d) => <PmReport key={d.log.day} pm={d.pm} day={d.log.day} />}</State>
    </div>
  );
}

const INBOX = {
  question: { block: "questions", title: "Questions for you", noun: "questions", label: "your questions", empty: "No questions: careerbrew has the context it needs." },
  proposal: { block: "suggestions", title: "careerbrew suggests", noun: "suggestions", label: "careerbrew's suggestions", empty: "No suggestions right now." },
} as const;

// Issue #147: what the inbox is, who adds to it, and what happens on Accept and Dismiss.
export const EXPLAINER =
  "A suggestion is a change careerbrew proposes: a task to plan, a ticket to track in a project, a goal. careerbrew adds them from what it reads in your work tools; plugins and agents add their own. Nothing changes until you press Accept. Dismiss hides one for good. Each row says why it is here, who added it, and what each button will do. When a source shows one already done, careerbrew moves it to Done elsewhere.";

// One row of the suggestions list: a suggestion, or a group of alike ones at the place of its oldest.
interface Entry { key: string; kind: string; kind_label?: string; project: string; priority: number | null; at: string; item?: InboxItem; group?: InboxGroup; members?: InboxItem[] }

function entries(items: InboxItem[], groups: InboxGroup[]): Entry[] {
  const byId = new Map(groups.map((g) => [g.id, g]));
  const seen = new Set<string>();
  const out: Entry[] = [];
  for (const i of items) {
    const g = i.group ? byId.get(i.group) : undefined;
    if (!g) out.push({ key: i.id, kind: i.kind, kind_label: i.kind_label, project: i.project ?? "", priority: i.priority ?? null, at: i.created_at ?? "", item: i });
    else if (!seen.has(g.id)) {
      seen.add(g.id);
      out.push({ key: g.id, kind: g.kind, kind_label: g.kind_label, project: g.project, priority: g.priority, at: g.created_at, group: g, members: items.filter((x) => x.group === g.id) });
    }
  }
  return out;
}

const rank = (e: Entry) => e.priority ?? Number.MAX_SAFE_INTEGER;
const CHOICES: Choice<Entry>[] = [
  { key: "project", label: "Project", of: (e) => e.project || "none", name: (v) => (v === "none" ? "no project" : v) },
  { key: "priority", label: "Priority", of: (e) => (e.priority ? `p${e.priority}` : "none"), name: (v) => (v === "none" ? "no ranked project" : `rank ${v.slice(1)} project`) },
];
const SORTS: Sort<Entry>[] = [
  // The server's order (issue #185): what you accept first, then oldest; kinds you keep dismissing sink.
  { key: "best", label: "Best first", cmp: () => 0 },
  { key: "oldest", label: "Oldest first", cmp: (a, b) => a.at.localeCompare(b.at) },
  { key: "newest", label: "Newest first", cmp: (a, b) => b.at.localeCompare(a.at) },
  { key: "priority", label: "Priority (rank 1 first)", cmp: (a, b) => rank(a) - rank(b) || a.at.localeCompare(b.at) },
  { key: "project", label: "Project", cmp: (a, b) => (a.project || "~").localeCompare(b.project || "~") || a.at.localeCompare(b.at) },
  { key: "kind", label: "Kind", cmp: (a, b) => a.kind.localeCompare(b.kind) || a.at.localeCompare(b.at) },
];

// careerbrew's questions or its suggestions, one page at a time, best first (what you accept, then oldest). Suggestions: what the inbox is, groups
// of alike rows, filters by kind, project, and priority, a sort, and the ones done elsewhere (issue #147).
export function InboxBlock({ type, items, onDone, compact }: { type: "question" | "proposal"; items: Loadable<InboxView>; onDone: (v: DayLogView) => void; compact?: boolean }) {
  const b = INBOX[type];
  const rows = items.data?.inbox.filter((i) => i.type === type) ?? [];
  useOpened("inbox", type === "proposal" && rows.length > 0);
  // The inbox owns failures because a partial approval can leave too few rows for a group.
  const [outcomes, setOutcomes] = useState<Record<string, GroupOutcome | null>>({});
  const [drafts, setDrafts] = useState<Record<string, Draft>>({});
  const setDraft: SetDraft = (id, change) => setDrafts((all) => {
    const next = { ...all };
    const draft = change(all[id]);
    if (draft) next[id] = draft;
    else delete next[id];
    return next;
  });
  const kept = items.data ? Object.entries(drafts).filter(([id, d]) => !d.sending && d.text.trim() && !rows.some((r) => r.id === id)) : [];
  const empty = !!items.data && !items.error && !rows.length && !kept.length && !items.data.expired?.length && !Object.values(outcomes).some(Boolean);
  return (
    <Decision label={b.title} empty={empty} lists={type === "proposal" ? [b.block, "done-elsewhere"] : [b.block]}
      alert={!!items.error || kept.length > 0 || Object.values(outcomes).some((o) => !!o?.result.failed.length)}
      preview={compact ? { count: items.data ? rows.length : undefined, items: rows.slice(0, 2).map((i) => ({ key: i.id, text: i.what ?? i.text })) } : undefined}>
    <Section title={items.data ? `${b.title} (${rows.length})` : b.title} block={b.block}>
      {type === "proposal" && <p className="explainer">{EXPLAINER}</p>}
      <State q={items} label={b.label}>
        {(d) => type === "question" ? (
          rows.length ? (
            <Paged id={b.block} rows={rows} size={PAGE_SIZE[b.block]} noun={b.noun}>
              {(shown) => <ul className="rows">{shown.map((i) => <Item key={i.id} item={i} onDone={onDone} draft={drafts[i.id]} onDraft={setDraft} />)}</ul>}
            </Paged>
          ) : <Empty>{b.empty}</Empty>
        ) : (
          <>
            {Object.entries(outcomes).map(([id, outcome]) => {
              if (!outcome || d.groups?.some((g) => g.id === id)) return null;
              const failed = outcome.result.failed.filter((f) => rows.some((row) => row.id === f.id));
              return failed.length ? <GroupFailures key={id} action={outcome.action} result={{ ...outcome.result, failed }} /> : null;
            })}
            {rows.length ? (
              <Paged id={b.block} rows={entries(rows, d.groups ?? [])} size={PAGE_SIZE[b.block]} noun={b.noun} facet={(e) => e.kind} facetName={(v) => entries(rows, d.groups ?? []).find((e) => e.kind === v)?.kind_label ?? v} choices={CHOICES} sorts={SORTS}>
                {(shown) => <ul className="rows">{shown.map((e) => (e.group ? <GroupRow key={e.key} g={e.group} members={e.members ?? []} onDone={onDone}
                  outcome={outcomes[e.key]} setOutcome={(value) => setOutcomes((all) => ({ ...all, [e.key]: value }))} /> : <Item key={e.key} item={e.item as InboxItem} onDone={onDone} />))}</ul>}
              </Paged>
            ) : <Empty>{b.empty}</Empty>}
            <DoneElsewhere rows={d.expired ?? []} onDone={onDone} />
          </>
        )}
      </State>
      {kept.length > 0 && <ul className="rows">{kept.map(([id, d]) => <KeptAnswer key={id} draft={d} onDiscard={() => setDraft(id, () => null)} />)}</ul>}
    </Section>
    </Decision>
  );
}

// Blockers, Risks, or Housekeeping under the next workday's plan; Housekeeping (a list of references) starts folded.
function DayList({ id, title, rows, folded }: { id: "blockers" | "risks" | "housekeeping"; title: string; rows: string[]; folded?: boolean }) {
  if (!rows.length) return null;
  const head = `${title} (${rows.length})`;
  const list = <Paged id={id} rows={rows} size={PAGE_SIZE[id]} noun={title.toLowerCase()}>{(shown) => <ul className="rows">{shown.map((x) => <li key={x}>{keepDates(x)}</li>)}</ul>}</Paged>;
  if (folded) return <details className="fold-sub"><summary><h3>{head}</h3></summary>{list}</details>;
  return <><h3>{head}</h3>{list}</>;
}

// Done today and the plan for the next workday, with what blocks it.
export function DayLog({ log }: { log: Loadable<DayLogView> }) {
  return (
    <div className="stack" data-block="day-log">
      <About block="day-log" />
      <State q={log} label="the daily log">
        {(d) => {
          const groups = Object.entries(d.log.done).filter(([, rows]) => rows.length);
          return (
            <div className="split">
              <Section title={`Done today (${shortDay(d.log.day)})`}>
                {groups.length ? groups.map(([g, rows]) => (
                  <div key={g}>
                    <h3>{g} ({rows.length})</h3>
                    <Paged id={`done-${slug(g)}`} rows={rows.map((text, i) => ({ text, i }))} size={PAGE_SIZE.done} noun={`done rows in ${g}`}>
                      {(shown) => <ul className="rows">{shown.map((x) => <Row key={`${g}-${x.i}`} text={x.text} d={d.log.details?.done[g]?.[x.i]} />)}</ul>}
                    </Paged>
                  </div>
                )) : <Empty>Nothing recorded yet. The watcher adds your commits, PRs, tickets, and meetings as they happen.</Empty>}
              </Section>
              <Section title={`Plan for ${shortDay(d.log.tomorrow)}`}>
                {d.log.planned.length ? <ol className="list">{d.log.planned.map((x, i) => <Row key={x} text={x} d={d.log.details?.planned[i]} />)}</ol> : <Empty>{d.log.today_holds ? `Nothing left for ${shortDay(d.log.tomorrow)}: today's plan holds every open task.` : "No task fits yet: add one in Week."}</Empty>}
                <DayList id="blockers" title="Blockers" rows={d.log.blockers} />
                <DayList id="risks" title="Risks" rows={d.log.risks ?? []} />
                <DayList id="housekeeping" title="Housekeeping" rows={d.log.housekeeping ?? []} folded />
              </Section>
            </div>
          );
        }}
      </State>
    </div>
  );
}

// The kept logs of earlier days, last on Today.
export function EarlierDays({ log }: { log: Loadable<DayLogView> }) {
  const [day, setDay] = useState("");
  // useData drops the answer of an earlier choice; the text shows only under the day it belongs to.
  const q = useData(async () => (day ? api.daylogFor(day) : null), [day]);
  const text = q.data?.day === day ? q.data.markdown : null;
  const days = log.data?.history ?? [];
  if (days.length < 2) return null;
  return (
    <Section title="Earlier days" block="earlier-days">
      <label className="field">Day <select aria-label="Earlier day" value={day} onChange={(e) => setDay(e.target.value)}>
        <option value="">Choose…</option>
        {days.slice(1).map((d) => <option key={d} value={d}>{d}</option>)}
      </select></label>
      <ActStatus act={{ busy: q.loading && !!day, error: q.loading || !day ? null : q.error }} label="Loading…" />
      {text && <pre className="page">{text}</pre>}
    </Section>
  );
}

// Settings: every default careerbrew uses, where its value comes from, and an inline edit (same rules as `careerbrew config set`).
// Settings by topic, in this order; a key with no matching prefix is General.
const SETTING_GROUPS: [string, RegExp][] = [
  ["Work day", /^(work_|timezone$|questions_per_day$|start_)/],
  ["PM update", /^(pm_|project_priority$|metrics_share$)/],
  ["Notifications", /^notify_/],
  ["Standup", /^standup_/],
  ["Work feed and projects", /^(feed_|project_)/],
  ["Web app", /^(serve_|web_)/],
  ["Data and backups", /^backup_/],
  ["Voice practice", /^stt_/],
];
function settingGroups<T extends { key: string }>(rows: readonly T[]): [string, T[]][] {
  const out = new Map<string, T[]>([...SETTING_GROUPS.map(([g]) => [g, [] as T[]] as [string, T[]]), ["General", []]]);
  for (const r of rows) out.get(SETTING_GROUPS.find(([, re]) => re.test(r.key))?.[0] ?? "General")!.push(r);
  return [...out].filter(([, items]) => items.length);
}

// A list that holds a mapping (a `work_steps` step with scheduling fields) shows as JSON, so it reads and saves as typed (#860); plain lists stay comma-separated.
function settingText(value: unknown): string {
  if (!Array.isArray(value)) return String(value);
  return value.some((v) => typeof v === "object" && v !== null) ? JSON.stringify(value) : value.join(",");
}

// A value with no words for it is the person's own text or a number: shown exactly, in code.
function literal(text: string) {
  return text && <code>{text}</code>;
}

export function SettingsEditor() {
  const q = useData(api.config);
  const [rows, setRows] = useState<DayLogSettings | null>(null);
  const [edit, setEdit] = useState<{ key: string; value: string } | null>(null);
  const act = useAct();
  const data = rows ?? q.data?.settings ?? null;
  if (!data) return <Section title="Settings" block="settings"><State q={q} label="settings">{() => null}</State></Section>;
  const save = async () => {
    if (!edit) return;
    const r = await act.run(() => api.setConfig(edit.key, edit.value));
    if (r) { setRows(r.settings); setEdit(null); }
  };
  return (
    <Section title="Settings" block="settings" action={<span className="muted small">defaults unless you change them; agents use <code>careerbrew config set</code></span>}>
      <RefreshError q={q} label="settings" />
      {!rows && <CachedNote q={q} />}
      {/* About 50 settings: one fold per topic, with how many you changed, so the page is not 8,000 px of rows. */}
      {settingGroups(data).map(([group, items], i) => {
        const changed = items.filter((s) => s.source !== "default").length;
        return (
          <details key={group} className="settings-group" open={i === 0}>
            <summary><h3>{group} <span className="count">{items.length}</span>{changed > 0 && <span className="muted"> · {changed} changed</span>}</h3></summary>
      <DataTable>
        <thead><tr><th>Setting</th><th>Value</th><th>From</th><th></th></tr></thead>
        <tbody>{items.map((s) => (
          <tr key={s.key} className="setting-row">
            <td>{s.key_label && <div>{s.key_label}</div>}<code className="small">{s.key}</code><div className="muted small">{withIds(s.help)}</div></td>
            <td>{edit?.key === s.key
              ? <input aria-label={`New value for ${s.key}`} value={edit.value} onChange={(e) => setEdit({ key: s.key, value: e.target.value })} onKeyDown={(e) => e.key === "Enter" && save()} />
              : s.value_label ?? literal(settingText(s.value))}</td>
            <td className="muted small">{s.source_label ?? s.source}</td>
            <td>{edit?.key === s.key
              ? <button type="button" disabled={act.busy} onClick={save}>Save</button>
              : <button type="button" className="secondary" onClick={() => setEdit({ key: s.key, value: settingText(s.value ?? "") })}>Change</button>}</td>
          </tr>
        ))}</tbody>
      </DataTable>
          </details>
        );
      })}
      <ActStatus act={act} label="Saving…" />
    </Section>
  );
}

type DayLogSettings = import("./api").Setting[];
