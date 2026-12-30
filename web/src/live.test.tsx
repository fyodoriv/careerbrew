import { act, cleanup, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { CHANGED_EVENT, startLiveRefresh, useLiveStatus } from "./live";
import { useData } from "./useData";

afterEach(() => {
  cleanup();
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
  it("refetches live views when the change version moves, and only them", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    let version = "a";
    let n = 0;
    vi.stubGlobal("fetch", vi.fn((url: string) => Promise.resolve(new Response(JSON.stringify(String(url).endsWith("/api/changes") ? { version } : { n: ++n }), { status: 200 }))));
    const stop = startLiveRefresh(1000);
    render(<><Probe live /><div data-testid="static"><Probe live={false} /></div></>);
    expect(await screen.findByText("n=1")).toBeInTheDocument();
    expect(await screen.findByText("n=2")).toBeInTheDocument();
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
