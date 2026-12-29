import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { GoalsView } from "./teach";
import { clearCache } from "./cache";

const goals = { long_term: [], queue: [], upcoming: null, history: [], kinds: ["interview", "grow"] };

function serve(growth: unknown, fail = () => false) {
  clearCache();
  vi.stubGlobal("fetch", vi.fn((url: string) => {
    const path = String(url);
    if (path === "/api/growth" && fail()) return Promise.resolve(new Response(JSON.stringify({ error: "Refresh failed" }), { status: 500 }));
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

it("marks the previous offer outdated if the refresh after saving fails", async () => {
  let fail = false;
  serve({ goal: null }, () => fail);
  render(<GoalsView />);
  fireEvent.click(await screen.findByText("Fill in this goal"));
  fail = true;
  fireEvent.click(screen.getByText("Save and re-plan"));
  await screen.findByText(/^Saved\./);
  expect(await screen.findByRole("alert")).toHaveTextContent(/outdated.*Refresh failed/i);
  fail = false;
  fireEvent.click(screen.getByText("Retry"));
  await waitFor(() => expect(screen.queryByRole("alert")).toBeNull());
});

it("shows the growth error and no offer", async () => {
  serve({ error: "The growth report failed." });
  render(<GoalsView />);
  expect(await screen.findByRole("alert")).toHaveTextContent("The growth report failed.");
  expect(screen.queryByRole("button", { name: "Fill in this goal" })).toBeNull();
});
