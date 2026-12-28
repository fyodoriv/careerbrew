import { render, screen, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { WorkDayView } from "./workday";

const SECTIONS = ["Needs you", "Goals", "Commitments", "Projects", "Steps", "Updates"];
const IDS = ["needs_you", "goals", "commitments", "projects", "steps", "updates"];
const step = (name: string, status: string) => ({ step: name, status, summary: "", needs_you: "", link: "javascript:alert(1)", started: "", ended: "", next: "", seconds: null });
const DAY = {
  day: "2026-01-05", version: 1, updated_at: "2026-01-05T08:00:00+00:00", stale_after_minutes: 30,
  sections: IDS.map((id, i) => ({ id, title: SECTIONS[i] })),
  needs_you: [{ step: "review", text: "Pick the release date", link: "", age: "2 h" }],
  steps: [step("review", "blocked"), step("mail", "done"), step("lunch", "skipped")],
};

function answer(url: string): unknown {
  if (url.includes("/api/workday")) return DAY;
  if (url.includes("/api/goals")) return { upcoming: null, long_term: [], days_left: null };
  if (url.includes("/api/promises")) return { promises: [] };
  if (url.includes("/api/work/projects")) return { projects: [] };
  return { log: { done: {} } };
}

afterEach(() => vi.unstubAllGlobals());

describe("Work day view", () => {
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
});
