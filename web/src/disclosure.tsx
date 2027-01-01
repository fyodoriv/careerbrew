import { type ReactNode, useEffect, useRef, useState } from "react";
import { useHashState } from "./router";

// Which sections the owner keeps open. Scope: this browser profile (localStorage), until the owner closes them.
const KEY = "careerbrew-open";

function stored(): string[] {
  try {
    return (localStorage.getItem(KEY) ?? "").split(",").filter(Boolean);
  } catch {
    return [];
  }
}

function remember(id: string, open: boolean) {
  const rest = stored().filter((x) => x !== id);
  try {
    localStorage.setItem(KEY, (open ? [...rest, id] : rest).join(","));
  } catch { /* A blocked store only forgets the choice. */ }
}

// A link to a page of one of these paged lists (`#/today?questions=2`) opens the section that holds it.
function useLinked(lists: readonly string[]) {
  const [state] = useHashState();
  return Object.keys(state).some((k) => lists.some((l) => k === l || k.startsWith(`${l}-`)));
}

// A closed section reads nothing. Once opened it stays mounted, so closing it keeps a typed draft.
// `lists` names the paged lists inside: a link to one of their pages opens the section.
export function Disclosure({ id, title, lists = [], focusSummary = false, children }: {
  id: string; title: string; lists?: readonly string[]; focusSummary?: boolean; children: ReactNode;
}) {
  const linked = useLinked(lists);
  const summary = useRef<HTMLElement>(null);
  const [open, setOpen] = useState(() => focusSummary || linked || stored().includes(id));
  const [mounted, setMounted] = useState(open);
  useEffect(() => {
    if (!linked) return;
    setOpen(true);
    setMounted(true);
  }, [linked]);
  useEffect(() => {
    if (!focusSummary) return;
    setOpen(true);
    setMounted(true);
    summary.current?.focus({ preventScroll: true });
    summary.current?.scrollIntoView?.({ block: "center" });
  }, [focusSummary]);
  return (
    <details className="disclosure" data-section={id} open={open} onToggle={(e) => {
      const now = e.currentTarget.open;
      if (now === open) return;
      setOpen(now);
      if (now) setMounted(true);
      remember(id, now);
    }}>
      <summary ref={summary}>{title}</summary>
      {mounted && <div className="stack">{children}</div>}
    </details>
  );
}

// The short form of a decision block in the desktop panel (US-124): how many wait, and the first of them.
export interface Preview { count?: number; items: readonly { key: string; text: string }[] }

// A decision block with nothing waiting folds to one line. With a `preview` a block that has something waiting folds
// to it, until a tap, an error (`alert`), or a link to one of its pages opens it. The tree stays the same, so the
// block keeps its state and typed drafts while folded.
export function Decision({ label, empty, preview, alert, lists = [], children }: {
  label: string; empty: boolean; preview?: Preview; alert?: boolean; lists?: readonly string[]; children: ReactNode;
}) {
  const [shown, setShown] = useState(false);
  const linked = useLinked(lists);
  const folds = empty || !!preview;
  const forced = !!preview && !empty && (!!alert || linked);
  return (
    <details className="decision" data-empty={empty || undefined} data-preview={(!empty && preview) ? true : undefined}
      open={!folds || shown || forced} onToggle={(e) => { if (folds) setShown(e.currentTarget.open); }}>
      <summary>
        {empty || !preview ? `${label}: nothing waiting` : (
          <>
            <span className="decision-title">{label} ({preview.count ?? "…"})</span>
            {preview.items.map((i) => <span key={i.key} className="decision-first">{i.text}</span>)}
          </>
        )}
      </summary>
      {children}
    </details>
  );
}
