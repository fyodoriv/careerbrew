import { useCallback, useLayoutEffect, useRef, useState } from "react";
import { explain } from "./act";
import { ApiError } from "./api";
import { peek, restore, save } from "./cache";
import { CHANGED_EVENT } from "./live";

export interface Loadable<T> {
  data: T | null;
  error: string | null;
  loading: boolean;
  reload: () => void;
  // When `data` came from the page's cache (issue #142): the time it was fetched, and whether new data is known
  // to exist (`/api/changes` moved). Null once a fresh answer arrived.
  cached: { at: number; stale: boolean } | null;
}

// A loader may name its endpoint (`api.today.key`); it keys the page's cache unless `opts.key` says otherwise.
type Loader<T> = (() => Promise<T>) & { key?: string };

// Load data for a view; `reload` refetches after an action (adding a task, toggling the watcher).
// `live` views also refetch, keeping the old data on screen, when the server reports new data.
// With a key, the last answer shows at once (from memory on a view switch, from the tab's encrypted copy on a
// reload) and the fresh one replaces it when it arrives: stale-while-revalidate (issue #142).
export function useData<T>(load: Loader<T>, deps: unknown[] = [], opts: { live?: boolean; key?: string | null } = {}): Loadable<T> {
  const key = opts.key === undefined ? (load.key ?? null) : opts.key;
  const first = key ? peek<T>(key) : undefined;
  const [data, setData] = useState<T | null>(first?.data ?? null);
  const [cached, setCached] = useState<Loadable<T>["cached"]>(first ? { at: first.at, stale: first.stale } : null);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const [tick, setTick] = useState(0);
  const revision = useRef(0);
  // Switch the visible answer together with its key, before the browser paints the new selection.
  // A same-key retry keeps the old answer and its warning.
  const [selected, setSelected] = useState(key);
  if (selected !== key) {
    setSelected(key);
    setData(first?.data ?? null);
    setCached(first ? { at: first.at, stale: first.stale } : null);
    setError(null);
    setLoading(true);
  }
  const shownKey = useRef<string | null | undefined>(first ? key : undefined);
  // Loading at once: a Retry click replaces the error with "Loading …" in the same render.
  const reload = useCallback(() => {
    setLoading(true);
    // Reject pre-save answers even before React commits this reload.
    setTick(++revision.current);
  }, []);
  const live = !!opts.live;
  useLayoutEffect(() => {
    let alive = true;
    const current = () => alive && tick === revision.current;
    // Only live reads for this selection and reload share an order (#3377).
    let started = 0;
    let shown = 0;
    if (key && shownKey.current !== key) {
      // A new endpoint (first mount, or new arguments): show its last answer while the fresh one loads.
      const show = (e: { data: T; at: number; stale: boolean }) => {
        shownKey.current = key;
        setData(e.data);
        setCached({ at: e.at, stale: e.stale });
      };
      const hit = peek<T>(key);
      if (hit) show(hit);
      else void restore<T>(key).then((e) => current() && e && !shown && show(e));
    }
    const read = async () => {
      if (!current()) return;
      const id = ++started;
      setLoading(true);
      try {
        const d = await load();
        if (!current() || id <= shown) return;
        shown = id;
        shownKey.current = key;
        setData(d);
        setCached(null);
        if (id === started) setError(null);
        if (key) save(key, d);
      } catch (e) {
        if (current() && id === started) {
          setError(e instanceof ApiError && e.status === 403 ? `This view is not available here: ${e.message}` : explain(e));
        }
      } finally {
        if (current() && id === started) setLoading(false);
      }
    };
    void read();
    if (live) window.addEventListener(CHANGED_EVENT, read);
    return () => {
      alive = false;
      if (live) window.removeEventListener(CHANGED_EVENT, read);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [tick, key, live, ...deps]);
  return { data, error, loading, reload, cached };
}
