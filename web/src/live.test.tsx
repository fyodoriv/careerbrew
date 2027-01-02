import { act, cleanup, render, renderHook, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { CHANGED_EVENT, startLiveRefresh, useLiveStatus } from "./live";
import { useData } from "./useData";
import { clearCache, peek } from "./cache";
import { WeekView } from "./views";

afterEach(() => {
  cleanup();
  clearCache();
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

function StatusProbe() {
  const s = useLiveStatus();
  return <p data-testid="live">{s.stale ? (s.lastOk === null ? "stale, never ok" : "stale, was ok") : "live"}</p>;
}

function Probe({ live }: { live: boolean }) {
  const q = useData(() => fetch("/api/thing").then((r) => r.json() as Promise<{ n: number }>), [], { live });
  return <p>n={q.data?.n ?? "-"}</p>;
}

describe("live refresh (issue #55)", () => {
  it("US-30 reports a failed watcher update once without invalidating the views", async () => {
    vi.useFakeTimers();
    const changes = vi.fn();
    window.addEventListener(CHANGED_EVENT, changes);
    let failed: boolean | null = null;
    let offline = false;
    vi.stubGlobal("fetch", vi.fn(async () => {
      if (offline) throw new Error("server restarting");
      return { ok: true, status: 200, json: async () => ({ version: "same", watch_reload_failed: failed }) };
    }));
    const live = renderHook(useLiveStatus);
    const stop = startLiveRefresh(1000);
    const tick = async (ms = 1000) => { await act(async () => { await vi.advanceTimersByTimeAsync(ms); }); };
    try {
      await tick(0);
      expect(changes).toHaveBeenCalledTimes(1);
      expect(live.result.current.watchReloadFailed).toBe(false);
      failed = true;
      await tick();
      const warning = live.result.current;
      expect(warning).toMatchObject({ stale: false, watchReloadFailed: true });
      await tick();
      expect(live.result.current).toBe(warning);
      failed = null;
      await tick();
      expect(live.result.current).toBe(warning);
      offline = true;
      await tick(3000);
      expect(live.result.current).toMatchObject({ stale: true, watchReloadFailed: true });
      offline = false;
      await tick();
      expect(live.result.current).toMatchObject({ stale: false, watchReloadFailed: true });
      failed = false;
      await tick();
      expect(live.result.current).toMatchObject({ stale: false, watchReloadFailed: false });
      expect(changes).toHaveBeenCalledTimes(1);
      failed = true;
      await tick();
      expect(live.result.current.watchReloadFailed).toBe(true);
      act(() => stop());
      expect(live.result.current.watchReloadFailed).toBe(false);
    } finally {
      act(() => stop());
      window.removeEventListener(CHANGED_EVENT, changes);
    }
  });

  it("refetches live views when the change version moves, and only them", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    let version = "a";
    let n = 0;
    vi.stubGlobal("fetch", vi.fn((url: string) => Promise.resolve(new Response(JSON.stringify(String(url).endsWith("/api/changes") ? { version } : { n: ++n }), { status: 200 }))));
    render(<><Probe live /><div data-testid="static"><Probe live={false} /></div></>);
    expect(await screen.findByText("n=1")).toBeInTheDocument();
    expect(await screen.findByText("n=2")).toBeInTheDocument();
    // The first poll refreshes immediately. Observe both initial reads before it can finish.
    const stop = startLiveRefresh(1000);
    await act(async () => { await vi.advanceTimersByTimeAsync(1100); });
    expect(await screen.findByText("n=3")).toBeInTheDocument();
    expect(screen.getByTestId("static").textContent).toBe("n=2");
    expect(n).toBe(3);
    await act(async () => { await vi.advanceTimersByTimeAsync(1100); });
    expect(n).toBe(3);
    version = "b";
    await act(async () => { await vi.advanceTimersByTimeAsync(1100); });
    expect(await screen.findByText("n=4")).toBeInTheDocument();
    expect(screen.getByTestId("static").textContent).toBe("n=2");
    stop();
  });
  it("refreshes a live view when a write precedes the first version response", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    let releaseFirst: ((response: Response) => void) | undefined;
    let first = true;
    let n = 0;
    vi.stubGlobal("fetch", vi.fn((url: string) => {
      if (!String(url).endsWith("/api/changes")) return Promise.resolve(new Response(JSON.stringify({ n }), { status: 200 }));
      if (first) {
        first = false;
        return new Promise<Response>((resolve) => { releaseFirst = resolve; });
      }
      return Promise.resolve(new Response(JSON.stringify({ version: "after" }), { status: 200 }));
    }));
    const stop = startLiveRefresh(1000);
    render(<Probe live />);
    expect(await screen.findByText("n=0")).toBeInTheDocument();
    n = 1;
    await waitFor(() => expect(releaseFirst).toBeDefined());
    await act(async () => {
      releaseFirst?.(new Response(JSON.stringify({ version: "after" }), { status: 200 }));
      await vi.advanceTimersByTimeAsync(2100);
    });
    expect(screen.getByText("n=1")).toBeInTheDocument();
    stop();
  });

  it("ignores the first version response after stop", async () => {
    let release: ((response: Response) => void) | undefined;
    const listener = vi.fn();
    window.addEventListener("careerbrew:changed", listener);
    vi.stubGlobal("fetch", vi.fn(() => new Promise<Response>((resolve) => { release = resolve; })));
    const stop = startLiveRefresh(1000);
    await waitFor(() => expect(release).toBeDefined());
    stop();
    await act(async () => { release?.(new Response(JSON.stringify({ version: "after" }), { status: 200 })); });
    expect(listener).not.toHaveBeenCalled();
    window.removeEventListener("careerbrew:changed", listener);
  });

  it("does not let an older in-flight read replace the first refresh", async () => {
    let releaseVersion: ((response: Response) => void) | undefined;
    let releaseOld: ((response: Response) => void) | undefined;
    let loads = 0;
    vi.stubGlobal("fetch", vi.fn((url: string) => {
      if (String(url).endsWith("/api/changes")) return new Promise<Response>((resolve) => { releaseVersion = resolve; });
      loads += 1;
      if (loads === 1) return new Promise<Response>((resolve) => { releaseOld = resolve; });
      return Promise.resolve(new Response(JSON.stringify({ n: 1 }), { status: 200 }));
    }));
    const stop = startLiveRefresh(1000);
    render(<Probe live />);
    await waitFor(() => expect(releaseVersion).toBeDefined());
    await waitFor(() => expect(releaseOld).toBeDefined());
    await act(async () => { releaseVersion?.(new Response(JSON.stringify({ version: "after" }), { status: 200 })); });
    expect(await screen.findByText("n=1")).toBeInTheDocument();
    await act(async () => { releaseOld?.(new Response(JSON.stringify({ n: 0 }), { status: 200 })); });
    expect(screen.getByText("n=1")).toBeInTheDocument();
    stop();
  });

  it("retries a failed initial poll and refreshes on its first success", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const listener = vi.fn();
    window.addEventListener("careerbrew:changed", listener);
    vi.stubGlobal("fetch", vi.fn().mockRejectedValueOnce(new Error("offline")).mockResolvedValue(new Response(JSON.stringify({ version: "after" }), { status: 200 })));
    const stop = startLiveRefresh(1000);
    await act(async () => { await vi.advanceTimersByTimeAsync(1100); });
    expect(listener).toHaveBeenCalledTimes(1);
    stop();
    window.removeEventListener("careerbrew:changed", listener);
  });

  it("reports the page stale after three failed polls in a row and clears on the next success (issue #842)", async () => {
    vi.useFakeTimers();
    // Each poll takes the next outcome: the first poll works, then one failure (a restart), then three in a row.
    // A plain object, not a Response: its body resolves in microtasks, so each timer step is exactly one poll.
    const outcomes = [true, false, true, false, false, false, true];
    vi.stubGlobal("fetch", vi.fn(() => (outcomes.shift() ?? true)
      ? Promise.resolve({ ok: true, status: 200, json: () => Promise.resolve({ version: "a" }) })
      : Promise.reject(new Error("offline"))));
    render(<StatusProbe />);
    const stop = startLiveRefresh(1000);
    const tick = async () => { await act(async () => { await vi.advanceTimersByTimeAsync(1000); }); };
    await act(async () => { await vi.advanceTimersByTimeAsync(0); });
    expect(screen.getByTestId("live").textContent).toBe("live");
    await tick();  // one failure during a restart: nothing shows
    expect(screen.getByTestId("live").textContent).toBe("live");
    await tick();  // a success resets the count
    await tick();
    await tick();
    expect(screen.getByTestId("live").textContent).toBe("live");
    await tick();  // the third failure in a row
    expect(screen.getByTestId("live").textContent).toBe("stale, was ok");
    await tick();  // the next success clears it
    expect(screen.getByTestId("live").textContent).toBe("live");
    stop();
  });

  it("times out a stalled response body and recovers on a later poll", async () => {
    vi.useFakeTimers();
    let stalled = false;
    vi.stubGlobal("fetch", vi.fn(async (_path: string, init?: RequestInit) => ({
      ok: true, status: 200,
      json: () => stalled ? new Promise((_resolve, reject) => {
        init?.signal?.addEventListener("abort", () => reject(new Error("timeout")));
      }) : Promise.resolve({ version: "a" }),
    })));
    render(<StatusProbe />);
    const stop = startLiveRefresh();
    try {
      await act(async () => { await vi.advanceTimersByTimeAsync(0); });
      stalled = true;
      await act(async () => { await vi.advanceTimersByTimeAsync(40000); });
      expect(screen.getByTestId("live")).toHaveTextContent("stale, was ok");
      stalled = false;
      await act(async () => { await vi.advanceTimersByTimeAsync(15000); });
      expect(screen.getByTestId("live")).toHaveTextContent("live");
    } finally {
      act(() => stop());
    }
  });

  it("reports stale with no last update when no poll ever worked, and stop clears it", async () => {
    vi.useFakeTimers();
    vi.stubGlobal("fetch", vi.fn(() => Promise.reject(new Error("offline"))));
    render(<StatusProbe />);
    const stop = startLiveRefresh(1000);
    await act(async () => { await vi.advanceTimersByTimeAsync(2100); });
    expect(screen.getByTestId("live").textContent).toBe("stale, never ok");
    act(() => stop());
    expect(screen.getByTestId("live").textContent).toBe("live");
  });

});

it("loads the live views again when the local date changes (issue #3101)", async () => {
  vi.useFakeTimers({ shouldAdvanceTime: true });
  vi.setSystemTime(new Date(2026, 9, 19, 23, 59, 50));
  vi.stubGlobal("fetch", vi.fn(() => Promise.resolve(new Response(JSON.stringify({ version: "a" })))));
  let loads = 0;
  const count = () => { loads += 1; };
  window.addEventListener(CHANGED_EVENT, count);
  const stop = startLiveRefresh(1000);
  await act(async () => { await vi.advanceTimersByTimeAsync(2100); });
  expect(loads).toBe(1); // the first poll only
  vi.setSystemTime(new Date(2026, 9, 20, 0, 0, 5));
  await act(async () => { await vi.advanceTimersByTimeAsync(2100); });
  expect(loads).toBe(2); // once for the new day, though no file changed
  stop();
  window.removeEventListener(CHANGED_EVENT, count);
});

describe("overlapping live reads (#3377)", () => {
  it("shows seven days after six seconds while results change every four seconds", async () => {
    vi.useFakeTimers();
    let version = 0;
    const changes = setInterval(() => { version++; }, 4000);
    const reads: number[] = [];
    vi.stubGlobal("fetch", vi.fn(async (url: string) => {
      if (url === "/api/changes") return Response.json({ version: String(version) });
      if (url !== "/api/week?days=7") throw new Error("Unexpected request");
      const atStart = version;
      reads.push(atStart);
      await new Promise((resolve) => setTimeout(resolve, 6000));
      return Response.json({
        days: Array.from({ length: 7 }, (_, i) => ({
          day: `2026-10-${19 + i}`, weekday: ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"][i],
          workday: i < 5, meetings: [], free_minutes: null, work_hours: "09:00–17:00",
          schedule: i ? [] : [{ start: "2026-10-19T11:00", end: "2026-10-19T12:00", title: `Plan ${atStart}`, task: "demo" }],
        })),
      });
    }));
    const advance = async (ms: number) => { await act(async () => { await vi.advanceTimersByTimeAsync(ms); }); };
    const stop = startLiveRefresh();
    try {
      await advance(0); // Establish the initial version before opening Week.
      render(<WeekView />);
      await advance(5000);
      expect(reads).toEqual([0, 1]);
      await advance(1000);
      expect(screen.getAllByRole("article")).toHaveLength(7);
      expect(screen.getByText("Plan 0")).toBeVisible();
      await advance(4000);
      expect(reads).toEqual([0, 1, 2]);
      await advance(1000);
      expect(screen.getByText("Plan 1")).toBeVisible();
    } finally {
      stop();
      clearInterval(changes);
    }
  });

  function overlapping() {
    const pending: { resolve: (n: number) => void; reject: (e: Error) => void }[] = [];
    const load = () => new Promise<number>((resolve, reject) => pending.push({ resolve, reject }));
    const view = renderHook((key) => useData(load, [], { live: true, key }), { initialProps: "week" });
    act(() => { window.dispatchEvent(new Event(CHANGED_EVENT)); });
    expect(pending).toHaveLength(2);
    return { ...view, pending };
  }

  it("keeps the completed answer and reports a newer failure", async () => {
    const { result, pending } = overlapping();
    await act(async () => pending[0].resolve(1));
    expect(result.current).toMatchObject({ data: 1, loading: true, error: null });
    await act(async () => pending[1].reject(new Error("offline")));
    expect(result.current).toMatchObject({ data: 1, loading: false, error: expect.any(String) });
  });

  it("ignores a late answer after a newer one reached the view and cache", async () => {
    const { result, pending } = overlapping();
    await act(async () => pending[1].resolve(2));
    await act(async () => pending[0].resolve(1));
    expect(result.current).toMatchObject({ data: 2, loading: false, error: null });
    expect(peek("week")?.data).toBe(2);
  });

  it.each(["selection", "reload", "unmount"])("drops both pending answers on %s", async (change) => {
    const { result, rerender, unmount, pending } = overlapping();
    if (change === "selection") rerender("month");
    else if (change === "reload") act(() => result.current.reload());
    else unmount();
    await act(async () => { pending[0].resolve(1); pending[1].resolve(2); });
    expect(peek("week")).toBeUndefined();
    if (change !== "unmount") {
      expect(result.current.data).toBeNull();
      await act(async () => pending[2].resolve(3));
      expect(result.current.data).toBe(3);
    }
  });
});
