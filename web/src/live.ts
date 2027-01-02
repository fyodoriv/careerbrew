// Live refresh (issue #55): poll the server's change version while the tab is visible,
// and tell live views to refetch when it moves. A move also marks the page's cached views stale (issue #142).
// Lifecycle: browser-page scope; startLiveRefresh returns a stop function that App calls on unmount.
// Repeated poll failures are not silent (issue #842): after STALE_AFTER_FAILURES failures in a row the poller
// reports the page stale with the time of the last good poll, and the next success clears it.
import { useEffect, useState } from "react";
import { api } from "./api";
import { markAllStale } from "./cache";

export const CHANGED_EVENT = "careerbrew:changed";
export const LIVE_STATUS_EVENT = "careerbrew:live-status";
// 3 polls at the default 5 s interval: about 15 s. One failure during a server restart shows nothing.
export const STALE_AFTER_FAILURES = 3;

// `lastOk`: the time (ms) of the last good poll, or null when no poll worked since the page opened.
export interface LiveStatus { stale: boolean; lastOk: number | null; watchReloadFailed: boolean; retry?: () => void }

export function startLiveRefresh(intervalMs = 5000): () => void {
  let last: string | null = null;
  let pending: AbortController | null = null;
  let stopped = false;
  let failures = 0;
  let stale = false;
  let watchReloadFailed = false;
  let lastOk: number | null = null;
  let day = new Date().toDateString();
  // Keep the last watcher result during a server restart. Only a successful
  // poll or the end of this signed-in page can clear it.
  const report = (next: boolean, failed = watchReloadFailed) => {
    if (next === stale && failed === watchReloadFailed) return;
    stale = next;
    watchReloadFailed = failed;
    window.dispatchEvent(new CustomEvent<LiveStatus>(LIVE_STATUS_EVENT, { detail: { stale, lastOk, watchReloadFailed, retry: next ? check : undefined } }));
  };
  const check = async () => {
    if (stopped || pending || document.visibilityState !== "visible") return;
    const request = new AbortController();
    pending = request;
    // Bound both fetch and the body read. A stalled stream must release the next poll.
    const timeout = window.setTimeout(() => request.abort(), 5000);
    try {
      const { version, watch_reload_failed } = await api.changes(request.signal);
      if (stopped) return;
      failures = 0;
      lastOk = Date.now();
      report(false, watch_reload_failed === true);
      // A new local day is a change too: Today and Dashboard must not keep yesterday.
      const today = new Date().toDateString();
      const changed = last === null || version !== last || today !== day;
      last = version;
      day = today;
      if (changed) {
        markAllStale();
        window.dispatchEvent(new Event(CHANGED_EVENT));
      }
    } catch {
      // The server may be restarting: try again on the next tick, and say so once failures repeat.
      if (stopped) return;
      failures += 1;
      if (failures >= STALE_AFTER_FAILURES) report(true);
    } finally {
      window.clearTimeout(timeout);
      pending = null;
    }
  };
  void check();
  const timer = window.setInterval(() => void check(), intervalMs);
  const onVisible = () => void check();
  document.addEventListener("visibilitychange", onVisible);
  return () => {
    stopped = true;
    pending?.abort();
    report(false, false);
    window.clearInterval(timer);
    document.removeEventListener("visibilitychange", onVisible);
  };
}

// The poller's state for the page: App shows one notice while it is stale.
export function useLiveStatus(): LiveStatus {
  const [status, setStatus] = useState<LiveStatus>({ stale: false, lastOk: null, watchReloadFailed: false });
  useEffect(() => {
    const on = (e: Event) => setStatus((e as CustomEvent<LiveStatus>).detail);
    window.addEventListener(LIVE_STATUS_EVENT, on);
    return () => window.removeEventListener(LIVE_STATUS_EVENT, on);
  }, []);
  return status;
}
