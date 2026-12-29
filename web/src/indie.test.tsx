import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { api, type ActionResult } from "./api";
import { clearCache } from "./cache";
import { IndieView } from "./indie";

// US-119 (issue #856): POST /api/actions/indie.dashboard answers 200 with exit !== 0 when the CLI fails.
// Refresh must show that failure in an alert and keep the current board; only exit 0 reloads.
const EMPTY_BOARD = {
  generated_at: "2026-12-16T09:00:00+00:00",
  cache_hours: 6,
  projects: [],
  totals: { projects: 0, users: null, mrr: null, revenue: null, open_source: 0, ci_green: 0, rust: 0, open_tasks: 0, outcomes: 0, agent_hours: null, needs_you: 0 },
};

const result = (exit: number, output: string): ActionResult => ({
  action: "indie.dashboard",
  argv: ["careerbrew", "indie", "dashboard", "--refresh"],
  exit,
  output,
});

describe("IndieView refresh (US-119, issue #856)", () => {
  let reads: number;

  beforeEach(() => {
    clearCache();
    reads = 0;
    vi.stubGlobal("fetch", vi.fn((url: string) => {
      const u = String(url);
      if (u === "/api/tab-key") return Promise.resolve(new Response(JSON.stringify({ key: null })));
      if (u === "/api/indie") {
        reads += 1;
        return Promise.resolve(new Response(JSON.stringify(EMPTY_BOARD)));
      }
      return Promise.reject(new Error(`unexpected fetch ${u}`));
    }));
  });

  afterEach(() => {
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
  });

  it("shows an alert with a repair when Refresh exits non-zero, and does not reload the board", async () => {
    const run = vi.spyOn(api, "runAction").mockResolvedValue(result(2, "error: DashboardError: gh is not signed in\n"));
    render(<IndieView />);
    const summary = await screen.findByRole("region", { name: "All projects" });
    await within(summary).findByText(/careerbrew indie scan/);
    await waitFor(() => expect(reads).toBe(1));

    fireEvent.click(within(summary).getByRole("button", { name: "Refresh" }));

    const alert = await within(summary).findByRole("alert");
    expect(alert).not.toHaveTextContent("DashboardError");
    expect(alert).toHaveTextContent("indie dashboard failed. Check what changed");
    expect(alert).toHaveTextContent("Fix:");
    expect(run).toHaveBeenCalledWith("indie.dashboard", { refresh: true }, false);
    expect(reads).toBe(1);
    expect(within(summary).getByRole("button", { name: "Refresh" })).toBeEnabled();
  });

  it("clears the alert and reloads the board when a later Refresh succeeds", async () => {
    const run = vi.spyOn(api, "runAction")
      .mockResolvedValueOnce(result(2, "error: DashboardError: synthetic refresh failed\n"))
      .mockResolvedValueOnce(result(0, "0 projects\n"));
    render(<IndieView />);
    const summary = await screen.findByRole("region", { name: "All projects" });
    await within(summary).findByText(/careerbrew indie scan/);
    await waitFor(() => expect(reads).toBe(1));

    fireEvent.click(within(summary).getByRole("button", { name: "Refresh" }));
    expect(await within(summary).findByRole("alert")).toHaveTextContent("indie dashboard failed. Check what changed");
    expect(reads).toBe(1);

    fireEvent.click(within(summary).getByRole("button", { name: "Refresh" }));
    await waitFor(() => expect(reads).toBe(2));
    expect(run).toHaveBeenCalledTimes(2);
    expect(within(summary).queryByRole("alert")).toBeNull();
  });
});
