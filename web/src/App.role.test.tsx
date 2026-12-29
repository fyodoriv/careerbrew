import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import App from "./App";

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  window.history.replaceState(null, "", "#/dashboard");
  sessionStorage.clear();
});

it("checks the role again when a new sign-in link replaces the session", async () => {
  sessionStorage.setItem("careerbrew-token", "synthetic");
  window.history.replaceState(null, "", "#/review");
  let personal = true;
  const calls: string[] = [];
  vi.stubGlobal("fetch", vi.fn(async (path: string) => {
    calls.push(path);
    if (path === "/api/overview") return Response.json({ role: personal ? "personal" : "corporate" });
    return Response.json({}, { status: 503 });
  }));
  render(<App />);
  expect(await screen.findByRole("link", { name: "Job hunt" })).toBeInTheDocument();
  personal = false;
  act(() => {
    window.history.replaceState(null, "", "#/jobs&token=second-synthetic");
    window.dispatchEvent(new HashChangeEvent("hashchange"));
  });
  expect(await screen.findByText(/job-hunt views are personal-only/)).toBeVisible();
  expect(calls.some((url) => url.startsWith("/api/jobs"))).toBe(false);
});

it("holds personal links and requests until a role retry succeeds (#3275)", async () => {
  sessionStorage.setItem("careerbrew-token", "synthetic");
  window.history.replaceState(null, "", "#/jobs");
  let ready = false;
  const requests: string[] = [];
  vi.stubGlobal("fetch", vi.fn(async (path: string) => {
    requests.push(path);
    if (path === "/api/overview" && ready) return Response.json({ role: "personal" });
    return Response.json({}, { status: 503 });
  }));
  render(<App />);
  expect(await screen.findByText(/Could not load the machine role/)).toBeVisible();
  expect(screen.queryByRole("link", { name: "Job hunt" })).toBeNull();
  expect(requests.some((url) => url.startsWith("/api/jobs"))).toBe(false);
  const retry = screen.getByText("Retry");
  retry.focus();
  fireEvent.click(retry);
  expect(screen.getByText("Retrying…")).toHaveFocus();
  expect(retry).toHaveAttribute("aria-busy", "true");
  expect(await screen.findByText("Retry")).toHaveFocus();
  ready = true;
  fireEvent.click(retry);
  expect(await screen.findByRole("link", { name: "Job hunt" })).toBeInTheDocument();
});
