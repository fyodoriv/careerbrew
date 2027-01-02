import { explain } from "./act";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { api, ApiError, captureToken, duration, exercisePage, ExerciseStorageError, hhmm, keepSignIn, openSignedInTab, pairDesktop, pct, pmCopyText, SIGNED_OUT_EVENT, signIn } from "./api";

describe("token handling", () => {
  beforeEach(() => sessionStorage.clear());
  it("moves the token from the fragment to sessionStorage and strips it from the URL", () => {
    window.history.replaceState(null, "", "/#token=abc_123");
    expect(captureToken()).toBe("abc_123");
    expect(window.location.hash).toBe("#/today");
    expect(sessionStorage.getItem("careerbrew-token")).toBe("abc_123");
  });
  it("sends the token header and raises ApiError with the server message", async () => {
    sessionStorage.setItem("careerbrew-token", "t1");
    const fetchMock = vi.fn().mockResolvedValue(new Response(JSON.stringify({ error: "job-hunt views are personal-only" }), { status: 403 }));
    vi.stubGlobal("fetch", fetchMock);
    await expect(api.jobs()).rejects.toBeInstanceOf(ApiError);
    expect(fetchMock.mock.calls[0][1].headers["X-Careerbrew-Token"]).toBe("t1");
  });
});

describe("sign-in across restarts (issue #141)", () => {
  beforeEach(() => sessionStorage.clear());
  afterEach(() => { localStorage.clear(); vi.unstubAllGlobals(); });
  const reply = (status: number, body: unknown) => vi.fn().mockResolvedValue(new Response(JSON.stringify(body), { status }));

  it("discards the legacy catalog before Today can retain it", async () => {
    vi.stubGlobal("fetch", reply(200, { companies: [{ name: "Synthetic", prep_score: 73 }], patterns: {} }));
    await expect(api.changedInterviews()).resolves.toEqual({ links: [], incomplete: false });
  });

  it("keeps only the company and link target", async () => {
    const link = { name: "Meadow Labs", target: "meadow" };
    vi.stubGlobal("fetch", reply(200, { changed: [{ ...link, reason: "Private" }], companies: [] }));
    await expect(api.changedInterviews()).resolves.toEqual({ links: [link], incomplete: false });
  });

  it("rejects malformed reminder data", async () => {
    for (const changed of ["not a list", [false], [{ name: "Synthetic", target: [] }]]) {
      vi.stubGlobal("fetch", reply(200, { changed }));
      await expect(api.changedInterviews()).rejects.toThrow();
    }
  });

  it("a 401 from any view tells the app it is signed out", async () => {
    sessionStorage.setItem("careerbrew-token", "rotated");
    vi.stubGlobal("fetch", reply(401, { error: "missing or wrong token" }));
    const seen = vi.fn();
    window.addEventListener(SIGNED_OUT_EVENT, seen);
    await expect(api.today()).rejects.toBeInstanceOf(ApiError);
    window.removeEventListener(SIGNED_OUT_EVENT, seen);
    expect(seen).toHaveBeenCalledTimes(1);
  });

  it("a tab with the token asks for the sign-in cookie with the token header", async () => {
    sessionStorage.setItem("careerbrew-token", "t1");
    const fetchMock = vi.fn().mockResolvedValue(new Response("{}", { headers: { "X-Careerbrew-Proof": "synthetic-proof" } }));
    vi.stubGlobal("fetch", fetchMock);
    await keepSignIn();
    expect(fetchMock.mock.calls[0][0]).toBe("/api/session");
    expect(localStorage.getItem("careerbrew-proof") === "synthetic-proof").toBe(true);
    const restore = reply(200, { token: "synthetic" });
    vi.stubGlobal("fetch", restore);
    expect(await signIn()).toBe("ok");
    expect(restore.mock.calls[0][1].headers["X-Careerbrew-Proof"] === "synthetic-proof").toBe(true);
    vi.stubGlobal("fetch", reply(401, {}));
    expect(await signIn()).toBe("signed-out");
    expect(localStorage.getItem("careerbrew-proof") === null).toBe(true);
    expect(fetchMock.mock.calls[0][1]).toMatchObject({ method: "POST", mode: "same-origin", redirect: "error", headers: { "X-Careerbrew-Token": "t1" } });
  });

  it("signs in from the cookie, drops a token the server refuses, and says when the app does not answer", async () => {
    vi.stubGlobal("fetch", reply(200, { token: "from-cookie" }));
    expect(await signIn()).toBe("ok");
    expect(sessionStorage.getItem("careerbrew-token")).toBe("from-cookie");
    vi.stubGlobal("fetch", reply(401, { error: "missing or wrong token" }));
    expect(await signIn()).toBe("signed-out");
    expect(sessionStorage.getItem("careerbrew-token")).toBeNull();
    vi.stubGlobal("fetch", vi.fn().mockRejectedValue(new TypeError("Failed to fetch")));
    expect(await signIn()).toBe("offline");
  });

  it("recovers a refused session inside the work panel", async () => {
    sessionStorage.setItem("careerbrew-panel", "a".repeat(32));
    vi.stubGlobal("fetch", reply(403, {}));
    const result = await signIn();
    expect(result).toEqual({ error: expect.stringContaining("/work") });
    expect(JSON.stringify(result)).not.toContain("careerbrew open");
  });

  it("keeps a refused action in the same panel even with external advice from the server", () => {
    sessionStorage.setItem("careerbrew-panel", "b".repeat(32));
    const message = explain(new ApiError(401, "missing token (fix: run careerbrew open)"));
    expect(message).toContain("/work");
    expect(message).not.toContain("careerbrew open");
  });

  it("keeps offline exercises in the same panel", async () => {
    sessionStorage.setItem("careerbrew-panel", "c".repeat(32));
    vi.stubGlobal("fetch", vi.fn().mockRejectedValue(new TypeError("Failed to fetch")));
    await expect(exercisePage()).rejects.toThrow(/\/work/);
  });

  it("blocked storage directs signed-out exercises to the tab opened by the command", async () => {
    vi.stubGlobal("fetch", reply(401, {}));
    vi.stubGlobal("localStorage", undefined);
    try {
      const page = exercisePage();
      await expect(page).rejects.toBeInstanceOf(ExerciseStorageError);
      await expect(page).rejects.toThrow(/^Site storage is unavailable\. Allow site storage for this address, or run careerbrew open and open the exercises in the tab it opens\.$/);
    } finally {
      vi.unstubAllGlobals();
    }
  });

  it("offline exercises name the command that starts the web app with or without a tab token", async () => {
    vi.stubGlobal("fetch", vi.fn().mockRejectedValue(new TypeError("Failed to fetch")));
    const offline = new ApiError(0, "The web app does not answer. Run careerbrew open.");
    await expect(exercisePage()).rejects.toThrow(offline);
    sessionStorage.setItem("careerbrew-token", "synthetic-token");
    await expect(exercisePage()).rejects.toThrow(offline);
  });

  it.each([401, 403])("signals a refused sign-in on %i", async (status) => {
    sessionStorage.setItem("careerbrew-token", "synthetic");
    const seen = vi.fn();
    window.addEventListener(SIGNED_OUT_EVENT, seen);
    try {
      vi.stubGlobal("fetch", reply(status, {}));
      await keepSignIn();
      expect(seen).toHaveBeenCalledTimes(1);
    } finally {
      window.removeEventListener(SIGNED_OUT_EVENT, seen);
    }
  });

  it("keeps known repairs and replaces other details with a safe next step", async () => {
    const repair = "server error: machine.yaml cannot be read, so check it with careerbrew data edit machine.yaml.";
    sessionStorage.setItem("careerbrew-token", "synthetic");
    vi.stubGlobal("fetch", reply(500, { error: repair }));
    await expect(exercisePage()).rejects.toThrow(new ApiError(500, repair));
    vi.stubGlobal("fetch", reply(500, { error: repair + " synthetic detail" }));
    await expect(exercisePage()).rejects.toThrow(new ApiError(500, "Could not load exercises. Check the data folder and retry."));
    sessionStorage.clear();
    vi.stubGlobal("fetch", reply(500, { error: "synthetic detail" }));
    expect(await signIn()).toEqual({ error: "Sign-in failed. Check the data folder and retry." });
  });

  it.each([false, true])("keeps the read timeout during restore or exercise loading (tab token: %s)", async (signedIn) => {
    if (signedIn) sessionStorage.setItem("careerbrew-token", "synthetic");
    vi.useFakeTimers();
    try {
      const stalled = vi.fn((_url: string, init: RequestInit) => new Promise((_resolve, reject) => {
        init.signal?.addEventListener("abort", () => reject(init.signal?.reason));
      }));
      vi.stubGlobal("fetch", stalled);
      const result = expect(exercisePage()).rejects.toThrow(new ApiError(408, "This takes too long. Retry."));
      await vi.advanceTimersByTimeAsync(30_000);
      await result;
      expect(stalled).toHaveBeenCalledTimes(1);
      expect(stalled.mock.calls[0][1]).toMatchObject({ mode: "same-origin", redirect: "error" });
    } finally {
      vi.useRealTimers();
    }
  });

  it("retries exercises once with a restored token only after a 401", async () => {
    sessionStorage.setItem("careerbrew-token", "expired");
    const requests: string[] = [];
    vi.stubGlobal("fetch", async (path: string, init: RequestInit) => {
      requests.push(path);
      if (path === "/api/session") return new Response(JSON.stringify({ token: "renewed" }));
      return new Response("form", { status: new Headers(init.headers).get("X-Careerbrew-Token") === "renewed" ? 200 : 401 });
    });
    expect(await exercisePage()).toBe("form");
    expect(requests).toEqual(["/exercises", "/api/session", "/exercises"]);
  });

  it("a late cookie response cannot replace a newer sign-in", async () => {
    vi.stubGlobal("fetch", reply(200, { token: "old" }));
    const pending = signIn();
    sessionStorage.setItem("careerbrew-token", "fresh");
    await pending;
    expect(sessionStorage.getItem("careerbrew-token") === "fresh").toBe(true);
  });

  it("a delayed panel pairing response keeps the newer signed link and browser proof", async () => {
    let redeem!: (response: Response) => void;
    const fetchMock = vi.fn()
      .mockImplementationOnce(() => new Promise<Response>(resolve => { redeem = resolve; }))
      .mockResolvedValueOnce(new Response("{}", { headers: { "X-Careerbrew-Proof": "fresh-proof" } }))
      .mockResolvedValueOnce(new Response("{}"));
    vi.stubGlobal("fetch", fetchMock);
    const pending = pairDesktop("a".repeat(64));
    expect(fetchMock.mock.calls[0][0]).toBe("/api/desktop/pair");
    captureToken("#token=fresh-token");
    await keepSignIn();
    redeem(new Response(JSON.stringify({ token: "old-token" }), {
      headers: { "X-Careerbrew-Proof": "old-proof" },
    }));
    await pending;
    await api.today();
    expect({
      token: fetchMock.mock.calls[2][1].headers["X-Careerbrew-Token"],
      proof: localStorage.getItem("careerbrew-proof"),
    }).toEqual({ token: "fresh-token", proof: "fresh-proof" });
    expect(fetchMock.mock.calls[0][1]).toMatchObject({ mode: "same-origin", redirect: "error", credentials: "omit" });
  });

  it("a delayed old session save cannot replace the newer cookie", async () => {
    // The browser stores a cookie when its response arrives. Deliver the newest first.
    let cookie = "";
    const waiting: (() => void)[] = [];
    vi.stubGlobal("fetch", (path: string, init: RequestInit = {}) => {
      const headers = new Headers(init.headers);
      if (path === "/api/desktop/pair") return Promise.resolve(new Response(JSON.stringify({ token: "old-token" })));
      if (init.method === "POST") return new Promise<Response>(resolve => waiting.push(() => {
        cookie = headers.get("X-Careerbrew-Token")!;
        resolve(new Response("{}", { headers: { "X-Careerbrew-Proof": "proof-" + cookie } }));
      }));
      const ok = headers.get("X-Careerbrew-Proof") === "proof-" + cookie;
      return Promise.resolve(new Response(JSON.stringify(ok ? { token: cookie } : {}), { status: ok ? 200 : 401 }));
    });
    const tick = () => new Promise(done => setTimeout(done, 0));
    await pairDesktop("a".repeat(64));
    await tick();
    captureToken("#token=fresh-token");
    const saved = keepSignIn();
    await tick();
    while (waiting.length) { waiting.pop()!(); await tick(); }
    await saved;
    sessionStorage.clear(); // A new tab has only the cookie and the proof.
    expect(await signIn()).toBe("ok");
    expect(sessionStorage.getItem("careerbrew-token") === "fresh-token").toBe(true);
  });

  it("a restore refusal cannot erase a new sign-in during the request", async () => {
    vi.stubGlobal("fetch", reply(401, {}));
    const pending = signIn();
    sessionStorage.setItem("careerbrew-token", "fresh");
    await pending;
    expect(sessionStorage.getItem("careerbrew-token") === "fresh").toBe(true);
  });

  it("the sign-in page's button asks the server to open a tab and never sees the token", async () => {
    const fetchMock = reply(200, { opened: true });
    vi.stubGlobal("fetch", fetchMock);
    expect(await openSignedInTab("week")).toBeNull();
    expect(fetchMock.mock.calls[0][0]).toBe("/api/session/open");
    expect(JSON.parse(fetchMock.mock.calls[0][1].body)).toEqual({ view: "week" });
    vi.stubGlobal("fetch", reply(409, { error: "could not open a browser from the web app here (fix: run `careerbrew open` in a terminal)" }));
    expect(await openSignedInTab("week")).toMatch(/careerbrew open/);
  });
});

describe("runActionOrThrow (issue #856)", () => {
  beforeEach(() => sessionStorage.clear());
  afterEach(() => vi.unstubAllGlobals());
  const reply = (body: unknown) => vi.fn().mockResolvedValue(new Response(JSON.stringify(body), { status: 200 }));

  it("returns the ActionResult when the command exits 0", async () => {
    const body = { action: "indie.dashboard", argv: ["careerbrew", "indie", "dashboard"], exit: 0, output: "ok\n" };
    vi.stubGlobal("fetch", reply(body));
    await expect(api.runActionOrThrow("indie.dashboard", { refresh: true })).resolves.toEqual(body);
  });

  it("trims the masked reason and drops the first error prefix", async () => {
    vi.stubGlobal("fetch", reply({ action: "indie.dashboard", argv: [], exit: 2, output: "  error: Scan failed at /sample/input\n" }));
    await expect(api.runActionOrThrow("indie.dashboard", { refresh: true })).rejects.toThrow(/^Scan failed at \[path\]$/);
  });

  it("names the action and exit number when a failed command printed nothing", async () => {
    vi.stubGlobal("fetch", reply({ action: "indie.dashboard", argv: [], exit: 2, output: "  \n" }));
    await expect(api.runActionOrThrow("indie.dashboard", { refresh: true })).rejects.toThrow(/^indie dashboard stopped with exit 2$/);
  });
});

describe("formatting", () => {
  it("formats times and percentages", () => {
    expect(hhmm("2026-10-19T09:30:00-04:00")).toBe("09:30");
    expect(pct(0.456)).toBe("46%");
    expect(pct(null)).toBe("—");
  });
  it("formats minutes as hours and minutes", () => {
    expect(duration(45)).toBe("45m");
    expect(duration(120)).toBe("2h");
    expect(duration(465)).toBe("7h 45m");
    expect(duration(-5)).toBe("0m");
  });
});

describe("PM update copy text (issue #145)", () => {
  const body = "Done today:\n• billing: [close the ledger](https://jira.example.com/browse/BILL-7)\n    ◦ see <https://docs.example.com/ledger>\n• tooling: [https://github.example.com/o/r/pull/3](https://github.example.com/o/r/pull/3)\n\n";
  it("copies the body only for Slack, with bullets, indentation, and delimited fallback URLs", () => {
    expect(pmCopyText({ subject: "Daily update 2026-10-19", via: "slack" }, body)).toBe(
      "Done today:\n• billing: close the ledger <https://jira.example.com/browse/BILL-7>\n    ◦ see <https://docs.example.com/ledger>\n• tooling: <https://github.example.com/o/r/pull/3>",
    );
  });
  it("puts the subject line first for email", () => {
    expect(pmCopyText({ subject: "Daily update 2026-10-19", via: "email" }, "billing: 3 commits.")).toBe("Daily update 2026-10-19\n\nbilling: 3 commits.");
  });
});
