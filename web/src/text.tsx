import { Fragment, type ReactNode } from "react";
import { friendlyDay } from "./dates";

// A date (2026-10-21) never breaks at its hyphens in a narrow column: "2026-10-" then "21" read as two values (US-75).
// Nor does a time range, "(09:00–09:30)" (a Dashboard title on a phone, US-76). A date shows as a friendly day,
// "Wed Oct 21" (US-76: no ISO date in the UI); a weekday already in front of it ("planned for Tue 2026-10-20") is
// not said twice.
export function keepDates(text: string | null | undefined): ReactNode {
  if (!text) return text ?? null;
  const parts = text.split(/((?:\b(?:Mon|Tue|Wed|Thu|Fri|Sat|Sun) )?\d{4}-\d{2}-\d{2}(?![\dT])|\(\d{2}:\d{2}–\d{2}:\d{2}\))/);
  if (parts.length === 1) return text;
  return parts.map((part, i) => {
    if (!(i % 2)) return part;
    const day = /\d{4}-\d{2}-\d{2}/.exec(part);
    const label = day ? friendlyDay(day[0]) : part;
    // In narrow Week cards the year can move to the next line after the comma.
    const [date, year] = label.split(/ (?=\d{4}$)/);
    return <Fragment key={i}><span className="nowrap">{date}</span>{year && ` ${year}`}</Fragment>;
  });
}

// `code` in a message (a fix, a hint, a pivot action) shows as code, not as backticks.
export function withCode(text: string): ReactNode {
  return text.split(/`([^`]+)`/).map((part, i) => (i % 2 ? <code key={i}>{part}</code> : part));
}

// A setting or action name inside a sentence (pm_send_via, work.project.set) is what a person types, so it shows as
// code (#1624). "e.g." stays prose: each part of a dotted name has two letters or more.
export function withIds(text: string): ReactNode {
  const parts = text.split(/\b([a-z][a-z0-9-]*(?:_[a-z0-9-]+)+|[a-z][a-z0-9-]+(?:\.[a-z][a-z0-9_-]+)+)\b/);
  return parts.length === 1 ? text : parts.map((part, i) => (i % 2 ? <code key={i}>{part}</code> : part));
}

// The key a card's shortcuts act on. None with Cmd, Ctrl or Alt (Cmd+1 is the browser's), none while typing, and
// no key that presses the focused control: Space or Enter on a button, Enter on a link. Space does not press a link,
// so it stays the card's: the sidebar link that opened the view keeps the focus.
export function cardKey(e: KeyboardEvent): string | null {
  if (e.metaKey || e.ctrlKey || e.altKey) return null;
  const on = e.target instanceof Element ? e.target : null;
  if (on?.closest("input, textarea, select")) return null;
  if ((e.key === " " || e.key === "Enter") && on?.closest("button, summary")) return null;
  if (e.key === "Enter" && on?.closest("a[href]")) return null;
  return e.key;
}
