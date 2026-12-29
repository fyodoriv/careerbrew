import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { clearCache } from "./cache";
import { ProjectsView } from "./projects";
import type { WorkProject } from "./api";

const row = (over: Partial<WorkProject> & { name: string }): WorkProject => ({
  title: "",
  group: "",
  parent: "",
  status: "active",
  status_reason: "",
  status_since: "2026-12-01",
  last_update: null,
  sources: 0,
  stale: 0,
  ...over,
});

beforeEach(() => clearCache());
afterEach(() => {
  cleanup();
  clearCache();
  vi.unstubAllGlobals();
});

describe("ProjectsView (issue #520)", () => {
  it("groups active and inactive projects, requires a reason, and deactivates through the action", async () => {
    let projects = [
      row({ name: "billing", title: "Billing revamp", group: "q4", last_update: "2026-12-09T10:00:00+00:00", sources: 2, stale: 1 }),
      row({ name: "legacy-paused", status: "inactive", status_reason: "archived", status_since: "2026-11-03" }),
      row({ name: "old-api", status: "inactive", status_reason: "Waiting on legal", status_since: "2026-12-01" }),
    ];
    const posts: { url: string; body: unknown }[] = [];
    vi.stubGlobal("fetch", vi.fn((url: string, init?: RequestInit) => {
      const u = String(url);
      if (init?.method === "POST") {
        posts.push({ url: u, body: JSON.parse(String(init.body)) });
        projects = projects.map((p) => (p.name === "billing" ? { ...p, status: "inactive" as const, status_reason: "Paused for Q1", status_since: "2026-12-10" } : p));
        return Promise.resolve(new Response(JSON.stringify({ action: "work.project.deactivate", argv: [], exit: 0, output: "billing is now inactive\n" })));
      }
      if (u === "/api/tab-key") return Promise.resolve(new Response(JSON.stringify({ key: null })));
      return Promise.resolve(new Response(JSON.stringify({ projects })));
    }));

    render(<ProjectsView />);
    const active = await screen.findByRole("region", { name: "Active (1)" });
    const inactive = screen.getByRole("region", { name: "Inactive (2)" });
    expect(within(active).getByText("billing")).toBeInTheDocument();
    expect(within(active).getByText(/Billing revamp/)).toBeInTheDocument();
    expect(within(active).getByText("q4")).toBeInTheDocument();
    expect(within(active).getByText("2 sources · 1 stale")).toBeInTheDocument();
    const inactiveNames = within(inactive).getAllByRole("listitem").map((li) => li.getAttribute("data-project"));
    expect(inactiveNames).toEqual(["old-api", "legacy-paused"]);
    expect(within(inactive).getByText("Reason: Waiting on legal")).toBeInTheDocument();
    expect(within(inactive).getByText("Reason: archived")).toBeInTheDocument();

    fireEvent.click(within(active).getByRole("button", { name: "Deactivate billing" }));
    const pause = within(active).getByRole("button", { name: "Pause project" });
    expect(pause).toBeDisabled();
    fireEvent.change(within(active).getByLabelText("Reason for pausing billing"), { target: { value: "Paused for Q1" } });
    expect(pause).toBeEnabled();
    fireEvent.click(pause);

    await waitFor(() => expect(posts).toEqual([{ url: "/api/actions/work.project.deactivate", body: { values: { name: "billing", reason: "Paused for Q1" }, confirm: false } }]));
    expect(await screen.findByRole("region", { name: "Active (0)" })).toBeInTheDocument();
    expect(screen.getByRole("region", { name: "Inactive (3)" })).toBeInTheDocument();
  });

  it("activates an inactive project and keeps the reason form open with the error when the CLI refuses", async () => {
    let projects = [
      row({ name: "event-prep", title: "Event prep" }),
      row({ name: "old-api", status: "inactive", status_reason: "archived", status_since: "2026-11-03" }),
    ];
    const posts: { url: string; body: unknown }[] = [];
    vi.stubGlobal("fetch", vi.fn((url: string, init?: RequestInit) => {
      const u = String(url);
      if (init?.method === "POST") {
        const body = JSON.parse(String(init.body));
        posts.push({ url: u, body });
        if (u.endsWith("work.project.activate")) {
          projects = projects.map((p) => (p.name === "old-api" ? { ...p, status: "active" as const, status_reason: "" } : p));
          return Promise.resolve(new Response(JSON.stringify({ action: "work.project.activate", argv: [], exit: 0, output: "old-api is now active\n" })));
        }
        return Promise.resolve(new Response(JSON.stringify({ action: "work.project.deactivate", argv: [], exit: 1, output: "error: event-prep is not ready: 4 of 4 gate(s) open. Check readiness before retrying.\n" })));
      }
      if (u === "/api/tab-key") return Promise.resolve(new Response(JSON.stringify({ key: null })));
      return Promise.resolve(new Response(JSON.stringify({ projects })));
    }));

    render(<ProjectsView />);
    const inactive = await screen.findByRole("region", { name: "Inactive (1)" });
    fireEvent.click(within(inactive).getByRole("button", { name: "Activate old-api" }));
    await waitFor(() => expect(posts[0]).toEqual({ url: "/api/actions/work.project.activate", body: { values: { name: "old-api" }, confirm: false } }));

    const active = await screen.findByRole("region", { name: "Active (2)" });
    fireEvent.click(within(active).getByRole("button", { name: "Deactivate event-prep" }));
    fireEvent.change(within(active).getByLabelText("Reason for pausing event-prep"), { target: { value: "Cancelled" } });
    fireEvent.click(within(active).getByRole("button", { name: "Pause project" }));
    expect(await within(active).findByRole("alert")).toHaveTextContent("event-prep is not ready: 4 of 4 gate(s) open. Check readiness before retrying.");
    expect(within(active).getByLabelText("Reason for pausing event-prep")).toHaveValue("Cancelled");
  });
});
