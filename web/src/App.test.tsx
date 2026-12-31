import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import App from "./App";
import { SignInPage } from "./signin";

beforeEach(() => sessionStorage.setItem("careerbrew-token", "synthetic-token"));  // a tab opened with a careerbrew link
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  window.location.hash = "";
  sessionStorage.clear();
});

const OVERVIEW = { plugins: [], watcher: { state: "off", running: false, reloads: 0, today: {} } };

// Answers /api/overview when `answer` is called; every other endpoint fails, so views show their error and never crash.
function stubServer() {
  const calls: string[] = [];
  let answer: (role: string) => void = () => {};
  const role = new Promise<string>((r) => (answer = r));
  vi.stubGlobal("fetch", vi.fn((url: string) => {
    calls.push(String(url));
    if (String(url).endsWith("/api/overview")) return role.then((r) => new Response(JSON.stringify({ ...OVERVIEW, role: r }), { status: 200 }));
    return Promise.resolve(new Response(JSON.stringify({ error: "synthetic" }), { status: 500 }));
  }));
  return { calls, answer };
}

const navLabels = () => [...document.querySelectorAll(".nav-label")].map((e) => e.textContent);

describe("app shell on a corporate machine (issue #52)", () => {
  it("hides job-hunt views and never fetches their endpoints", async () => {
    const calls: string[] = [];
    vi.stubGlobal("fetch", vi.fn((url: string) => {
      calls.push(String(url));
      const body = String(url).endsWith("/api/overview") ? { role: "corporate", plugins: [], watcher: { state: "off", running: false, reloads: 0, today: {} } } : {};
      return Promise.resolve(new Response(JSON.stringify(body), { status: 200 }));
    }));
    window.location.hash = "#/jobs";
    render(<App />);
    expect(await screen.findByText(/job-hunt views are personal-only/)).toBeInTheDocument();
    expect(screen.queryByRole("link", { name: "Jobs" })).toBeNull();
    expect(calls.some((c) => /\/api\/(jobs|interviews|cards|library)/.test(c))).toBe(false);
  });
});

const openMenu = () => fireEvent.click(screen.getByRole("button", { name: "History, tools and settings" }));

describe("tabs and menu follow the blocked views (issue #65)", () => {
  it("never shows a blocked link while the machine role loads, then keeps only what this machine may open", async () => {
    const { calls, answer } = stubServer();
    window.location.hash = "#/jobs";
    render(<App />);
    expect(await screen.findByRole("heading", { level: 1, name: "Job hunt" })).toBeInTheDocument();
    expect(screen.queryByRole("link", { name: "Jobs" })).toBeNull();  // the role is not known yet
    expect(navLabels()).toEqual([]);
    answer("corporate");
    expect(await screen.findByRole("link", { name: "Today" })).toBeInTheDocument();
    openMenu();
    expect(navLabels()).toEqual(["History and plans", "Work evidence", "Tools and settings"]);
    expect(screen.getByRole("link", { name: "Practice" })).toBeInTheDocument();
    for (const name of ["Command center", "Jobs", "Interviews", "Library", "Indie"]) expect(screen.queryByRole("link", { name })).toBeNull();
    expect(screen.getByText(/job-hunt views are personal-only/)).toBeInTheDocument();
    expect(calls.some((c) => /\/api\/(jobs|interviews|cards|library|explanations|exercises|drill)/.test(c))).toBe(false);
  });

  it("keeps Practice on a corporate machine with the general lesson and no personal calls", async () => {
    const { calls, answer } = stubServer();
    window.location.hash = "#/practice";
    render(<App />);
    answer("corporate");
    expect(await screen.findByRole("link", { name: "Continue your lesson" })).toHaveAttribute("href", "#/teach");
    expect(screen.queryByText(/job-hunt views are personal-only/)).toBeNull();
    expect(calls.some((c) => /\/api\/(jobs|interviews|cards|study|library|explanations|exercises|drill|indie)/.test(c))).toBe(false);
  });

  it("shows all three tabs on a personal machine", async () => {
    const { answer } = stubServer();
    window.location.hash = "#/review";
    render(<App />);
    answer("personal");
    for (const name of ["Today", "Jobs", "Practice"]) expect(await screen.findByRole("link", { name })).toBeInTheDocument();
  });
});

describe("panel navigation (issue #311)", () => {
  it("mounts the destination's loading label in the click itself, before any hashchange event", async () => {
    const { answer } = stubServer();
    window.location.hash = "#/review";
    render(<App />);
    answer("personal");
    const link = await screen.findByRole("link", { name: "Today" });
    fireEvent.click(link);
    expect(window.location.hash).toBe("#/today");
    expect(link).toHaveAttribute("aria-current", "page");
    expect(screen.getByRole("heading", { level: 1, name: "Today" })).toBeInTheDocument();
    expect(screen.getByText("Loading the next step…")).toBeInTheDocument();
  });

  it("leaves modified clicks to the browser so they can open a new tab", async () => {
    const { answer } = stubServer();
    window.location.hash = "#/review";
    render(<App />);
    answer("personal");
    const link = await screen.findByRole("link", { name: "Today" });
    fireEvent.click(link, { metaKey: true });
    expect(window.location.hash).toBe("#/review");
    expect(screen.getByRole("heading", { level: 1, name: "Review" })).toBeInTheDocument();
    // The Review page has two blocks, and each one shows its own error.
    await waitFor(() => expect(screen.getAllByRole("alert").some((alert) => alert.textContent?.includes("Could not load metrics"))).toBe(true));
  });

  it("still follows Back and Forward hash changes", async () => {
    const { answer } = stubServer();
    window.location.hash = "#/review";
    render(<App />);
    answer("personal");
    await screen.findByRole("link", { name: "Today" });
    act(() => {
      window.history.replaceState(null, "", "#/goals");
      window.dispatchEvent(new HashChangeEvent("hashchange"));
    });
    expect(await screen.findByRole("heading", { level: 1, name: "Goals" })).toBeInTheDocument();
    expect(await screen.findByRole("alert")).toHaveTextContent("Could not load your goals");
  });
});

describe("sign-in across restarts (issue #141)", () => {
  it("keeps the refused task across cookie recovery without submitting twice", async () => {
    window.location.hash = "#/week";
    const server = { token: "synthetic-token", cookie: "synthetic-token" };
    const calls = stubSession(server);
    render(<App />);
    fireEvent.change(await screen.findByLabelText("New task"), { target: { value: "Prepare release notes" } });
    server.cookie = server.token = "rotated";
    fireEvent.click(screen.getByText("Add task"));
    await waitFor(() => expect(sessionStorage.getItem("careerbrew-token")).toBe("rotated"));
    await screen.findByText(/submit the task again/i);
    expect(screen.getByLabelText("New task")).toHaveValue("Prepare release notes");
    expect(calls.filter((c) => c === "POST /api/tasks")).toHaveLength(1);
  });

  it("shows the sign-in store repair and Retry instead of asking for another tab", async () => {
    sessionStorage.clear();
    vi.stubGlobal("fetch", vi.fn(async () => new Response(JSON.stringify({ error: "Check the data folder" }), { status: 500 })));
    render(<App />);
    expect(await screen.findByRole("alert")).toHaveTextContent("Check the data folder");
    expect(screen.getByText("Retry")).toBeVisible();
    expect(screen.queryByText("Open a signed-in tab")).toBeNull();
  });

  // A synthetic server: /api/session answers from `cookie` (the browser sends it), /api/overview needs `token` in the header.
  function stubSession(opts: { cookie: string | null; token: string; open?: () => void }) {
    const calls: string[] = [];
    vi.stubGlobal("fetch", vi.fn((url: string, init?: RequestInit) => {
      const path = String(url);
      const method = init?.method ?? "GET";
      calls.push(`${method} ${path}`);
      const json = (status: number, body: unknown) => Promise.resolve(new Response(JSON.stringify(body), { status }));
      const sent = (init?.headers as Record<string, string> | undefined)?.["X-Careerbrew-Token"];
      if (path === "/api/session" && method === "GET") return opts.cookie === opts.token ? json(200, { token: opts.cookie }) : json(401, { error: "missing or wrong token" });
      if (path === "/api/session/open") return (opts.open?.(), json(200, { opened: true }));
      if (sent !== opts.token) return json(401, { error: "missing or wrong token (fix: run `careerbrew open` in a terminal)" });
      if (path === "/api/session") return json(200, { signed_in: true, cookie: true });
      if (path === "/api/overview") return json(200, { ...OVERVIEW, role: "personal" });
      return json(500, { error: "synthetic" });
    }));
    return calls;
  }

  it("a bookmark with no link signs in from the cookie and keeps the token for this tab", async () => {
    sessionStorage.clear();
    const calls = stubSession({ cookie: "fresh-token", token: "fresh-token" });
    window.location.hash = "#/review";
    render(<App />);
    expect(await screen.findByRole("link", { name: "Job hunt" })).toBeInTheDocument();
    expect(sessionStorage.getItem("careerbrew-token")).toBe("fresh-token");
    expect(calls[0]).toBe("GET /api/session");
    expect(screen.queryByRole("heading", { name: "Sign in to careerbrew" })).toBeNull();
  });

  it("a tab with a link asks for the cookie once and renders at once", async () => {
    const calls = stubSession({ cookie: null, token: "synthetic-token" });
    window.location.hash = "#/review";
    render(<App />);
    expect(await screen.findByRole("link", { name: "Job hunt" })).toBeInTheDocument();
    expect(calls.filter((c) => c === "POST /api/session")).toHaveLength(1);
    expect(calls).not.toContain("GET /api/session");
  });

  it("a link with a token in an open tab opens its view and leaves no token in the address", async () => {
    stubSession({ cookie: null, token: "synthetic-token" });
    window.location.hash = "#/review";
    render(<App />);
    await screen.findByRole("link", { name: "Job hunt" });
    act(() => {
      sessionStorage.clear();
      window.history.replaceState(null, "", "#/goals&token=synthetic-token");
      window.dispatchEvent(new HashChangeEvent("hashchange"));
    });
    expect(window.location.hash).toBe("#/goals");
    expect(sessionStorage.getItem("careerbrew-token")).toBe("synthetic-token");
    expect(await screen.findByRole("heading", { level: 1, name: "Goals" })).toBeInTheDocument();
  });

  it("blocked storage directs the owner to the opened tab without retrying", async () => {
    vi.stubGlobal("localStorage", undefined);
    stubSession({ cookie: null, token: "synthetic-token" });
    const retry = vi.fn();
    vi.useFakeTimers();
    try {
      render(<SignInPage state="signed-out" view="today" onRetry={retry} busy={false} />);
      await act(async () => { fireEvent.click(screen.getByRole("button", { name: "Open a signed-in tab" })); });
      expect(screen.getByRole("status")).toHaveTextContent("Continue in the signed-in tab that just opened.");
      await act(async () => { await vi.advanceTimersByTimeAsync(16000); });
      expect(retry).not.toHaveBeenCalled();
    } finally {
      vi.useRealTimers();
    }
  });

  it("a rotated token shows the sign-in page with the one command and a button that opens a signed-in tab", async () => {
    let cookie: string | null = "old-token";
    const opened = vi.fn(() => (cookie = "new-token"));
    sessionStorage.setItem("careerbrew-token", "old-token");  // the tab and its cookie hold the token from before the rotation
    stubSession({ get cookie() { return cookie; }, token: "new-token", open: opened });
    window.location.hash = "#/review";
    render(<App />);
    expect(await screen.findByRole("heading", { name: "Sign in to careerbrew" })).toBeInTheDocument();
    expect(screen.getByText("careerbrew open")).toBeInTheDocument();
    expect(sessionStorage.getItem("careerbrew-token")).toBeNull();  // the old token is dropped
    vi.useFakeTimers({ shouldAdvanceTime: true });
    try {
      fireEvent.click(screen.getByRole("button", { name: "Open a signed-in tab" }));
      expect(await screen.findByText(/A signed-in tab opened/)).toBeInTheDocument();
      expect(opened).toHaveBeenCalledTimes(1);
      await act(async () => { await vi.advanceTimersByTimeAsync(1100); });
      expect(await screen.findByRole("link", { name: "Job hunt" })).toBeInTheDocument();
      expect(screen.queryByRole("heading", { name: "Sign in to careerbrew" })).toBeNull();
      expect(sessionStorage.getItem("careerbrew-token")).toBe("new-token");
    } finally {
      vi.useRealTimers();
    }
  });
});

describe("live refresh that stops answering (issue #842)", () => {
  it("shows one page notice after three failed polls and clears it on the next success", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    let down = true;
    vi.stubGlobal("fetch", vi.fn((url: string) => {
      if (String(url).endsWith("/api/changes")) {
        return down ? Promise.reject(new Error("offline")) : Promise.resolve(new Response(JSON.stringify({ version: "a" }), { status: 200 }));
      }
      return Promise.resolve(new Response(JSON.stringify({ error: "synthetic" }), { status: 500 }));
    }));
    window.location.hash = "#/today";
    render(<App />);
    await act(async () => { await vi.advanceTimersByTimeAsync(5100); });
    expect(screen.queryByText(/Live refresh stopped/)).toBeNull();  // two failures: maybe a restart
    await act(async () => { await vi.advanceTimersByTimeAsync(5000); });
    expect(await screen.findByText("Live refresh stopped: careerbrew is not answering. No update since this page opened.")).toBeInTheDocument();
    down = false;
    fireEvent.click(screen.getByText("Retry", { selector: ".live-stale button" }));
    await act(async () => { await vi.advanceTimersByTimeAsync(0); });
    expect(screen.queryByText(/Live refresh stopped/)).toBeNull();
    vi.useRealTimers();
  });
});
