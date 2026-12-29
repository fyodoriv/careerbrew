import { render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { ReportsView } from "./reports";

const summary = (id: string, status: "ok" | "blocked") => ({
  id, run: id.split("-20")[0], title: `Page ${id}`, at: "2026-10-19T09:00:00-04:00", status, personal: true, counts: {}, commands: [],
  done: [{ id: "a", label: "did a", command: "x" }], blockers: status === "blocked" ? [{ id: "b", label: "b", why: "w", command: "y" }] : [], next: [],
});

function mockApi(reports: unknown[], unread?: number) {
  const calls: string[] = [];
  vi.stubGlobal("fetch", vi.fn((url: string) => {
    calls.push(String(url));
    const body = String(url).endsWith("/api/reports")
      ? { reports, unread }
      : { summary: summary(decodeURIComponent(String(url).split("/").pop()!), "ok"), html: "<!doctype html><h1>Synthetic run page</h1>" };
    return Promise.resolve(new Response(JSON.stringify(body)));
  }));
  return calls;
}

afterEach(() => vi.unstubAllGlobals());

describe("Reports view (run pages)", () => {
  it.each([0, 1])("warns above %i readable reports without claiming there are none", async (count) => {
    mockApi(count ? [summary("review-20261019-090000", "ok")] : [], 2);
    render(<ReportsView />);
    expect(await screen.findByRole("alert")).toHaveTextContent("2 run summaries could not be read");
    expect(screen.queryByText(/No run pages yet/)).toBeNull();
    if (count) expect(await screen.findByRole("link", { name: /^Page review/ })).toBeVisible();
  });

  it("removes the previous frame while a missing report loads and fails", async () => {
    const first = "review-20261019-090000";
    const next = "day-plan-20261019-090000";
    mockApi([summary(first, "ok"), summary(next, "ok")]);
    const page = render(<ReportsView id={first} />);
    const frame = await screen.findByTitle(`Run page: Page ${first}`);
    vi.stubGlobal("fetch", vi.fn(async () => new Response(JSON.stringify({ error: "Missing HTML" }), { status: 404 })));
    page.rerender(<ReportsView id={next} />);
    expect(frame).not.toBeInTheDocument();
    expect(screen.getByText("Loading the run page…")).toBeVisible();
    expect(await screen.findByRole("alert")).toHaveTextContent("Missing HTML");
    expect(screen.getByText("Retry")).toBeVisible();
    expect(screen.queryByTitle(/^Run page:/)).toBeNull();
  });

  it("lists run pages newest first and shows the newest in a sandboxed frame", async () => {
    const calls = mockApi([summary("review-20261019-090000-2", "blocked"), summary("day-plan-20261019-090000", "ok")]);
    render(<ReportsView />);
    const frame = await screen.findByTitle("Run page: Page review-20261019-090000-2");
    expect(frame).toHaveAttribute("sandbox", "");
    expect(frame.getAttribute("srcdoc")).toContain("Synthetic run page");
    expect(screen.getByRole("link", { name: "Page review-20261019-090000-2" })).toHaveAttribute("aria-current", "page");
    expect(screen.getByText("blocked")).toBeInTheDocument();
    expect(screen.getByText(/1 blocker,/)).toBeInTheDocument();
    expect(calls).toContain("/api/reports/review-20261019-090000-2");
  });

  it("opens the page a link names", async () => {
    const calls = mockApi([summary("review-20261019-090000-2", "ok"), summary("day-plan-20261019-090000", "ok")]);
    render(<ReportsView id="day-plan-20261019-090000" />);
    expect(await screen.findByTitle("Run page: Page day-plan-20261019-090000")).toBeInTheDocument();
    expect(calls).toContain("/api/reports/day-plan-20261019-090000");
  });

  it("says which runs make a page when there is none", async () => {
    const calls = mockApi([]);
    render(<ReportsView />);
    expect(await screen.findByText(/No run pages yet/)).toBeInTheDocument();
    expect(calls.filter((c) => c.startsWith("/api/reports/"))).toEqual([]);
  });
});
