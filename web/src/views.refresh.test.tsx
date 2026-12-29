import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { ActionsView } from "./actions";
import { clearCache, save } from "./cache";
import { SettingsEditor } from "./daylog";
import { TeachView } from "./teach";
import { DashboardView, ReviewView } from "./views";

afterEach(() => {
  cleanup();
  clearCache();
  vi.unstubAllGlobals();
});

it.each([
  ["/api/config", <SettingsEditor />, { settings: [] }, "settings"],
  ["/api/actions", <ActionsView />, { actions: [] }, "actions"],
  ["/api/handovers", <ReviewView />, { share: null, handed: 0 }, "hand-overs"],
  ["/api/checklist", <DashboardView />, { show: false }, "the getting-started checklist"],
  ["/api/teach/improvements", <TeachView />, { improvements: [] }, "what the teacher noticed"],
  ["/api/teach/improvements", <TeachView />, { improvements: [{ signal: "sample", proposal: "Review" }] }, "what the teacher noticed"],
] as const)("warns on a stale %s until Retry succeeds (#3275)", async (path, page, data, label) => {
  let fresh = false;
  vi.stubGlobal("fetch", vi.fn(async (url: string) => {
    if (url === "/api/teach") return Response.json({ step: { kind: "done", title: "Done" }, summary: { steps: 0, minutes: 0, mistake_repeat_rate: null } });
    if (url === path && fresh) return Response.json(data);
    return Response.json({ error: "Unavailable" }, { status: 503 });
  }));
  save(path, data);
  render(page);
  const warning = await screen.findByText(new RegExp("Could not load " + label + ": This information is outdated"));
  fresh = true;
  fireEvent.click(within(warning.closest('[role="alert"]')!).getByRole("button", { name: "Retry" }));
  await waitFor(() => expect(warning).not.toBeInTheDocument());
});
