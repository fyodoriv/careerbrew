import { render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { WorkDayView } from "./workday";

const SECTIONS = ["Needs you", "Goals", "Commitments", "Projects", "Steps", "Updates"];
const IDS = ["needs_you", "goals", "commitments", "projects", "steps", "updates"];
const step = (name: string, status: string) => ({ step: name, status, summary: "", needs_you: "", link: "javascript:alert(1)", started: "", ended: "", next: "", seconds: null });
const DAY = {
  day: "2026-01-05", version: 1, updated_at: "2026-01-05T08:00:00+00:00", stale_after_minutes: 30,
  refresh_in_seconds: 5, sections: IDS.map((id, i) => ({ id, title: SECTIONS[i] })),
  needs_you: [{ step: "review", text: "Pick the release date", link: "", age: "2 h" }],
  steps: [step("review", "blocked"), step("mail", "done"), step("lunch", "skipped")],
  goal_of: {} as Record<string, string>, goal_lines: {} as Record<string, string>,
};

function answer(url: string): unknown {
  if (url.includes("/api/workday")) return DAY;
  if (url.includes("/api/goals")) return { upcoming: null, long_term: [], days_left: null };
  if (url.includes("/api/promises")) return { promises: [] };
  if (url.includes("/api/work/projects")) return { projects: [] };
  return { log: { done: {} } };
}

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

describe("Work day view", () => {
  it("shows section warnings instead of false all-clear messages", async () => {
    const day = { ...DAY, steps: [], needs_you: [], sections: DAY.sections.map(s =>
      ["needs_you", "steps"].includes(s.id) ? { ...s, warning: "Check team settings." } : s) };
    vi.stubGlobal("fetch", vi.fn(async (url: string) => Response.json(url.includes("/api/workday") ? day : answer(url))));
    render(<WorkDayView />);
    for (const name of ["Needs you", "Steps"]) {
      expect(within(await screen.findByRole("region", { name })).getByRole("alert").textContent).toContain("Check team settings.");
    }
    expect(screen.queryByText(/Nothing needs you|No steps yet/)).toBeNull();
  });

  it("keeps the fixed section order, folds finished steps, and says when the data is old", async () => {
    vi.stubGlobal("fetch", vi.fn(async (url: unknown) => new Response(JSON.stringify(answer(String(url))), { status: 200 })));
    render(<WorkDayView />);
    await screen.findByText("Pick the release date");
    expect(screen.getAllByRole("heading", { level: 2 }).map((h) => h.textContent)).toEqual(SECTIONS);
    const steps = within(screen.getByRole("region", { name: "Steps" }));
    expect(steps.getByText("Finished steps (2)").closest("details")?.open).toBe(false);
    expect(screen.queryByRole("link", { name: "Open" })).toBeNull();
    expect(screen.getByText(/This may be out of date/)).toBeTruthy();
  });

  it("groups projects and promises by goal, and folds a goal with no update today", async () => {
    const project = (name: string) => ({ name, title: name, status: "active", last_update: null });
    const grouped = { ...DAY, goal_of: { search: "Ship search", "reply-review": "Ship search", billing: "Cut cost" }, goal_lines: { "Ship search": "index built" } };
    const fetched = async (url: unknown) => {
      const at = String(url);
      const body = at.includes("/api/workday") ? grouped
        : at.includes("/api/work/projects") ? { projects: [project("search"), project("billing"), project("constructor")] }
        : at.includes("/api/promises") ? { promises: [{ name: "reply-review", title: "Reply to the review", closed: "", to: "", due: "", overdue: false, url: "" }] }
        : answer(at);
      return new Response(JSON.stringify(body), { status: 200 });
    };
    vi.stubGlobal("fetch", vi.fn(fetched));
    render(<WorkDayView />);
    const projects = within(await screen.findByRole("region", { name: "Projects" }));
    expect((await projects.findByText("Ship search · index built (1)")).closest("details")?.open).toBe(true);
    expect(projects.getByText("Cut cost (1)").closest("details")?.open).toBe(false);
    expect(projects.getByText("Not under a goal (1)").closest("details")?.open).toBe(false);
    const promises = within(screen.getByRole("region", { name: "Commitments" }));
    expect(await promises.findByRole("heading", { level: 3 })).toHaveProperty("textContent", "Ship search · index built");
  });

  it("shows every date as a friendly day, never as an ISO date (US-76)", async () => {
    const dated: Record<string, unknown> = {
      "/api/workday": { ...DAY, day: "2021-01-05", updated_at: "" },
      "/api/goals": { upcoming: null, long_term: [{ text: "Synthetic goal", by: "2021-03-01" }], days_left: null },
      "/api/promises": { promises: [{ name: "p1", title: "Synthetic promise", to: "", due: "2021-01-08", overdue: false, url: "", closed: "" }] },
      "/api/work/projects": { projects: [{ name: "synthetic", title: "Synthetic project", status: "active", last_update: "2021-01-04T12:00:00+00:00" }] },
    };
    vi.stubGlobal("fetch", vi.fn(async (url: unknown) => {
      const path = Object.keys(dated).find((p) => String(url).endsWith(p));
      return new Response(JSON.stringify(path ? dated[path] : answer(String(url))), { status: 200 });
    }));
    const { container } = render(<WorkDayView />);
    expect(await screen.findByText(/No update time is saved for Tue Jan 5, 2021\./)).toBeTruthy();
    expect(await screen.findByText("· by Mon Mar 1, 2021")).toBeTruthy();
    expect(await screen.findByText("· due Fri Jan 8, 2021")).toBeTruthy();
    await waitFor(() => expect(container.textContent).toContain("Mon Jan 4, 2021"));
    expect(container.textContent).not.toMatch(/\d{4}-\d{2}-\d{2}/);
  });

  it("looks again when the server says, at most once a minute", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const fetched = vi.fn(async (url: unknown) => new Response(JSON.stringify(answer(String(url))), { status: 200 }));
    vi.stubGlobal("fetch", fetched);
    const reads = () => fetched.mock.calls.filter(([url]) => String(url).includes("/api/workday")).length;
    render(<WorkDayView />);
    await screen.findByText("Pick the release date");
    await waitFor(() => expect(reads()).toBeGreaterThan(0));
    const first = reads();
    await vi.advanceTimersByTimeAsync(50_000);
    expect(reads()).toBe(first);
    await vi.advanceTimersByTimeAsync(15_000);
    await waitFor(() => expect(reads()).toBe(first + 1));
  });
});

it("shows four independent sections without the day or its goal map (#3276)", async () => {
  vi.stubGlobal("fetch", vi.fn(async (url: string) => {
    if (url === "/api/workday") return new Response("{}", { status: 500 });
    const body = url === "/api/promises" ? { promises: [{ name: "check", title: "Check sample", url: "" }] }
      : url === "/api/work/projects" ? { projects: [{ name: "demo", title: "Sample project", status: "active" }] }
      : answer(url);
    return new Response(JSON.stringify(body));
  }));
  render(<WorkDayView />);
  expect(await screen.findByRole("alert")).toHaveTextContent("your work day");
  for (const name of ["Needs you", "Steps"]) {
    expect(screen.getByRole("region", { name })).toHaveTextContent(/Retry.*work day/);
  }
  expect(await screen.findByText(/No goal saved/)).toBeVisible();
  expect(await screen.findByText("Check sample")).toBeVisible();
  expect(await screen.findByText("Active projects (1)")).toBeVisible();
  expect(await screen.findByText(/Nothing logged as done/)).toBeVisible();
});
