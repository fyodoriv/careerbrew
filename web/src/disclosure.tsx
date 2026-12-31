import { type ReactNode, useEffect, useState } from "react";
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

// A closed section reads nothing. Once opened it stays mounted, so closing it keeps a typed draft.
// `lists` names the paged lists inside: a link to one of their pages opens the section.
export function Disclosure({ id, title, lists = [], children }: { id: string; title: string; lists?: readonly string[]; children: ReactNode }) {
  const [state] = useHashState();
  const linked = Object.keys(state).some((k) => lists.some((l) => k === l || k.startsWith(`${l}-`)));
  const [open, setOpen] = useState(() => linked || stored().includes(id));
  const [mounted, setMounted] = useState(open);
  useEffect(() => {
    if (!linked) return;
    setOpen(true);
    setMounted(true);
  }, [linked]);
  return (
    <details className="disclosure" data-section={id} open={open} onToggle={(e) => {
      const now = e.currentTarget.open;
      if (now === open) return;
      setOpen(now);
      if (now) setMounted(true);
      remember(id, now);
    }}>
      <summary>{title}</summary>
      {mounted && <div className="stack">{children}</div>}
    </details>
  );
}

// A decision block with nothing waiting folds to one line. The tree stays the same, so the block keeps its state
// when it fills or empties.
export function Decision({ label, empty, children }: { label: string; empty: boolean; children: ReactNode }) {
  const [shown, setShown] = useState(false);
  return (
    <details className="decision" data-empty={empty || undefined} open={!empty || shown} onToggle={(e) => { if (empty) setShown(e.currentTarget.open); }}>
      <summary>{label}: nothing waiting</summary>
      {children}
    </details>
  );
}
