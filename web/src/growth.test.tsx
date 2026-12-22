import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { GoalsView } from "./teach";
import { clearCache } from "./cache";

const goals = { long_term: [], queue: [], upcoming: null, history: [], kinds: ["interview", "grow"] };

function serve(growth: unknown) {
  clearCache();
  vi.stubGlobal("fetch", vi.fn((url: string) => {
    const path = String(url);
    const body = path.endsWith("/api/goals") ? goals : path.endsWith("/api/growth") ? growth : path.endsWith("/api/overview") ? { role: "corporate" } : {};
    return Promise.resolve(new Response(JSON.stringify(body), { status: 200 }));
  }));
}

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

it("moves the keyboard focus to the title after the offer fills the form", async () => {
  serve({ goal: null, suggest: "x", lane: null });
  render(<GoalsView />);
  fireEvent.click(await screen.findByRole("button", { name: "Fill in this goal" }));
  const title = screen.getByRole("textbox", { name: "Goal title" });
  await waitFor(() => expect(title).toHaveFocus());
  expect(title).toHaveValue("Grow into AI engineering");
});

it("shows the growth error and no offer", async () => {
  serve({ error: "The growth report failed." });
  render(<GoalsView />);
  expect(await screen.findByRole("alert")).toHaveTextContent("The growth report failed.");
  expect(screen.queryByRole("button", { name: "Fill in this goal" })).toBeNull();
});
