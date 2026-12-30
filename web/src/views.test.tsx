import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { AgentActivity } from "./agents";
import { NotificationsView } from "./notifications";
import { CHANGED_EVENT } from "./live";
import { clearCache } from "./cache";
import { keepDates } from "./text";
import { PmCopyBar, PmUpdate } from "./daylog";
import { useDayLog } from "./useDayLog";
import { ActiveNow, DashboardView, DataTable, InterviewsView, JobsView, LibraryView, PracticeView, ReportProblem, ReviewView, SetupView, State, TodayView, WeekView, WorkView } from "./views";

// The day log Today and Dashboard's Copy update bar (#145) load beside the view's own data.
const EMPTY_LOG = { log: { day: "2026-10-19", tomorrow: "2026-10-20", done: {}, planned: [], blockers: [], questions: [], advice: [] }, markdown: "", pm: { subject: "Daily update", body: "", to: "" }, inbox: [], history: [] };

function mockApi(body: unknown, status = 200) {
  // A fresh body per call. The Today view also loads the daily log and the open asks; give them empty ones unless the test is about errors.
  const side = (url: string) => (url.includes("/api/daylog") ? EMPTY_LOG : url.includes("/api/inbox") ? { inbox: [] } : url.includes("/api/feed/asks") ? NO_ASKS : url.includes("/api/handovers") ? NO_HANDOVERS : null);
  vi.stubGlobal("fetch", vi.fn((url: string) => Promise.resolve(new Response(JSON.stringify((status === 200 && side(String(url))) || body), { status }))));
}

const NO_HANDOVERS = { calls: 0, handed: 0, share: null, commands: [] };
const NO_ASKS = { asks: [], total: 0, events: 0, overdue_hours: 8 };
const TODAY = {
  plan: { day: "2026-10-19", meetings: [], free_minutes: 420, focus_minutes: 336, calibration: 1, schedule: [], unplaced: [], calendar_errors: [] },
  next: { kind: "task", text: "Add a task." }, results: [], summary: {},
};

afterEach(() => { vi.unstubAllGlobals(); vi.useRealTimers(); });

describe("views", () => {
  function pendingSave() {
    let finish!: (response: Response) => void;
    const pending = new Promise<Response>((resolve) => { finish = resolve; });
    const save = vi.fn(() => pending);
    vi.stubGlobal("fetch", vi.fn((url: string, options?: RequestInit) =>
      options?.method === "POST" ? save() : Promise.resolve(Response.json({ days: [] }))));
    return { save, finish };
  }

  it.each([
    [200, "Send notes", "Send notes"],
    [200, "Write notes", ""],
    [400, "Write notes", "Write notes"],
    [400, "Send notes", "Send notes"],
  ] as const)("Week after HTTP %i with %s in the field leaves %s", async (status, edited, expected) => {
    const { save, finish } = pendingSave();
    render(<WeekView />);
    const title = screen.getByLabelText("New task");
    fireEvent.change(title, { target: { value: "Write notes" } });
    const add = screen.getByRole("button", { name: "Add task" });
    fireEvent.click(add);
    expect(add).toBeDisabled();
    fireEvent.change(title, { target: { value: edited } });
    await act(async () => finish(Response.json(status === 200 ? { task: {} } : { error: "Invalid task" }, { status })));
    expect(save).toHaveBeenCalledTimes(1);
    expect(fetch).toHaveBeenCalledWith("/api/tasks", expect.objectContaining({
      method: "POST", body: JSON.stringify({ title: "Write notes", hours: 1 }),
    }));
    expect(screen.getByLabelText("New task")).toHaveValue(expected);
    if (status === 400) expect(screen.getByRole("alert")).toHaveTextContent("Invalid task");
  });

  it("keeps a newer explanation note editable when the previous report succeeds", async () => {
    const { finish } = pendingSave();
    render(<ReportProblem id="example" />);
    fireEvent.click(screen.getByText("Report a problem with this explanation"));
    const note = screen.getByLabelText("What is wrong");
    fireEvent.change(note, { target: { value: "Wrong date" } });
    fireEvent.click(screen.getByRole("button", { name: "Report" }));
    fireEvent.change(note, { target: { value: "Missing example" } });
    await act(async () => finish(Response.json({ flag: { note: "Wrong date" } })));
    expect(screen.getByLabelText("What is wrong")).toHaveValue("Missing example");
    expect(screen.getByRole("button", { name: "Report" })).toBeEnabled();
  });

  it("Week accepts six minutes and enforces the server's hours range", async () => {
    mockApi({ days: [] });
    render(<WeekView />);
    const hours = screen.getByLabelText("Hours");
    for (const value of ["0.04", "200.01"]) {
      fireEvent.change(hours, { target: { value } });
      expect(hours).toBeInvalid();
    }
    for (const value of ["0.05", "200", "0.123", "0.1"]) {
      fireEvent.change(hours, { target: { value } });
      expect(hours).toBeValid();
    }
    const title = "Send status update";
    fireEvent.change(screen.getByLabelText("New task"), { target: { value: title } });
    fireEvent.click(screen.getByRole("button", { name: "Add task" }));
    await waitFor(() => expect(fetch).toHaveBeenCalledWith("/api/tasks", expect.objectContaining({
      method: "POST", body: JSON.stringify({ title, hours: 0.1 }),
    })));
  });

  it.each(["copy-update", "pm-update"])("keeps a cold Today free of a cache note when %s mounts first", async (first) => {
    mockApi(TODAY);
    function Visit({ both }: { both: boolean }) {
      const { log } = useDayLog();
      return <>
        {(both || first === "copy-update") && <PmCopyBar log={log} />}
        {(both || first === "pm-update") && <PmUpdate log={log} />}
      </>;
    }
    const { container, rerender } = render(<Visit both={false} />);
    await waitFor(() => expect(container.querySelector("[data-daylog-fresh=true]")).toBeInTheDocument());
    // The late block mounts after this visit has already populated the tab cache.
    rerender(<Visit both />);
    expect(container.querySelectorAll("[data-daylog-fresh=true]")).toHaveLength(2);
    expect(container.querySelector(".updated, [data-note-space]")).toBeNull();
    expect(vi.mocked(fetch).mock.calls.filter(([url]) => String(url).endsWith("/api/daylog"))).toHaveLength(1);
  });

  it("Today shares one day log between the Copy button and the PM box", async () => {
    mockApi(TODAY);
    const { container } = render(<TodayView />);
    await waitFor(() => expect(container.querySelectorAll("[data-daylog-fresh=true]")).toHaveLength(2));
    expect(vi.mocked(fetch).mock.calls.filter(([url]) => String(url).endsWith("/api/daylog"))).toHaveLength(1);
    expect(container.querySelector("[data-block=pm-update] [data-note-space]")).toBeNull();
  });

  const repair = "Calendar Outlook could not be read. Run `careerbrew connect outlook` in your terminal.";
  const monday = { ...TODAY.plan, weekday: "Mon", workday: true, calendar_connected: true };

  it("Week keeps work hours and the plan when Outlook refuses sign-in", async () => {
    const schedule = [{ start: "2026-10-19T11:00", end: "2026-10-19T12:00", title: "Prepare demo", task: "t1" }];
    mockApi({ days: [{ ...monday, schedule, work_hours: "09:00–17:30", free_minutes: null }], calendar_errors: [repair] });
    render(<WeekView />);
    expect(await screen.findByText(repair)).toBeVisible();
    expect(screen.getByText("Prepare demo")).toBeVisible();
    expect(screen.getByText(/09:00–17:30/)).toBeVisible();
    expect(screen.queryByText(/\d+ meetings?|\bfree\b|Calendar not connected/i)).toBeNull();
  });

  it("Week keeps the readable calendar and bounds free time", async () => {
    const meetings = [{ start: "2026-10-19T10:00", end: "2026-10-19T10:30", title: "Team sync" }];
    mockApi({ days: [{ ...monday, meetings, free_minutes_at_most: true }], calendar_errors: [repair] });
    render(<WeekView />);
    expect(await screen.findByText(repair)).toBeVisible();
    expect(screen.getByText("Team sync")).toBeVisible();
    expect(screen.getByText("1 meeting")).toBeVisible();
    expect(screen.getByText("at most 7h free")).toBeVisible();
  });

  it("Week keeps the existing setup prompt for an unconnected calendar", async () => {
    mockApi({ days: [{ ...monday, calendar_connected: false }] });
    render(<WeekView />);
    expect(await screen.findByText("Calendar not connected")).toBeVisible();
    expect(screen.queryByText(/could not be read|at most|0 meetings/)).toBeNull();
  });

  it("Today and Week show one subscription repair beside the remaining meetings", async () => {
    const note = "item 2, line 2: invalid calendar component at key END. Subscribe again or remove item 2 from day/calendars.yaml.";
    const meetings = [{ start: "2026-10-19T09:30", end: "2026-10-19T09:45", title: "Team standup" }];
    mockApi({ ...TODAY, plan: { ...TODAY.plan, meetings, calendar_errors: [note] } });
    const today = render(<TodayView />);
    expect(await screen.findByText(`Calendar: ${note}`)).toBeVisible();
    expect(screen.getByText("Team standup")).toBeVisible();
    today.unmount();
    mockApi({ days: [{ ...TODAY.plan, weekday: "Mon", workday: true, meetings }], calendar_errors: [note] });
    render(<WeekView />);
    expect(await screen.findByText(`Calendar: ${note}`)).toBeVisible();
    expect(screen.getByText("Team standup")).toBeVisible();
  });

  it("keeps a failed lesson visible with a retry beside the rest of Today", async () => {
    mockApi({ ...TODAY, lesson_error: "Check your study settings and retry." });
    render(<TodayView />);
    const lesson = within(await screen.findByRole("region", { name: "Today's lesson" }));
    expect(lesson.getByRole("alert")).toHaveTextContent("Check your study settings and retry.");
    expect(screen.getByText("Add a task.")).toBeVisible();
    mockApi({ ...TODAY, lesson: { kind: "card", title: "Recovered lesson", why: "Due today" } });
    fireEvent.click(lesson.getByRole("button", { name: "Retry" }));
    expect(await screen.findByText("Recovered lesson")).toBeVisible();
    expect(lesson.queryByRole("alert")).toBeNull();
  });

  it("Today shows the daily lesson only when the server sends one", async () => {
    mockApi(TODAY);
    const off = render(<TodayView />);
    expect(await screen.findByText("Add a task.")).toBeVisible();
    expect(screen.queryByText("Today's lesson")).toBeNull();
    off.unmount();
    mockApi({ ...TODAY, lesson: { kind: "card", title: "What is a token?", why: "This card is due for review." } });
    render(<TodayView />);
    expect(await screen.findByText("What is a token?")).toBeVisible();
    expect(screen.getByRole("link", { name: "Practise now" })).toHaveAttribute("href", "#/practice");
  });

  it("Library points at the published Notion skill", async () => {
    mockApi({ pages: [] });
    render(<LibraryView />);
    expect(await screen.findByText(/careerbrew-notion-import/)).toBeInTheDocument();
  });

  it("Today shows the next step, the plan, and results", async () => {
    mockApi({
      plan: { day: "2026-10-19", meetings: [{ start: "2026-10-19T09:30", end: "2026-10-19T09:45", title: "Team standup" }], free_minutes: 420, focus_minutes: 336, calibration: 1.5, schedule: [{ task: "t001", title: "write design doc", start: "2026-10-19T10:00", end: "2026-10-19T11:30", carry_over: false, reason: "impact 3", project: "checkout" }], unplaced: ["t002"], unplaced_titles: ["migrate billing"], calendar_errors: [] },
      next: { kind: "task", task: "t001", title: "write design doc", text: "Work on t001 now (120 min free).", plain: "Work on it now (120 min free).", reason: "closes promotion gap design" },
      results: [{ id: "a", at: "x", kind: "note", title: "shipped search", source: "evidence" }],
      summary: { note: 1 },
    });
    render(<TodayView />);
    expect(await screen.findByText(/Work on it now/)).toBeInTheDocument();
    // Issue #59: titles and projects, not raw ids; the id stays in a closed details view.
    expect(screen.getByText("checkout")).toBeInTheDocument();
    expect(screen.getByText(/Not today: migrate billing/)).toBeInTheDocument();
    expect(screen.queryByText(/t00\d/)?.closest("details")).toBeTruthy();
    expect(screen.queryByText(/Work on t001/)).toBeNull();
    expect(screen.getByText("Team standup")).toBeInTheDocument();
    expect(screen.getByText(/closes promotion gap design/)).toBeInTheDocument();
    expect(screen.getByText("shipped search")).toBeInTheDocument();
  });

  it("Today lists open asks with their source link, and Mark personal runs `work feed mark`", async () => {
    const ask = { id: "slack:D0DANA:1.2", source: "slack", kind: "dm", at: "2026-10-19T12:15:00Z", title: "DM from dana", url: "https://example.slack.com/archives/D0DANA/p1", waiting_minutes: 45, work_minutes: 0, overdue: false };
    const old = { ...ask, id: "outlook:m1", source: "outlook", title: "Mail from Finance: budget", url: "", waiting_minutes: 5310, work_minutes: 570, overdue: true };
    let asks = [old, ask];
    const posts: { url: string; body: unknown }[] = [];
    vi.stubGlobal("fetch", vi.fn((url: string, init?: RequestInit) => {
      const u = String(url);
      if (init?.method === "POST") {
        posts.push({ url: u, body: JSON.parse(String(init.body)) });
        asks = [old];
        return Promise.resolve(new Response(JSON.stringify({ action: "work.feed.mark", argv: [], exit: 0, output: "marked" })));
      }
      const body = u.includes("/api/feed/asks") ? { asks, total: asks.length, events: 6, overdue_hours: 8 } : u.includes("/api/inbox") ? { inbox: [] } : u.includes("/api/daylog") ? { log: { day: "2026-10-19", tomorrow: "2026-10-20", done: {}, planned: [], blockers: [], questions: [], advice: [] }, markdown: "", pm: { subject: "s", body: "", to: "" }, inbox: [], history: [] } : TODAY;
      return Promise.resolve(new Response(JSON.stringify(body)));
    }));
    render(<TodayView />);
    const region = await screen.findByRole("region", { name: "Open asks (2)" });
    expect(screen.getByRole("link", { name: "DM from dana" })).toHaveAttribute("href", "https://example.slack.com/archives/D0DANA/p1");
    expect(region).toHaveTextContent("Mail from Finance: budget");
    expect(region).toHaveTextContent("over 8 work hours");
    expect(region).toHaveTextContent("waiting 9h 30m in work hours");
    expect(region).not.toHaveTextContent("88h"); // the wall-clock wait (nights, the weekend) is not shown as the wait
    screen.getByRole("button", { name: "Mark personal: DM from dana" }).click();
    expect(await screen.findByRole("region", { name: "Open asks (1)" })).toBeInTheDocument();
    expect(posts).toEqual([{ url: "/api/actions/work.feed.mark", body: { values: { id: "slack:D0DANA:1.2", value: "personal" }, confirm: false } }]);
    expect(screen.getByRole("status")).toHaveTextContent("Marked personal: DM from dana");
    expect(screen.getByRole("button", { name: "Undo" })).toBeInTheDocument();
  });

  it("past the answer's limit, Show names how many it loads, and the hint's terminal command lists the oldest asks (issue #275)", async () => {
    cleanup();
    const ask = (i: number) => ({ id: `acme:${i}`, source: "acme", kind: "dm", at: "2026-10-19T12:15:00Z", title: `Ask ${i}`, url: "", waiting_minutes: 0, work_minutes: 0, overdue: false });
    const asked: string[] = [];
    vi.stubGlobal("fetch", vi.fn((url: string) => {
      const u = String(url);
      if (u.includes("/api/feed/asks")) {
        asked.push(u);
        const n = Number(new URL(u, "http://x").searchParams.get("limit") ?? 50);
        return Promise.resolve(new Response(JSON.stringify({ asks: Array.from({ length: n }, (_, i) => ask(1500 - i)), total: 1500, limit: 1000, events: 1500, overdue_hours: 8 })));
      }
      const body = u.includes("/api/inbox") ? { inbox: [] } : u.includes("/api/daylog") ? EMPTY_LOG : TODAY;
      return Promise.resolve(new Response(JSON.stringify(body)));
    }));
    render(<TodayView />);
    const region = await screen.findByRole("region", { name: "Open asks (1500)" });
    expect(region).toHaveTextContent("Showing 50 of 1500 open asks, newest first.");
    const show = within(region).getByRole("button", { name: "Show 1000" }); // never "Show all 1500": one answer holds 1000
    await waitFor(() => expect(show).toBeEnabled());
    fireEvent.click(show);
    await waitFor(() => expect(region).toHaveTextContent("Showing 1000 of 1500 open asks, newest first."));
    expect(asked).toContain("/api/feed/asks?limit=1000");
    expect(region).toHaveTextContent("The 500 oldest are only in your terminal: careerbrew work feed show --show --open --top 1500");
    expect(within(region).queryByRole("button", { name: /^Show/ })).toBeNull();
  });

  it("Not an ask runs `work feed mark <id> not-ask`, and Undo opens it again (issue #185)", async () => {
    cleanup();
    const ask = { id: "slack:C1:7", source: "slack", kind: "mention", at: "2026-10-19T12:15:00Z", title: "release-bot mentions you", url: "", waiting_minutes: 45, work_minutes: 0, overdue: false };
    let asks = [ask];
    const posts: unknown[] = [];
    vi.stubGlobal("fetch", vi.fn((url: string, init?: RequestInit) => {
      const u = String(url);
      if (init?.method === "POST") {
        const body = JSON.parse(String(init.body));
        posts.push(body.values);
        asks = body.values.value === "ask" ? [ask] : [];
        return Promise.resolve(new Response(JSON.stringify({ action: "work.feed.mark", argv: [], exit: 0, output: "marked" })));
      }
      const body = u.includes("/api/feed/asks") ? { asks, total: asks.length, events: 6, overdue_hours: 8 } : u.includes("/api/inbox") ? { inbox: [] } : u.includes("/api/daylog") ? { log: { day: "2026-10-19", tomorrow: "2026-10-20", done: {}, planned: [], blockers: [], questions: [], advice: [] }, markdown: "", pm: { subject: "s", body: "", to: "" }, inbox: [], history: [] } : TODAY;
      return Promise.resolve(new Response(JSON.stringify(body)));
    }));
    render(<TodayView />);
    (await screen.findByRole("button", { name: "Not an ask: release-bot mentions you" })).click();
    expect(await screen.findByRole("region", { name: "Open asks (0)" })).toBeInTheDocument();
    expect(screen.getByRole("status")).toHaveTextContent("Marked not an ask: release-bot mentions you");
    screen.getByRole("button", { name: "Undo" }).click();
    expect(await screen.findByRole("region", { name: "Open asks (1)" })).toBeInTheDocument();
    expect(posts).toEqual([{ id: "slack:C1:7", value: "not-ask" }, { id: "slack:C1:7", value: "ask" }]);
    cleanup();
  });

  it("keeps the space above the PM box when Active now refreshes", async () => {
    mockApi({ projects: [{ name: "billing", rank: 1, match: [], open_tasks: 2, today: 1 }] });
    const first = render(<ActiveNow />);
    await screen.findByRole("button", { name: "Remove from ranking: billing" });
    first.unmount();
    const second = render(<ActiveNow />);
    expect(second.container.querySelector(".updated")).toBeInTheDocument();
    await waitFor(() => expect(second.container.querySelector("[data-note-space]")).toBeInTheDocument());
  });

  it("Active now lists the ranked projects with their counts; Up, Remove, and Put back run work priority set and remove (issue #198)", async () => {
    let rows = [
      { name: "billing", rank: 1, match: ["BILL-*"], open_tasks: 2, today: 1 },
      { name: "ledger", rank: 2, match: ["ledger"], open_tasks: 0, today: 0 },
    ];
    const posts: { url: string; body: unknown }[] = [];
    vi.stubGlobal("fetch", vi.fn((url: string, init?: RequestInit) => {
      if (init?.method === "POST") {
        const body = JSON.parse(String(init.body)) as { values: { project: string; rank?: number } };
        posts.push({ url: String(url), body });
        const p = rows.find((r) => r.name === body.values.project) ?? { name: body.values.project, rank: 1, match: ["BILL-*"], open_tasks: 2, today: 1 };
        const rest = rows.filter((r) => r.name !== p.name);
        rows = (String(url).endsWith("remove") ? rest : [...rest.slice(0, (body.values.rank ?? 1) - 1), p, ...rest.slice((body.values.rank ?? 1) - 1)]).map((r, i) => ({ ...r, rank: i + 1 }));
        return Promise.resolve(new Response(JSON.stringify({ action: "x", argv: [], exit: 0, output: "saved" })));
      }
      return Promise.resolve(new Response(JSON.stringify({ projects: rows })));
    }));
    const changed = vi.fn();
    render(<ActiveNow onChange={changed} />);
    const region = await screen.findByRole("region", { name: "Active now" });
    expect(region).toHaveTextContent("#1 billing2 open tasks · 1 item today");
    expect(screen.getByRole("button", { name: "Move up: billing" })).toBeDisabled();
    expect(screen.getByRole("button", { name: "Move down: ledger" })).toBeDisabled();
    fireEvent.click(screen.getByRole("button", { name: "Move up: ledger" }));
    await waitFor(() => expect(region).toHaveTextContent("#1 ledger"));
    await waitFor(() => expect(screen.getByRole("button", { name: "Move up: billing" })).toBeEnabled());
    expect(changed).toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: "Remove from ranking: billing" }));
    fireEvent.click(await screen.findByRole("button", { name: "Put back: billing" }));
    await waitFor(() => expect(screen.queryByRole("button", { name: "Put back: billing" })).toBeNull());
    expect(posts).toEqual([
      { url: "/api/actions/work.priority.set", body: { values: { project: "ledger", rank: 1 }, confirm: false } },
      { url: "/api/actions/work.priority.remove", body: { values: { project: "billing" }, confirm: false } },
      { url: "/api/actions/work.priority.set", body: { values: { project: "billing", rank: 2, match: ["BILL-*"] }, confirm: false } },
    ]);
    await waitFor(() => expect(within(region).getAllByRole("listitem").map((li) => li.getAttribute("data-rank"))).toEqual(["1", "2"]));
  });

  it("Active now drops Put back when the ranking changed elsewhere after a Remove (review of #204)", async () => {
    let rows = [
      { name: "billing", rank: 1, match: ["BILL-*"], open_tasks: 2, today: 1 },
      { name: "ledger", rank: 2, match: ["ledger"], open_tasks: 0, today: 0 },
    ];
    vi.stubGlobal("fetch", vi.fn((url: string, init?: RequestInit) => {
      if (init?.method === "POST") {
        rows = rows.filter((r) => r.name !== "billing").map((r, i) => ({ ...r, rank: i + 1 }));
        return Promise.resolve(new Response(JSON.stringify({ action: "x", argv: [], exit: 0, output: "saved" })));
      }
      return Promise.resolve(new Response(JSON.stringify({ projects: rows })));
    }));
    render(<ActiveNow />);
    const region = await screen.findByRole("region", { name: "Active now" });
    await within(region).findByText("billing");
    fireEvent.click(within(region).getByRole("button", { name: "Remove from ranking: billing" }));
    expect(await within(region).findByRole("button", { name: "Put back: billing" })).toBeInTheDocument();
    // The fresh answer after the Remove keeps the offer.
    await waitFor(() => expect(within(region).getAllByRole("listitem")).toHaveLength(1));
    expect(within(region).getByRole("button", { name: "Put back: billing" })).toBeInTheDocument();
    // `careerbrew work priority set other --rank 1` in a terminal, then the server reports new data.
    rows = [{ name: "other", rank: 1, match: ["o-*"], open_tasks: 0, today: 0 }, { ...rows[0], rank: 2 }];
    window.dispatchEvent(new Event(CHANGED_EVENT));
    await waitFor(() => expect(within(region).queryByRole("button", { name: "Put back: billing" })).toBeNull());
  });

  it("Active now keeps Put back when a stale answer from before the Remove lands after it (review of #204)", async () => {
    const before = [
      { name: "billing", rank: 1, match: ["BILL-*"], open_tasks: 2, today: 1 },
      { name: "ledger", rank: 2, match: ["ledger"], open_tasks: 0, today: 0 },
    ];
    let removed = false;
    let stale = 0; // GETs that still answer with the ranking from before the Remove
    vi.stubGlobal("fetch", vi.fn((_url: string, init?: RequestInit) => {
      if (init?.method === "POST") {
        removed = true;
        stale = 1;
        return Promise.resolve(new Response(JSON.stringify({ action: "x", argv: [], exit: 0, output: "saved" })));
      }
      const rows = removed && stale-- <= 0 ? [{ ...before[1], rank: 1 }] : before;
      return Promise.resolve(new Response(JSON.stringify({ projects: rows })));
    }));
    render(<ActiveNow />);
    const region = await screen.findByRole("region", { name: "Active now" });
    await within(region).findByText("billing");
    fireEvent.click(within(region).getByRole("button", { name: "Remove from ranking: billing" }));
    expect(await within(region).findByRole("button", { name: "Put back: billing" })).toBeInTheDocument();
    await new Promise((r) => setTimeout(r, 50));
    expect(within(region).getByRole("button", { name: "Put back: billing" })).toBeInTheDocument();
    window.dispatchEvent(new Event(CHANGED_EVENT)); // the answer with the ranking the Remove left
    await waitFor(() => expect(within(region).getAllByRole("listitem")).toHaveLength(1));
    expect(within(region).getByRole("button", { name: "Put back: billing" })).toBeInTheDocument();
  });

  it("Active now drops Put back when the first answer after a Remove already shows a change made elsewhere (review of #204)", async () => {
    let rows = [
      { name: "billing", rank: 1, match: ["BILL-*"], open_tasks: 2, today: 1 },
      { name: "ledger", rank: 2, match: ["ledger"], open_tasks: 0, today: 0 },
    ];
    vi.stubGlobal("fetch", vi.fn((_url: string, init?: RequestInit) => {
      if (init?.method === "POST") {
        // The Remove, and `work priority set other --rank 1` in a terminal before the reload answers.
        rows = [{ name: "other", rank: 1, match: ["o-*"], open_tasks: 0, today: 0 }, { ...rows[1], rank: 2 }];
        return Promise.resolve(new Response(JSON.stringify({ action: "x", argv: [], exit: 0, output: "saved" })));
      }
      return Promise.resolve(new Response(JSON.stringify({ projects: rows })));
    }));
    render(<ActiveNow />);
    const region = await screen.findByRole("region", { name: "Active now" });
    await within(region).findByText("billing");
    fireEvent.click(within(region).getByRole("button", { name: "Remove from ranking: billing" }));
    await within(region).findByText("other");
    await waitFor(() => expect(within(region).queryByRole("button", { name: "Put back: billing" })).toBeNull());
  });

  it("Today shows Active now's error and Retry when the ranking fails to load, and hides it again once an empty ranking loads (issue #854)", async () => {
    let fail = true;
    vi.stubGlobal("fetch", vi.fn((url: string) => {
      const u = String(url);
      if (u.includes("/api/priority")) {
        return Promise.resolve(fail
          ? new Response(JSON.stringify({ error: "synthetic priority failure" }), { status: 500 })
          : new Response(JSON.stringify({ projects: [] }), { status: 200 }));
      }
      const body = u.includes("/api/inbox") ? { inbox: [] } : u.includes("/api/daylog") ? EMPTY_LOG : u.includes("/api/feed/asks") ? NO_ASKS : TODAY;
      return Promise.resolve(new Response(JSON.stringify(body), { status: 200 }));
    }));
    const { container } = render(<TodayView />);
    const page = within(container);
    const region = await page.findByRole("region", { name: "Active now" });
    expect(await within(region).findByRole("alert")).toHaveTextContent("Could not load your ranked projects: synthetic priority failure. Fix:");
    const retry = within(region).getByRole("button", { name: "Retry" });

    fail = false;
    fireEvent.click(retry);
    await waitFor(() => expect(page.queryByRole("region", { name: "Active now" })).toBeNull());
  });

  // One due card for Practice.
  const oneCard = () => {
    const card = { id: "c1", topic: "arrays", mode: "review", question: "Synthetic question?", answer: "Synthetic answer" };
    const cards = { queue: [card], stats: { total: 1, new: 0, reviewed_today: 0, retention_30d: null, streak_days: 0, new_per_day: 10, suspended: [], by_topic: {} } };
    const fetch = vi.fn<(url: string, init?: RequestInit) => Promise<Response>>((url) => Promise.resolve(new Response(JSON.stringify(String(url).includes("/api/study") ? { reviews_total: 0, weeks: [] } : cards))));
    vi.stubGlobal("fetch", fetch);
    return fetch;
  };

  it("Practice shows the answer on Space while the sidebar link that opened it keeps the focus", async () => {
    oneCard();
    const { container } = render(<><a href="#/practice">Synthetic link</a><PracticeView /></>);
    const page = within(container);
    await page.findByText("Synthetic question?");
    const link = page.getByRole("link", { name: "Synthetic link" });
    expect(fireEvent.keyDown(link, { key: "Enter" })).toBe(true);  // Enter presses the link
    expect(page.queryByText("Synthetic answer")).toBeNull();
    fireEvent.keyDown(link, { key: " " });
    expect(page.getByText("Synthetic answer")).toBeInTheDocument();
    cleanup();  // the next test counts every alert on the page
  });

  it("Practice leaves browser shortcuts and focused controls their keys (issue #3079)", async () => {
    const fetch = oneCard();
    const { container } = render(<PracticeView />);
    const page = within(container);
    const summary = await page.findByText("All numbers");
    for (const key of ["Enter", " "]) expect(fireEvent.keyDown(summary, { key })).toBe(true);
    expect(page.queryByText("Synthetic answer")).toBeNull();
    fireEvent.keyDown(document.body, { key: " " });
    expect(page.getByText("Synthetic answer")).toBeInTheDocument();
    for (const held of [{ metaKey: true }, { ctrlKey: true }, { altKey: true }]) fireEvent.keyDown(document.body, { key: "1", ...held });
    expect(fetch.mock.calls.filter(([, init]) => init?.method === "POST")).toEqual([]);
    cleanup();  // the next test counts every alert on the page
  });

  it("Practice takes a key press from the moment the card is on the page (issue #3288)", async () => {
    clearCache();
    oneCard();
    const { container } = render(<PracticeView />);
    const page = within(container);
    // The observer runs right after the card is on the page, before React runs its later effects.
    const watch = new MutationObserver(() => {
      if (!page.queryByText("Synthetic question?")) return;
      watch.disconnect();
      document.body.dispatchEvent(new KeyboardEvent("keydown", { key: " ", bubbles: true }));
    });
    watch.observe(container, { childList: true, subtree: true });
    expect(await page.findByText("Synthetic answer")).toBeInTheDocument();
    cleanup();
  });

  it("Practice grades and opens nothing until the new queue is there (issue #3101)", async () => {
    clearCache();
    const card = (id: string) => ({ id, topic: "arrays", mode: "review", question: `Question ${id}?`, answer: `Answer ${id}` });
    const cards = (id: string) => ({ queue: [card(id)], stats: { total: 2, new: 0, reviewed_today: 0, retention_30d: null, streak_days: 0, new_per_day: 10, suspended: [], by_topic: {} } });
    let release: (() => void) | undefined;
    let reads = 0;
    const fetch = vi.fn<(url: string, init?: RequestInit) => Promise<Response>>((url, init) => {
      const reply = (body: unknown) => new Response(JSON.stringify(body));
      if (init?.method === "POST") return Promise.resolve(reply({ review: { due: "2026-10-20T09:00:00", leech: false } }));
      if (!String(url).endsWith("/api/cards")) return Promise.resolve(reply({ reviews_total: 0, weeks: [] }));
      if (++reads === 1) return Promise.resolve(reply(cards("one")));
      return new Promise<Response>((resolve) => { release = () => resolve(reply(cards("two"))); });
    });
    vi.stubGlobal("fetch", fetch);
    const posts = () => fetch.mock.calls.filter(([, init]) => init?.method === "POST");
    const { container } = render(<PracticeView />);
    const page = within(container);
    await page.findByText("Question one?");
    fireEvent.keyDown(document.body, { key: " " });
    fireEvent.keyDown(document.body, { key: "3" });
    await waitFor(() => expect(release).toBeDefined()); // the grade is in, the new queue is not
    await act(async () => { await new Promise((r) => setTimeout(r, 20)); });
    fireEvent.keyDown(document.body, { key: " " });
    expect(page.queryByText("Answer one")).toBeNull();
    fireEvent.keyDown(document.body, { key: "3" });
    expect(posts()).toHaveLength(1);
    await act(async () => { release!(); });
    await page.findByText("Question two?");
    fireEvent.keyDown(document.body, { key: " " });
    expect(page.getByText("Answer two")).toBeInTheDocument();
    cleanup();
  });

  it("Practice does not show a graded card again when the view is opened before the new queue is there (issue #3101)", async () => {
    clearCache();
    const card = (id: string) => ({ id, topic: "arrays", mode: "review", question: `Question ${id}?`, answer: `Answer ${id}` });
    const cards = (...ids: string[]) => ({ queue: ids.map(card), stats: { total: 2, new: 0, reviewed_today: 0, retention_30d: null, streak_days: 0, new_per_day: 10, suspended: [], by_topic: {} } });
    const releases: (() => void)[] = [];
    let reads = 0;
    const fetch = vi.fn<(url: string, init?: RequestInit) => Promise<Response>>((url, init) => {
      const reply = (body: unknown) => new Response(JSON.stringify(body));
      if (init?.method === "POST") return Promise.resolve(reply({ review: { due: "2026-10-20T09:00:00", leech: false } }));
      if (!String(url).endsWith("/api/cards")) return Promise.resolve(reply({ reviews_total: 0, weeks: [] }));
      if (++reads === 1) return Promise.resolve(reply(cards("one")));
      return new Promise<Response>((resolve) => { releases.push(() => resolve(reply(cards("two")))); });
    });
    vi.stubGlobal("fetch", fetch);
    const posts = () => fetch.mock.calls.filter(([, init]) => init?.method === "POST");
    const first = render(<PracticeView />);
    await within(first.container).findByText("Question one?");
    fireEvent.keyDown(document.body, { key: " " });
    fireEvent.keyDown(document.body, { key: "3" });
    await waitFor(() => expect(releases).toHaveLength(1));
    first.unmount();
    const { container } = render(<PracticeView />);
    const page = within(container);
    await waitFor(() => expect(releases).toHaveLength(2));
    expect(page.queryByText("Question one?")).toBeNull();
    fireEvent.keyDown(document.body, { key: " " });
    fireEvent.keyDown(document.body, { key: "3" });
    expect(posts()).toHaveLength(1);
    await act(async () => { releases[1](); });
    expect(await page.findByText("Question two?")).toBeInTheDocument();
    cleanup();
    clearCache();
  });

  it("a reopened Practice waits for the pending grade before fetching cards", async () => {
    clearCache();
    let finish!: () => void;
    let reads = 0;
    vi.stubGlobal("fetch", vi.fn((url: string, init?: RequestInit) => {
      const reply = (data: unknown) => new Response(JSON.stringify(data));
      if (init?.method === "POST") return new Promise<Response>((resolve) => {
        finish = () => resolve(reply({ review: { due: "2026-10-20T09:00:00", leech: false } }));
      });
      if (!String(url).endsWith("/api/cards")) return Promise.resolve(reply({ reviews_total: 0, weeks: [] }));
      const question = ++reads === 1 ? "First?" : "Second?";
      return Promise.resolve(reply({ queue: [{ id: question, topic: "arrays", question, answer: "Yes" }], stats: { total: 2, new: 0, reviewed_today: 0, retention_30d: null, streak_days: 0, new_per_day: 10, suspended: [], by_topic: {} } }));
    }));
    const first = render(<PracticeView />);
    await within(first.container).findByText("First?");
    fireEvent.keyDown(document.body, { key: " " });
    fireEvent.keyDown(document.body, { key: "3" });
    await waitFor(() => expect(finish).toBeDefined());
    first.unmount();
    const next = render(<PracticeView />);
    expect(reads).toBe(1);
    await act(async () => finish());
    expect(await within(next.container).findByText("Second?")).toBeInTheDocument();
    clearCache();
  });

  it("Practice reads the cards and the study numbers again with one Retry when both failed", async () => {
    let fail = true;
    const cards = { queue: [], stats: { total: 1, new: 0, reviewed_today: 0, retention_30d: null, streak_days: 0, new_per_day: 10, suspended: [], by_topic: {} } };
    const study = { reviews_total: 0, weeks: [], minutes_per_study_day: null };
    vi.stubGlobal("fetch", vi.fn((url: string) => Promise.resolve(fail
      ? new Response(JSON.stringify({ error: "synthetic read failure" }), { status: 500 })
      : new Response(JSON.stringify(String(url).includes("/api/study") ? study : cards), { status: 200 }))));
    const { container } = render(<PracticeView />);
    const page = within(container);
    await waitFor(() => expect(page.getAllByRole("alert")).toHaveLength(2));
    const [cardsError, studyError] = page.getAllByRole("alert");
    expect(cardsError).toHaveTextContent("Could not load your cards: synthetic read failure");
    expect(studyError).toHaveTextContent("Could not load your study numbers");
    expect(within(studyError).getByRole("button", { name: "Retry" })).toBeEnabled();

    fail = false;
    fireEvent.click(within(cardsError).getByRole("button", { name: "Retry" }));
    expect(await page.findByText("No reviews yet. Answer the card to start your numbers.")).toBeInTheDocument();
    expect(page.queryByRole("alert")).toBeNull();
    cleanup();  // the next test counts every alert on the page
  });

  it("Today says how to start the work feed when it is empty", async () => {
    mockApi(TODAY);
    render(<TodayView />);
    expect(await screen.findByRole("region", { name: "Open asks (0)" })).toHaveTextContent("careerbrew connect slack");
  });

  it("Today says every ask is answered when the feed has events but no open asks", async () => {
    vi.stubGlobal("fetch", vi.fn((url: string) => {
      const u = String(url);
      const body = u.includes("/api/feed/asks") ? { ...NO_ASKS, events: 6 } : u.includes("/api/inbox") ? { inbox: [] } : u.includes("/api/daylog") ? { log: { day: "2026-10-19", tomorrow: "2026-10-20", done: {}, planned: [], blockers: [], questions: [], advice: [] }, markdown: "", pm: { subject: "s", body: "", to: "" }, inbox: [], history: [] } : TODAY;
      return Promise.resolve(new Response(JSON.stringify(body)));
    }));
    render(<TodayView />);
    expect(await screen.findByText("No open asks: you answered everything.")).toBeInTheDocument(); // this file keeps earlier renders mounted
  });

  // Issue #142: each Dashboard block asks for its own data (`/api/focus/<id>`).
  function mockBlocks(blocks: Record<string, unknown>, fail: string[] = []) {
    const calls: string[] = [];
    vi.stubGlobal("fetch", vi.fn((url: string) => {
      const id = String(url).split("/api/focus/")[1] ?? "";
      if (id) calls.push(id);
      if (String(url).includes("/api/daylog")) return Promise.resolve(new Response(JSON.stringify(EMPTY_LOG), { status: 200 }));
      if (fail.includes(id)) return Promise.resolve(new Response(JSON.stringify({ error: "synthetic failure" }), { status: 500 }));
      return Promise.resolve(new Response(JSON.stringify({ id, at: "2026-10-19T10:00", ...(blocks[id] as object ?? {}) }), { status: 200 }));
    }));
    return calls;
  }
  const IDS = ["now", "today", "week", "month", "quarter", "year", "company"];

  it("Dashboard shows every horizon with a why, or its empty state", async () => {
    const calls = mockBlocks(Object.fromEntries(IDS.map((id) => [id, {
      horizon: id === "month" ? { id, label: "This month", items: [], empty: "No task is due within 31 days." } : { id, label: `H ${id}`, items: [{ title: `do ${id}`, why: `because ${id}` }], empty: "" },
      ...(id === "company" ? { ladder: "generic-swe", company_ladder: false } : {}),
    }])));
    render(<DashboardView />);
    expect(await screen.findByText("because quarter")).toBeInTheDocument();
    for (const id of IDS.filter((i) => i !== "month")) expect(await screen.findByText(`do ${id}`)).toBeInTheDocument();
    expect(screen.getByText("No task is due within 31 days.")).toBeInTheDocument();
    expect(screen.getByText(/\(generic\)/)).toBeInTheDocument();
    expect(new Set(calls)).toEqual(new Set([...IDS, "stale", "tomorrow"]));  // one request per block, all at once
  });

  it("Dashboard, Today's next step, and the plan show a task's links and its own why (issue #143)", async () => {
    const ctx = { links: [{ label: "ticket", url: "https://jira.example.com/browse/SHOP-12" }, { label: "javascript:alert(1)", url: "javascript:alert(1)" }], task_why: "asked in https://slack.example.com/archives/C0CHECKOUT" };
    mockBlocks({
      today: { horizon: { id: "today", label: "Today", items: [{ title: "Tell the owner", why: "score 9.9 = ...", ref: "t001", ...ctx }], empty: "" } },
      tomorrow: { tomorrow: { day: "2026-10-20", items: [{ title: "Tell the owner", start: "09:00", end: "09:30", ref: "t001", ...ctx }], empty: "" } },
    });
    const dash = render(<DashboardView />);
    const horizon = await within(dash.container).findByRole("region", { name: "Today" });
    expect(await within(horizon).findByText("score 9.9 = ...")).toBeInTheDocument();  // each block loads on its own (issue #142)
    expect(within(horizon).getByText(/Context:/)).toBeInTheDocument();
    expect(within(horizon).getByRole("link", { name: "ticket" })).toHaveAttribute("rel", "noreferrer noopener");
    expect(within(horizon).getByRole("link", { name: "https://slack.example.com/archives/C0CHECKOUT" })).toHaveAttribute("target", "_blank");
    expect(within(horizon).getAllByRole("link")).toHaveLength(2);  // the javascript: value stays text
    expect(await within(within(dash.container).getByRole("region", { name: "Tomorrow" })).findByRole("link", { name: "ticket" })).toHaveAttribute("target", "_blank");
    dash.unmount();

    mockApi({ ...TODAY,
      plan: { ...TODAY.plan, schedule: [{ task: "t001", title: "Tell the owner", start: "2026-10-19T10:00", end: "2026-10-19T10:30", carry_over: false, reason: "impact 5", ...ctx }] },
      next: { kind: "task", task: "t001", title: "Tell the owner", text: "Work on t001 now.", plain: "Work on it now.", reason: "impact 5", ...ctx },
    });
    const today = render(<TodayView />);
    const next = await within(today.container).findByRole("region", { name: "Next step" });
    expect(within(next).getByRole("link", { name: "ticket" })).toHaveAttribute("href", "https://jira.example.com/browse/SHOP-12");
    const plan = within(today.container).getByRole("region", { name: "Plan for Mon Oct 19" });
    expect(within(plan).getByRole("link", { name: "ticket" })).toHaveAttribute("target", "_blank");
    expect(within(plan).getByText(/Context:/)).toBeInTheDocument();
    today.unmount();
  });

  it("Dashboard shows Getting started for a new user, each step with its link and command, and Hide checklist hides it (issue #147)", async () => {
    const steps = [
      { id: "connect", title: "Connect a work tool", why: "careerbrew reads your work from it", view: "#/setup", command: "careerbrew connect", done: true },
      { id: "watch", title: "Turn on the day watcher", why: "it keeps Today fresh", view: "#/setup", command: "careerbrew day watch on", done: false },
    ];
    const posts: { url: string; body: unknown }[] = [];
    vi.stubGlobal("fetch", vi.fn((url: string, init?: RequestInit) => {
      const u = String(url);
      if (init?.method === "POST") posts.push({ url: u, body: JSON.parse(String(init.body)) });
      const body = u.endsWith("/api/checklist") ? { steps, done: 1, total: 2, hidden: false, show: true } : u.includes("/api/config") ? { settings: [] } : u.includes("/api/daylog") ? EMPTY_LOG : { id: "", at: "2026-10-19T10:00" };
      return Promise.resolve(new Response(JSON.stringify(body), { status: 200 }));
    }));
    const { container } = render(<DashboardView />);
    const first = await within(container).findByRole("region", { name: "Getting started (1 of 2 done)" });
    expect(first).toHaveAttribute("data-block", "first-run");
    expect(within(first).getByRole("link", { name: "Turn on the day watcher" })).toHaveAttribute("href", "#/setup");
    expect(within(first).getByText("careerbrew day watch on")).toBeInTheDocument();
    expect(within(first).queryByText("careerbrew connect")).toBeNull();  // a done step needs no command
    fireEvent.click(within(first).getByRole("button", { name: "Hide checklist" }));
    await waitFor(() => expect(within(container).queryByRole("region", { name: /^Getting started/ })).toBeNull());
    expect(posts).toEqual([{ url: "/api/config", body: { key: "first_run_checklist", value: "false" } }]);
    cleanup();
  });

  it("Dashboard shows Commitments only while a promise is open, overdue marked, with its link and next step (issue #268)", async () => {
    const row = { name: "promise-0000000a", title: "Send the rollout notes", to: "Kim", due: "2026-10-18", overdue: true, made_at: "2026-10-17T08:00:00Z", url: "https://example.com/t/1", parent: "", next: "draft", steps: {}, closed: "" };
    const posts: string[] = [];
    let open = [row];
    vi.stubGlobal("fetch", vi.fn((url: string, init?: RequestInit) => {
      const u = String(url);
      if (init?.method === "POST") {
        posts.push(u);
        open = [];
      }
      const body = u.includes("/api/promises") ? { steps: { draft: "draft the follow-up" }, promises: open } : u.includes("/api/daylog") ? EMPTY_LOG : { id: "", at: "2026-10-19T10:00" };
      return Promise.resolve(new Response(JSON.stringify(body), { status: 200 }));
    }));
    const { container } = render(<DashboardView />);
    const block = await within(container).findByRole("region", { name: "Commitments (1)" });
    expect(block).toHaveAttribute("data-block", "commitments");
    expect(within(block).getByRole("link", { name: "Send the rollout notes" })).toHaveAttribute("href", "https://example.com/t/1");
    expect(within(block).getByText("overdue")).toBeInTheDocument();
    expect(within(block).getByText(/to Kim · due .* · next: draft the follow-up/)).toBeInTheDocument();
    fireEvent.click(within(block).getByRole("button", { name: "Done: Send the rollout notes" }));
    await waitFor(() => expect(within(container).queryByRole("region", { name: /^Commitments/ })).toBeNull());
    expect(posts).toEqual(["/api/promises/promise-0000000a/done"]);
    cleanup();
  });

  it("Dashboard counts the age of an ask in calendar days over a clock change (issue #3145)", async () => {
    vi.stubEnv("TZ", "America/Toronto");
    vi.useFakeTimers({ toFake: ["Date"] });
    vi.setSystemTime(new Date("2026-11-01T23:30:00-05:00"));  // 24.5 hours after local midnight
    const row = { name: "promise-0000000c", title: "Can you check the draft?", to: "Kim", due: "", overdue: false, made_at: "2026-11-01T12:00:00-05:00", url: "https://example.com/t/3", parent: "", next: "research", steps: {}, closed: "", ask: true };
    vi.stubGlobal("fetch", vi.fn((url: string) => {
      const u = String(url);
      const body = u.includes("/api/promises") ? { steps: {}, promises: [row] } : u.includes("/api/daylog") ? EMPTY_LOG : { id: "", at: "2026-11-01T23:30" };
      return Promise.resolve(new Response(JSON.stringify(body), { status: 200 }));
    }));
    const { container } = render(<DashboardView />);
    const block = await within(container).findByRole("region", { name: "Commitments (1)" });
    expect(within(block).getByText(/asked Kim · sent today · waiting for an answer/)).toBeInTheDocument();
    cleanup();
    vi.useRealTimers();
    vi.unstubAllEnvs();
  });

  it("Dashboard shows a sent ask with its age and closes it as answered (issue #119)", async () => {
    const row = { name: "promise-0000000b", title: "Can you review the plan?", to: "Kim", due: "", overdue: false, made_at: "2026-10-17T12:00:00Z", url: "https://example.com/t/2", parent: "", next: "research", steps: {}, closed: "", ask: true };
    const posts: string[] = [];
    let open = [row];
    vi.stubGlobal("fetch", vi.fn((url: string, init?: RequestInit) => {
      const u = String(url);
      if (init?.method === "POST") {
        posts.push(u);
        open = [];
      }
      const body = u.includes("/api/promises") ? { steps: {}, promises: open } : u.includes("/api/daylog") ? EMPTY_LOG : { id: "", at: "2026-10-19T10:00" };
      return Promise.resolve(new Response(JSON.stringify(body), { status: 200 }));
    }));
    const { container } = render(<DashboardView />);
    const block = await within(container).findByRole("region", { name: "Commitments (1)" });
    expect(within(block).getByText(/asked Kim · sent \d+ days ago · waiting for an answer/)).toBeInTheDocument();
    fireEvent.click(within(block).getByRole("button", { name: "Answered: Can you review the plan?" }));
    await waitFor(() => expect(within(container).queryByRole("region", { name: /^Commitments/ })).toBeNull());
    expect(posts).toEqual(["/api/promises/promise-0000000b/done"]);
    cleanup();
  });

  it("Dashboard lists stale project sources first", async () => {
    mockBlocks({ stale: { stale: [{ project: "billing", kind: "tracker", ref: "PROJ-1", age_days: 8, limit: 7 }] } });
    render(<DashboardView />);
    expect(await screen.findByRole("region", { name: "Stale project sources" })).toHaveTextContent("PROJ-1");
    expect(screen.getByText(/careerbrew work project check billing PROJ-1/)).toBeInTheDocument();
  });

  it("Dashboard: each block says what it loads, and a failed block shows its error and Retry while the others show", async () => {
    let release = () => {};
    const gate = new Promise<void>((r) => (release = r));
    vi.stubGlobal("fetch", vi.fn(async (url: string) => {
      const id = String(url).split("/api/focus/")[1] ?? "";
      await gate;
      if (String(url).includes("/api/daylog")) return new Response(JSON.stringify(EMPTY_LOG), { status: 200 });
      if (id === "week") return new Response(JSON.stringify({ error: "synthetic failure" }), { status: 500 });
      return new Response(JSON.stringify({ id, at: "2026-10-19T10:00", horizon: { id, label: id, items: [{ title: `do ${id}`, why: "w" }], empty: "" } }), { status: 200 });
    }));
    const { container } = render(<DashboardView />);
    const page = within(container);
    expect(page.getByText("Loading right now…")).toBeVisible();
    expect(page.getByText("Loading this week…")).toBeVisible();
    release();
    expect(await page.findByText("do quarter")).toBeInTheDocument();
    const week = page.getByRole("region", { name: "This week" });
    expect(await within(week).findByRole("alert")).toHaveTextContent("Could not load this week: synthetic failure. Fix:");
    expect(within(week).getByRole("button", { name: "Retry" })).toBeInTheDocument();
    expect(page.getByText("do now")).toBeInTheDocument();  // the other blocks are on the page
    cleanup();  // the next test counts every alert on the page
  });

  it.each([
    { view: <AgentActivity />, message: "Cannot read agent activity. Check file access and retry." },
    { view: <NotificationsView />, message: "Cannot read notifications. Check file access and retry." },
    { view: <SetupView />, message: "The setup view cannot be built. Inspect work/sources.yaml, work/connectors.yaml, settings.yaml and the installed plugins with careerbrew data show. Check access or repair the file, then retry." },
  ])("keeps the specific repair without a diagnostic path: $message", async ({ view, message }) => {
    vi.stubGlobal("fetch", vi.fn(async (url: string) => String(url).includes("/api/overview")
      ? Response.json({ watcher: { state: "off", running: false, reloads: 0 } })
      : Response.json({ error: message }, { status: 500 })));
    render(view);
    // Setup reads two answers, so each of its two boxes keeps the repair.
    for (const alert of await screen.findAllByRole("alert")) {
      expect(alert).toHaveTextContent(message);
      expect(alert).not.toHaveTextContent("scripts/doctor.sh");
      expect(within(alert).getByRole("button", { name: "Retry" })).toBeVisible();
    }
  });

  it("Setup lists the steps for a connector that is not ready", async () => {
    vi.stubGlobal("fetch", vi.fn((url: string) => Promise.resolve(new Response(JSON.stringify(url.includes("/api/setup")
      ? { role: "corporate", plugins: [], policy: {}, connectors: [{ kind: "jira", origin: "plugin:acme", secret: "keychain", secret_ok: false, missing: ["email"], ready: false, steps: ["Create a token at https://id.atlassian.com/x", "Run in your terminal: careerbrew connect jira --base-url <base_url> --email <email>"] }] }
      : { role: "corporate", plugins: [], watcher: { state: "off", running: false, reloads: 0, today: {} } }), { status: 200 }))));
    render(<SetupView />);
    expect(await screen.findByText("needs setup")).toBeInTheDocument();
    expect(screen.getByText(/careerbrew connect jira --base-url/)).toBeInTheDocument();
  });

  it("Review shows statuses with direction-aware thresholds", async () => {
    mockApi({ metrics: [{ metric: "estimate_ratio", value: 3, status: "PIVOT", success: 1.3, pivot: 2, question: "q", action: "Split tasks", higher_is_better: false }] });
    render(<ReviewView />);
    expect(await screen.findByText("PIVOT")).toBeInTheDocument();
    expect(screen.getByText(/keep ≤ 1.3 · pivot > 2/)).toBeInTheDocument();
  });

  const mockHandovers = (server: string, incomplete = false) => {
    const paths: string[] = [];
    vi.stubGlobal("fetch", vi.fn((url: string) => {
      paths.push(String(url));
      const body = String(url).includes("/api/handovers")
        ? incomplete ? { ...NO_HANDOVERS, incomplete } : { calls: 40, handed: 3, share: 92.5, commands: [{ command: "day plan", count: 2 }, { command: "work collect", count: 1 }] }
        : String(url).includes("/api/ping") ? { ok: true } : { metrics: [] };
      return Promise.resolve(new Response(JSON.stringify(body), { headers: { Server: server } }));
    }));
    return paths;
  };

  it("Review warns when unreadable days make a zero count incomplete", async () => {
    mockHandovers("native", true);
    render(<ReviewView />);
    expect(await screen.findByRole("alert")).toHaveTextContent("Check access to the daily logs");
    expect(screen.queryByText(/No hand-over/)).toBeNull();
  });

  it("Review lists the commands that still needed Python (issue #1682)", async () => {
    mockHandovers("native");
    render(<ReviewView />);
    const row = (await screen.findByText("day plan")).closest("tr")!;
    expect(within(row).getByText("2")).toBeInTheDocument();
    expect(screen.getByText("work collect")).toBeInTheDocument();
    expect(screen.getByText("of 40 calls stayed native")).toBeInTheDocument();
  });

  it("Review asks a Python server for no hand-over count (issue #1682)", async () => {
    const paths = mockHandovers("BaseHTTP/0.6 Python/3.12.16");
    render(<ReviewView />);
    expect(await screen.findByText("Outcome metrics")).toBeInTheDocument();
    await waitFor(() => expect(paths.some((path) => path.includes("/api/ping"))).toBe(true));
    await new Promise((done) => setTimeout(done, 20));
    expect(paths.some((path) => path.includes("/api/handovers"))).toBe(false);
    expect(screen.queryByText("Hand-overs to Python")).toBeNull();
  });

  it("Review lists the metrics that need action first", async () => {
    const m = (metric: string, status: string) => ({ metric, value: 1, status, success: 1, pivot: 0, question: "q", action: "", higher_is_better: true });
    mockApi({ metrics: [m("kept", "KEEP"), m("empty", "no-data"), m("broken", "PIVOT"), m("slipping", "WATCH")] });
    const { container } = render(<ReviewView />);
    await screen.findByText("broken");
    const order = [...container.querySelectorAll("tbody tr td:nth-child(2) strong")].map((c) => c.textContent);
    expect(order).toEqual(["broken", "slipping", "kept", "empty"]);
    expect(screen.getByText(/of 4 metrics in KEEP/)).toBeInTheDocument();
  });

  it("DataTable names each cell's column, so a row stacked on a narrow screen still says what each value is (issue #67)", () => {
    const table = (companies: string[]) => (
      <DataTable>
        <thead><tr><th>Company</th><th className="num">Want</th><th></th></tr></thead>
        <tbody>{companies.map((c) => <tr key={c}><td>{c}</td><td className="num">5</td><td><button type="button">Choose</button></td></tr>)}</tbody>
      </DataTable>
    );
    const { container, rerender } = render(table(["Northwind"]));
    expect(screen.getByText("Northwind")).toHaveAttribute("data-label", "Company");
    rerender(table(["Northwind", "Contoso"]));  // rows added later get their labels too
    expect(screen.getByText("Contoso")).toHaveAttribute("data-label", "Company");
    expect([...container.querySelectorAll("tbody td")].map((td) => td.getAttribute("data-label"))).toEqual(["Company", "Want", "", "Company", "Want", ""]);
    expect(container.querySelector(".table-wrap > table")).not.toBeNull();
  });

  it("Work lists projects as a tree with group, title, parent, and links (issue #69)", async () => {
    const row = (name: string, depth: number, extra: object) => ({ name, title: "", group: "", parent: "", links: [], children: 0, depth, sources: 1, stale: 0, ...extra });
    mockApi({ promo: { competencies: [] }, gaps: [], tasks: [], evidence: [], projects: [
      row("payments", 0, { title: "Payments platform", group: "q4-cutline", children: 1 }),
      row("billing", 1, { title: "Billing revamp", group: "q4-cutline", parent: "payments", links: ["ledger"], stale: 2, sources: 2 }),
    ] });
    render(<WorkView />);
    const section = await screen.findByRole("region", { name: "Projects" });
    const items = [...section.querySelectorAll("li")];
    expect(items.map((li) => li.getAttribute("data-depth"))).toEqual(["0", "1"]);
    expect(items[1]).toHaveTextContent("billing · Billing revamp");
    expect(items[1]).toHaveTextContent("part of payments · linked to ledger");
    expect(items[1]).toHaveTextContent("2 sources · 2 stale");
    expect(screen.getByRole("link", { name: "Import a sheet" })).toHaveAttribute("href", "#/actions/work.project.import");
  });

  it("Work puts focus projects first and folds background ones into one line (issue #20)", async () => {
    cleanup();
    const row = (name: string, extra: object) => ({ name, title: "", group: "", parent: "", links: [], children: 0, depth: 0, sources: 1, stale: 0, ...extra });
    mockApi({ promo: { competencies: [] }, gaps: [], tasks: [], evidence: [], watched: [], projects: [
      row("alpha", {}),
      row("beta", { focus: "background" }),
      row("gamma", { focus: "focus" }),
    ] });
    render(<WorkView />);
    const section = await screen.findByRole("region", { name: "Projects" });
    await within(section).findByText("Background (1): beta");
    const items = [...section.querySelectorAll("li")];
    expect(items.map((li) => li.querySelector("strong")?.textContent)).toEqual(["gamma", "alpha"]);
  });

  it("Work shows one section per watched project: stale sources first, last check, and the latest change (issue #172)", async () => {
    cleanup();  // the tree test's Work view is still on the page
    vi.setSystemTime(new Date("2026-10-23T12:00:00Z"));
    const src = (ref: string, extra: object) => ({ kind: "doc", ref, checked_at: null, stale: false, reference: false, reader: "careerbrew", ...extra });
    const watched = [
      { name: "billing", title: "Billing revamp", group: "q4", parent: "", archived: false, stale_after_days: 7, stale: 1, last_checked_at: "2026-10-21T09:00:00+00:00", latest_update: { at: "2026-10-22T09:00:00+00:00", kind: "team", text: "new tech lead" },
        sources: [src("doc-1", { checked_at: "2026-10-21T09:00:00+00:00", status: "spec signed off" }), src("#billing", { kind: "chat", stale: true }), ...["a", "b", "c", "d"].map((r) => src(r, {}))] },
      { name: "ledger", group: "", parent: "", archived: false, stale_after_days: 7, stale: 0, last_checked_at: null, latest_update: null, sources: [] },
    ];
    mockApi({ promo: { competencies: [] }, gaps: [], tasks: [], evidence: [], projects: [], watched });
    render(<WorkView />);
    const billing = await screen.findByRole("region", { name: "billing" });  // the view's cache may show an earlier answer first
    const block = screen.getByRole("region", { name: "Watch list" });
    expect(within(billing).getByRole("heading", { level: 3 })).toHaveTextContent("billing · Billing revamp");
    expect(billing).toHaveTextContent("6 sources · 1 stale · last checked Wed Oct 21");
    expect(billing).toHaveTextContent("Latest change (team, Thu Oct 22): new tech lead");
    expect(billing.querySelector("li")).toHaveTextContent("#billing");  // the stale source comes first
    expect(billing).toHaveTextContent("spec signed off");
    expect(within(billing).getByText("Show 1 more source")).toBeInTheDocument();
    const ledger = within(block).getByRole("region", { name: "ledger" });
    expect(ledger).toHaveTextContent("last checked never");
    expect(ledger).toHaveTextContent("No change noted yet.");
    expect(ledger).toHaveTextContent("No sources yet.");
    expect(block).toHaveTextContent("Note a change: careerbrew work project update <name>");  // once per block, not per project
    cleanup();  // the next tests look for one Work view
  });

  it("Work shows a prep project's readiness gates, the open ones with the command that closes them (issue #276)", async () => {
    cleanup();
    vi.setSystemTime(new Date("2026-11-02T12:00:00Z"));
    const gate = (g: string, done: boolean, note = "") => ({ gate: g, text: `${g} text`, done, at: done ? "2026-11-02T09:00:00+00:00" : null, note, fix: done ? "" : `careerbrew work project gate demo ${g}` });
    const prep = { event_on: "2026-11-03", done: 2, total: 4, ready: false, quizzes: 1, quiz: { at: "2026-11-02T09:00:00+00:00", asked: 4, missed: 1, score: 0.75 },
      gates: [gate("tool", true), gate("links", true, "2 of 2 read"), gate("questions", false), gate("quiz", false, "last: 3 of 4, 1 miss(es)")] };
    const watched = [{ name: "demo", group: "", parent: "", archived: false, stale_after_days: 7, stale: 0, last_checked_at: null, latest_update: null, sources: [], prep }];
    mockApi({ promo: { competencies: [] }, gaps: [], tasks: [], evidence: [], projects: [], watched });
    render(<WorkView />);
    const demo = await screen.findByRole("region", { name: "demo" });
    expect(demo).toHaveTextContent("Not ready: 2 of 4 gates pass · event Tue Nov 3");
    const rows = within(within(demo).getByRole("list", { name: "Readiness gates" })).getAllByRole("listitem");
    expect(rows.map((r) => r.textContent?.includes("open"))).toEqual([false, false, true, true]);
    expect(rows[3]).toHaveTextContent("last: 3 of 4, 1 miss(es)");
    expect(rows[2]).toHaveTextContent("careerbrew work project gate demo questions");
    expect(rows[0]).not.toHaveTextContent("careerbrew work project");  // a passed gate needs no command
    cleanup();
  });

  it("Work names the agent's list command when no project is watched (issue #172)", async () => {
    mockApi({ promo: { competencies: [] }, gaps: [], tasks: [], evidence: [], projects: [], watched: [] });
    render(<WorkView />);
    expect(await screen.findByText(/careerbrew work project list --active --json/)).toBeInTheDocument();
    cleanup();
  });

  it("Work says how to add or import projects when there are none", async () => {
    mockApi({ promo: { competencies: [] }, gaps: [], tasks: [], evidence: [], projects: [] });
    render(<WorkView />);
    expect(await screen.findByText(/careerbrew work project import/)).toBeInTheDocument();
  });

  it.each(["unknown ladder demo; have ['engineering']", "level demo not in ['staff']", ""])("Work preserves valid promotion choices and avoids false gaps: %s", async (error) => {
    mockApi({ promo: { competencies: [], error }, gaps: [], tasks: [], evidence: [], projects: [] });
    render(<WorkView />);
    if (error) {
      const repair = await screen.findByText(/Check your promotion ladder and target level/);
      expect(repair).toHaveTextContent(error);
      expect(screen.queryByText(/No gaps/)).toBeNull();
      expect(screen.getByText(/Gaps are unavailable/)).toBeVisible();
    } else {
      expect(await screen.findByText("No gaps.")).toBeVisible();
    }
  });

  it("Job hunt reloads saved choices when the strategy page write fails", async () => {
    const row = { company: "Example", title: "Engineer", posting_id: "1", want: 80, ev: 1 };
    const warning = "Choice saved. The strategy page could not be written. Check write access and run `careerbrew jobs strategy`.";
    let saved = false;
    vi.stubGlobal("fetch", vi.fn(async (url: string) => {
      if (String(url).endsWith("/api/jobs/choose")) {
        saved = true;
        return Response.json({ chosen: { "1": "dream" }, warning });
      }
      const tiers = { dream: saved ? [row] : [], target: [], practice: [] };
      return Response.json({ strategy: { tiers, suggested: { dream: saved ? [] : [row] } }, board: [] });
    }));
    render(<JobsView />);
    fireEvent.click(await screen.findByRole("button", { name: "Choose Example as dream" }));
    expect(await screen.findByRole("button", { name: "Remove" })).toBeVisible();
    expect(screen.getByRole("alert")).toHaveTextContent("Choice saved");
    expect(screen.getByRole("alert")).toHaveTextContent("careerbrew jobs strategy");
  });

  it("Job hunt shows each career-ops suggestion's 1-5 score, not the strategy's Want (score x 20)", async () => {
    const row = (company: string, title: string, want: number, id: string) => ({ company, title, want, p_offer: 0.1, ev: 1, url: "", posting_id: id });
    mockApi({ strategy: { phase: "learn", steps: [], tiers: { dream: [], target: [], practice: [] }, suggested: { dream: [row("Northwind", "Staff Software Engineer, Platform", 96, "1")], target: [], practice: [row("Contoso", "Senior Backend Engineer", 82, "3")] } }, board: [] });
    render(<JobsView />);
    const suggestions = await screen.findByRole("region", { name: "Suggestions: you choose" });
    expect(within(suggestions).getByText("Northwind").closest("tr")!).toHaveTextContent("4.8/5");
    expect(within(suggestions).getByText("Contoso").closest("tr")!).toHaveTextContent("4.1/5");
    expect(screen.queryByRole("region", { name: /Postings that pass your criteria/ })).toBeNull();
  });

  it.each([true, false])("Library distinguishes a missing file (%s) from an empty page", async (missing) => {
    const page = { id: "p1", title: "Notes", section: "Notes", markdown: "" };
    vi.stubGlobal("fetch", vi.fn(async (url: string) => {
      if (String(url).endsWith("/api/library")) return Response.json({ pages: [page] });
      return missing ? Response.json({ error: "The saved page is missing. Run `careerbrew import notion` and retry." }, { status: 404 }) : Response.json(page);
    }));
    render(<LibraryView pageId="p1" />);
    if (missing) {
      const alert = await screen.findByRole("alert");
      expect(alert).toHaveTextContent("careerbrew import notion");
      expect(alert).not.toHaveTextContent("it no longer exists");
      expect(alert).not.toHaveTextContent("(empty page)");
      expect(screen.queryByText("(empty page)")).toBeNull();
    } else {
      expect(await screen.findByText("(empty page)")).toBeVisible();
    }
  });

  it("Library writes a study topic that is an acronym in capitals (US-75 visual review)", async () => {
    mockApi({ pages: [{ id: "k1", title: "What is AutoML?", section: "knowledge:ai", file: "k1" }, { id: "k2", title: "What is a B-tree?", section: "knowledge:computer science", file: "k2" }, { id: "k3", title: "What is a token?", section: "knowledge:ai engineering", file: "k3" }] });
    render(<LibraryView />);
    expect(await screen.findByRole("heading", { name: "Interview knowledge · AI 1" })).toBeInTheDocument();
    expect(screen.getByRole("heading", { name: "Interview knowledge · Computer science 1" })).toBeInTheDocument();
    expect(screen.getByRole("heading", { name: "Interview knowledge · AI engineering 1" })).toBeInTheDocument();
  });

  it("keeps each date in a plan row's reason whole, so a narrow day column never splits it (US-75 visual review)", () => {
    vi.setSystemTime(new Date("2026-10-23T12:00:00Z"));  // the year decides "Wed Oct 21" or "Wed Oct 21, 2026"
    const { container } = render(<p>{keepDates("due 2026-10-21; impact 5")}</p>);
    expect(container.querySelector(".nowrap")).toHaveTextContent(/^Wed Oct 21$/);  // a friendly day, kept whole (US-76)
    expect(container).toHaveTextContent("due Wed Oct 21; impact 5");
    expect(keepDates("impact 3")).toBe("impact 3");
  });

  it("says a day once and keeps another year's (US-76: no ISO date in the UI)", () => {
    vi.setSystemTime(new Date("2026-10-23T12:00:00Z"));  // the year decides "Wed Oct 21" or "Wed Oct 21, 2026"
    const { container } = render(<p>{keepDates("planned for Tue 2026-10-20, then by 2099-01-17; at 2026-10-19T09:00")}</p>);
    expect(container).toHaveTextContent("planned for Tue Oct 20, then by Sat Jan 17, 2099; at 2026-10-19T09:00");
  });

  it("keeps a title's time range whole, so a phone never splits (09:00– from 09:30) (US-76 visual review)", () => {
    const { container } = render(<p>{keepDates("Fix the flaky checkout test (09:00–09:30)")}</p>);
    expect(container.querySelector(".nowrap")).toHaveTextContent(/^\(09:00–09:30\)$/);
    expect(container).toHaveTextContent("Fix the flaky checkout test (09:00–09:30)");
  });

  it("Week says a task is too big for one day instead of no room (US-75 visual review)", async () => {
    const day = (d: string, extra = {}) => ({ day: d, weekday: "Mon", workday: true, meetings: [], schedule: [], free_minutes: 495, unplaced: [], calendar_connected: true, ...extra });
    mockApi({ days: [day("2026-10-19"), day("2026-10-20", { unplaced: ["t005"], unplaced_titles: ["Review the rollout"], too_big: [{ task: "t004", title: "Plan the Q1 platform roadmap", minutes: 720 }], day_focus_minutes: 396 })] });
    render(<WeekView />);
    expect(await screen.findByText(/Too big for one day: Plan the Q1 platform roadmap \(12h\)/)).toBeInTheDocument();
    expect(screen.getByText(/at most 6h 36m of focus time/)).toBeInTheDocument();
    expect(screen.getByText(/split it into tasks of a day or less/i)).toBeInTheDocument();
    expect(screen.getByText("No room in these 2 days for: Review the rollout")).toBeInTheDocument();
  });

  it("shows a clear message when a view is blocked on this machine", async () => {
    mockApi({ error: "job-hunt views are personal-only; this is a corporate machine" }, 403);
    render(<TodayView />);
    const alerts = await screen.findAllByRole("alert");  // Today and its daily-log panel both say why
    expect(alerts.every((a) => a.textContent?.includes("not available here"))).toBe(true);
  });
});


it("an unsourced interview loop names the published browser research skill", async () => {
  mockApi({ company: "Synthetic", known: false, loop: [], values: [], source_list: {} });
  render(<InterviewsView company="Synthetic" />);
  expect(await screen.findByText(/Add one with the careerbrew-company-research skill/)).toBeVisible();
});

it("a partly sourced interview loop says it is partial (issue #780)", async () => {
  mockApi({ company: "Examplecorp", known: true, loop: [], uncovered: ["coding-onsite"], values: [], company_tips: [], source_list: {} });
  render(<InterviewsView company="Examplecorp" />);
  expect(await screen.findByText(/^Partial loop: the sources do not cover every round/)).toBeVisible();
});

function failPanel(path: string, answers: Record<string, unknown>) {
  clearCache();
  vi.stubGlobal("fetch", vi.fn(async (url: string) =>
    url === path ? new Response("{}", { status: 500 }) : new Response(JSON.stringify(answers[url] ?? {}))));
}

it("keeps ranking controls and agent activity when Work fails (#3276)", async () => {
  failPanel("/api/work", { "/api/priority": { projects: [{ name: "Sample", rank: 1, today: 0, open_tasks: 1 }] }, "/api/agents": { groups: [] } });
  render(<WorkView />);
  expect(await screen.findByRole("alert")).toHaveTextContent("your work");
  expect(await screen.findByRole("button", { name: "Remove from ranking: Sample" })).toBeEnabled();
  expect(await screen.findByText(/No agent has reported yet/)).toBeVisible();
});

it("keeps Work refresh notices outside the card grid (#3276)", async () => {
  mockApi({ promo: { competencies: [] }, gaps: [], tasks: [], evidence: [] });
  const first = render(<WorkView />);
  await screen.findByText("Tasks by priority");
  first.unmount();
  vi.stubGlobal("fetch", vi.fn(async (url: string) =>
    url === "/api/work" ? new Response("{}", { status: 500 }) : new Response("{}")));
  render(<WorkView />);
  const error = await screen.findByRole("alert");
  expect(error).toHaveTextContent("your work");
  expect(error.closest(".grid")).toBeNull();
  expect(screen.getByText(/Updated .*not refreshed/).closest(".grid")).toBeNull();
  expect(screen.getByText("Tasks by priority").closest(".grid")).toBeInTheDocument();
});

it("shows study progress without inventing card counts when cards fail (#3276)", async () => {
  failPanel("/api/cards", { "/api/study": { reviews_total: 4, reviews_week: 3, due_now: 2, weeks: [] } });
  render(<PracticeView />);
  expect(await screen.findByRole("alert")).toHaveTextContent("your cards");
  expect(await screen.findByText("Reviews this week")).toBeVisible();
  expect(screen.queryByText(/No cards yet/)).toBeNull();
});

it("keeps settings when connectors fail (#3276)", async () => {
  failPanel("/api/setup", { "/api/overview": { watcher: { state: "off" } }, "/api/config": { settings: [] } });
  render(<SetupView />);
  expect(await screen.findByRole("alert")).toHaveTextContent("machine's setup");
  expect(await screen.findByText(/defaults unless you change them/)).toBeVisible();
});

it("keeps voice practice when companies fail (#3276)", async () => {
  failPanel("/api/interviews", { "/api/drill": { item: { id: "sample", prompt: "Why?" }, criteria: [], stt: false } });
  render(<InterviewsView />);
  expect(await screen.findByRole("alert")).toHaveTextContent("companies");
  expect(await screen.findByLabelText("Typed answer")).toBeEnabled();
});

it.each([0, 409, 500, 502])("checks the queue before grading again after an uncertain reply %i (#3288)", async (status) => {
  const card = { id: "lost", question: "Original?", answer: "Yes", topic: "arrays" };
  const cards = { queue: [card], stats: { total: 1, suspended: [], by_topic: {}, retention_30d: null } };
  let reads = 0;
  let posts = 0;
  let queueOnly = false;
  let finish!: () => void;
  vi.stubGlobal("fetch", vi.fn(async (url: string, init?: RequestInit) => {
    if (init?.method === "POST") {
      posts++;
      queueOnly = JSON.parse(String(init.body)).queue_only;
      if (status) return Response.json({ error: "synthetic detail" }, { status });
      throw new TypeError("lost reply");
    }
    if (url !== "/api/cards") return Response.json({ reviews_total: 0, weeks: [] });
    if (++reads === 1) return Response.json(cards);
    return new Promise<Response>((resolve) => { finish = () => resolve(Response.json({ ...cards, queue: [] })); });
  }));
  render(<PracticeView />);
  fireEvent.click(await screen.findByRole("button", { name: /Show answer/ }));
  fireEvent.click(screen.getByRole("button", { name: /Good/ }));
  expect(await screen.findByRole("alert")).toHaveTextContent(/could not confirm.*Original\?/i);
  expect(screen.getByRole("button", { name: /Good/ })).toBeDisabled();
  expect(queueOnly).toBe(true);
  fireEvent.keyDown(document.body, { key: " " });
  fireEvent.keyDown(document.body, { key: "3" });
  expect(posts).toBe(1);
  await waitFor(() => expect(reads).toBe(2));
  await act(async () => finish());
  expect(await screen.findByText("All done for now")).toBeVisible();
  const message = status === 409
    ? /Your grade for “Original\?” was not saved\./
    : "The card “Original?” is no longer in the queue, so your grade may not be saved.";
  expect(screen.getByText(message)).toBeVisible();
  expect(screen.queryByRole("alert")).toBeNull();
  expect(screen.queryByText("Original?")).toBeNull();
  expect(posts).toBe(1);
});

it.each([false, true])("keeps both the reordered failure and the next grade result, leech %s (#3288)", async (leech) => {
  const card = { id: "saved", question: "First card?", answer: "Yes", topic: "arrays" };
  const next = { ...card, id: "other", question: "Other card?" };
  let queue = [card, next];
  vi.stubGlobal("fetch", vi.fn(async (url: string, init?: RequestInit) => {
    if (init?.method === "POST") {
      if (url.includes("/saved/")) return Response.json({ error: "synthetic failure" }, { status: 500 });
      queue = [card];
      return Response.json({ review: { leech, due: "2026-10-20T09:00:00" } });
    }
    if (url !== "/api/cards") return Response.json({ reviews_total: 0, weeks: [] });
    return Response.json({ queue, stats: { total: 2, suspended: [], by_topic: {}, retention_30d: null } });
  }));
  const first = render(<PracticeView />);
  fireEvent.click(await screen.findByRole("button", { name: /Show answer/ }));
  fireEvent.click(screen.getByRole("button", { name: /Good/ }));
  await screen.findByText(/synthetic failure/);
  first.unmount();
  queue = [next, card];
  render(<PracticeView />);
  await screen.findByText("Other card?");
  expect(screen.getByRole("alert")).toHaveTextContent(/First card\?.*synthetic failure/);
  fireEvent.click(screen.getByRole("button", { name: /Show answer/ }));
  fireEvent.click(screen.getByRole("button", { name: /Good/ }));
  expect(await screen.findByText(leech ? /That card is a leech/ : /Next review/)).toBeVisible();
  expect(screen.getByRole("alert")).toHaveTextContent(/First card\?.*synthetic failure/);
});

it("starts the next card's timer after resolving an uncertain grade (#3288)", async () => {
  const clock = vi.spyOn(Date, "now").mockReturnValue(10_000);
  const seconds: number[] = [];
  try {
    vi.stubGlobal("fetch", vi.fn(async (url: string, init?: RequestInit) => {
      if (init?.method === "POST") {
        seconds.push(JSON.parse(String(init.body)).seconds);
        if (seconds.length === 1) return Response.json({ error: "already scheduled" }, { status: 409 });
        return Response.json({ review: { leech: false, due: "2026-10-20T09:00:00" } });
      }
      if (url !== "/api/cards") return Response.json({ reviews_total: 0, weeks: [] });
      const id = seconds.length ? "Second" : "First";
      return Response.json({ queue: [{ id, question: id, answer: "Yes", topic: "arrays" }], stats: { total: 2, suspended: [], by_topic: {}, retention_30d: null } });
    }));
    render(<PracticeView />);
    fireEvent.click(await screen.findByRole("button", { name: /Show answer/ }));
    clock.mockReturnValue(40_000);
    fireEvent.click(screen.getByRole("button", { name: /Good/ }));
    await screen.findByText("Second");
    expect(screen.getByText(/Your grade for .*First.* was not saved/)).toBeVisible();
    expect(screen.queryByRole("alert")).toBeNull();
    clock.mockReturnValue(42_000);
    fireEvent.click(screen.getByRole("button", { name: /Show answer/ }));
    fireEvent.click(screen.getByRole("button", { name: /Good/ }));
    await screen.findByText(/Next review/);
    expect(seconds).toEqual([30, 2]);
  } finally {
    clock.mockRestore();
  }
});

it.each([true, false])("restores a failed grade when reopened before rejection is %s (#3276)", async (early) => {
  let rejectGrade!: () => void;
  let reads = 0;
  const card = { id: "demo", topic: "arrays", question: "Try again?", answer: "Yes" };
  const cards = { queue: [card], stats: { total: 1, suspended: [], by_topic: {}, retention_30d: null } };
  vi.stubGlobal("fetch", vi.fn(async (url: string, init?: RequestInit) => {
    if (init?.method === "POST") return new Promise<Response>((resolve) => {
      rejectGrade = () => resolve(new Response(JSON.stringify({ error: "synthetic save detail" }), { status: 500 }));
    });
    if (url !== "/api/cards") return new Response(JSON.stringify({ reviews_total: 0, weeks: [] }));
    return ++reads === 1 ? new Response(JSON.stringify(cards)) : new Response("{}", { status: 500 });
  }));
  const first = render(<PracticeView />);
  fireEvent.click(await screen.findByRole("button", { name: /Show answer/ }));
  fireEvent.click(screen.getByRole("button", { name: /Good/ }));
  await waitFor(() => expect(rejectGrade).toBeDefined());
  if (early) {
    first.unmount();
    render(<PracticeView />);
    expect(screen.queryByText("Try again?")).toBeNull();
  }
  await act(async () => rejectGrade());
  if (!early) {
    expect(screen.getByText(/Could not confirm your grade/)).toHaveTextContent(/grade.*try again/i);
    expect(screen.getByText(/Could not confirm your grade/)).toHaveTextContent(/synthetic save detail.*Fix:/);
    first.unmount();
    render(<PracticeView />);
  }
  expect(await screen.findByText("Try again?")).toBeVisible();
  expect(await screen.findByText(/Could not confirm your grade/)).toHaveTextContent(/synthetic save detail.*Fix:/);
  expect(await screen.findByRole("button", { name: /Show answer/ })).toBeEnabled();
  fireEvent.click(screen.getByRole("button", { name: /Show answer/ }));
  expect(screen.getByRole("button", { name: /Good/ })).toBeDisabled();
  expect(await screen.findByRole("button", { name: "Retry" })).toBeEnabled();
});

it("shows the loading counter while a retry has no data (#3309)", () => {
  const q = { data: null, error: "synthetic failure", loading: true, cached: null, reload: () => undefined };
  render(<State q={q} label="your cards">{() => null}</State>);
  expect(screen.getByText(/synthetic failure/)).toBeVisible();
  expect(screen.getByText("Loading your cards…")).toBeVisible();
});
