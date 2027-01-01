import type { MouseEvent } from "react";
import { useCallback, useMemo, useSyncExternalStore } from "react";

// One panel (US-124): `tab` is a top tab, `home` is the tab a detail page belongs to, and `menu` is the group of a
// page behind the menu button. Each view has exactly one of the three. Old addresses (`#/<id>`) all keep working.
// An `unlisted` page opens from its parent content or an old link.
// `hint` is the one-line subtitle under each page title.
// `personalOnly` views read job-hunt data, which a corporate-role machine refuses with 403 (server.JOB_PATHS).
export const VIEWS = [
  { id: "dashboard", label: "Dashboard", menu: "History and plans", hint: "The most efficient work action now, today, this week, month, quarter, year, and at this company, with why." },
  { id: "teach", label: "Teach me", home: "practice", unlisted: true, hint: "One step at a time toward your upcoming goal." },
  { id: "today", label: "Today", tab: "Today", hint: "What to do next, and when." },
  { id: "workday", label: "Work day", home: "today", unlisted: true, hint: "What needs you first, then your goals, commitments, projects, today's steps and updates." },
  { id: "standup", label: "Standup", home: "today", hint: "What you did on each item you report on since the last standup: a talking point, its status, and the evidence." },
  { id: "notifications", label: "Notifications", home: "today", hint: "Important new events: what happened, why it matters, and the next step. Act on each one here." },
  { id: "goals", label: "Goals", menu: "History and plans", hint: "Your long-term goals and the upcoming one. Only you set them; the schedule follows." },
  { id: "week", label: "Week", menu: "History and plans", hint: "Meetings and planned work for the days ahead." },
  { id: "search", label: "Command center", home: "jobs", unlisted: true, personalOnly: true, hint: "Companies, study plan, target dates, openings, news and hours." },
  { id: "jobs", label: "Job hunt", tab: "Jobs", personalOnly: true, hint: "Where you are in the season, and which roles are worth a loop." },
  { id: "interviews", label: "Interviews", home: "jobs", personalOnly: true, hint: "How each company interviews, with sourced tips and AI rules." },
  { id: "practice", label: "Practice", tab: "Practice", hint: "Start or continue learning. Coding exercises open in Interview Vim." },
  { id: "library", label: "Library", home: "practice", personalOnly: true, hint: "Your notes imported from Notion." },
  { id: "indie", label: "Indie", menu: "Tools and settings", personalOnly: true, hint: "Every personal project at once: users, revenue, CI, tasks, its bet, and what needs you first." },
  { id: "work", label: "Work", menu: "Work evidence", hint: "Your promotion case: coverage, gaps, and the evidence behind it." },
  { id: "review", label: "Review", menu: "History and plans", hint: "Is careerbrew working? Every outcome metric against its bar." },
  { id: "reports", label: "Reports", menu: "History and plans", hint: "One page per long run: what it did, what blocks you, and what to do next." },
  { id: "actions", label: "Actions", menu: "Tools and settings", hint: "Run any careerbrew command from the browser: the same actions the CLI and agents run." },
  { id: "setup", label: "Setup", menu: "Tools and settings", hint: "This machine, its plugins, connectors, and the day watcher." },
] as const;

export type ViewId = (typeof VIEWS)[number]["id"];

interface NavView { id: string; personalOnly?: boolean; tab?: string; home?: string; menu?: string; unlisted?: boolean }
// The machine role from /api/overview: `undefined` while it loads, `null` when it could not load.
export type Role = string | null | undefined;

export const personalOnly = (v: NavView): boolean => !!v.personalOnly;
export const isBlocked = (v: NavView, role: Role): boolean => role !== "personal" && personalOnly(v);

// The views this machine may show. A blocked view is left out (issue #65). Until the role is known nothing shows:
// no blocked link flashes and no link pops in later and shifts its neighbours.
const allowed = <V extends NavView>(views: readonly V[], role: Role): V[] =>
  role === undefined ? [] : views.filter((v) => !isBlocked(v, role));

// The panel's top tabs, in VIEWS order: Today, Jobs, Practice.
export const tabsFor = <V extends NavView>(views: readonly V[], role: Role): V[] => allowed(views, role).filter((v) => v.tab);

// The pages that belong to one tab. The tab's own page links to them; no sidebar repeats them.
export const detailsFor = <V extends NavView>(views: readonly V[], home: string, role: Role): V[] => allowed(views, role).filter((v) => v.home === home && !v.unlisted);

// History, tools and settings behind the menu button. A group whose every view is blocked disappears.
export function menuFor<V extends NavView>(views: readonly V[], role: Role): { group: string; views: V[] }[] {
  const shown = allowed(views, role);
  return ["History and plans", "Work evidence", "Tools and settings"]
    .map((group) => ({ group, views: shown.filter((v) => v.menu === group) }))
    .filter((g) => g.views.length);
}

export interface Route { view: ViewId; param?: string; broken?: boolean }

// A hash is `#/<view>[/<param>][?<state>]`. The route is the part before "?"; the state after it is the app's own.
function routePart(hash: string): string {
  const q = hash.indexOf("?");
  return q < 0 ? hash : hash.slice(0, q);
}

export function parseHash(hash: string): Route {
  const [, view = "today", param] = routePart(hash).replace(/^#\/?/, "/").split("/");
  const known = VIEWS.some((v) => v.id === view);
  try {
    return { view: (known ? view : "today") as ViewId, param: param ? decodeURIComponent(param) : undefined };
  } catch {
    return { view: "today", broken: true };
  }
}

// Sent when a navigation link sets the hash in its click handler, so the route updates in that click's task
// instead of waiting for the browser's queued hashchange event (issue #311).
const ROUTE_EVENT = "careerbrew:route";

export function useRoute(): Route {
  const subscribe = useCallback((onChange: () => void) => {
    window.addEventListener("hashchange", onChange);
    window.addEventListener(ROUTE_EVENT, onChange);
    return () => {
      window.removeEventListener("hashchange", onChange);
      window.removeEventListener(ROUTE_EVENT, onChange);
    };
  }, []);
  // React rechecks the URL around subscription, so a hash change before the effect runs is never missed.
  const hash = useSyncExternalStore(subscribe, () => window.location.hash);
  // Keep the same object while the view and its parameter stay: a change of a list's page is no new route.
  const part = routePart(hash);
  return useMemo(() => parseHash(part), [part]);
}

// Follows an unmodified same-tab navigation link at once. Left to the browser's default action, the new route only
// renders when the queued hashchange task runs, then as a yieldable concurrent render. Setting the hash and
// notifying the store inside the click commits the destination (and its loading label) before paint; the later
// hashchange event sees the same URL and changes nothing. Modified clicks still open a new tab or window.
export function followLink(event: MouseEvent<HTMLAnchorElement>, hash: string): void {
  if (event.defaultPrevented || event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
  if (event.currentTarget.target && event.currentTarget.target !== "_self") return;
  event.preventDefault();
  if (window.location.hash !== hash) window.location.hash = hash;
  window.dispatchEvent(new Event(ROUTE_EVENT));
}

// The view's state in the hash after "?" (issue #146): each list's page and filter, Week's day count. The app owns
// this part and keeps bare tokens only: each key and value is 1 to 40 of a-z, 0-9, and "-". Anything else is
// dropped, so typed text never lands in the URL (and the browser's history), and no key can read as `token=`.
export type HashState = Readonly<Record<string, string>>;
const BARE = /^[a-z0-9][a-z0-9-]{0,39}$/;
export const isBare = (v: string): boolean => BARE.test(v);
const bareKey = (k: string) => BARE.test(k) && !k.endsWith("token");

export function parseState(hash: string): HashState {
  const q = hash.indexOf("?");
  const out: Record<string, string> = {};
  if (q < 0) return out;
  for (const pair of hash.slice(q + 1).split("&")) {
    const [k, v, ...rest] = pair.split("=");
    if (!rest.length && v !== undefined && bareKey(k) && BARE.test(v)) out[k] = v;
  }
  return out;
}

// The hash with `changes` applied: a null (or a value that is not a bare token) removes the key. Keys sort, so one
// state always reads as one URL.
export function withState(hash: string, changes: Record<string, string | null>): string {
  const state: Record<string, string> = { ...parseState(hash) };
  for (const [k, v] of Object.entries(changes)) {
    if (v !== null && bareKey(k) && BARE.test(v)) state[k] = v;
    else delete state[k];
  }
  const route = routePart(hash) || "#/";
  const pairs = Object.keys(state).sort().map((k) => `${k}=${state[k]}`);
  return pairs.length ? `${route}?${pairs.join("&")}` : route;
}

// Sent after the app changed its state in the hash. `history.replaceState` fires no hashchange, and paging should
// add no Back step, so the hooks listen for this too.
const STATE_EVENT = "careerbrew:hash-state";

// The view's state in the hash and a setter. Lifecycle: the state lives in the URL of this browser tab; a reload
// keeps it, and a link to another view (`#/<view>`) drops it.
export function useHashState(): [HashState, (changes: Record<string, string | null>) => void] {
  const subscribe = useCallback((onChange: () => void) => {
    window.addEventListener("hashchange", onChange);
    window.addEventListener(STATE_EVENT, onChange);
    return () => {
      window.removeEventListener("hashchange", onChange);
      window.removeEventListener(STATE_EVENT, onChange);
    };
  }, []);
  // React rechecks an external store around subscription, so a hash event cannot be lost before the effect runs.
  const hash = useSyncExternalStore(subscribe, () => window.location.hash);
  const state = useMemo(() => parseState(hash), [hash]);
  const set = useCallback((changes: Record<string, string | null>) => {
    const next = withState(window.location.hash, changes);
    if (next === window.location.hash) return;
    window.history.replaceState(window.history.state, "", next);
    window.dispatchEvent(new Event(STATE_EVENT));
  }, []);
  return [state, set];
}
