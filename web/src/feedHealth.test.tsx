import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { api, ApiError } from "./api";
import type { FeedHealth } from "./api";
import { FeedHealthNotice, SourceAge } from "./feedHealth";
import { useFeedHealth } from "./useFeedHealth";

const current: FeedHealth = {
  version: 1, as_of: "2026-11-05T12:00:00Z", status: "healthy", reason: "current",
  running: false, mode: "direct", required: 1, healthy: 1,
  sources: [{ name: "tickets", required: true, health: "healthy", acquired_at: "2026-11-05T11:45:10Z", checked_at: "2026-11-05T12:00:00Z", age_seconds: 890, max_age_minutes: 15 }],
  next_expiry: "2026-11-05T12:00:11Z", commands: [],
  row_review: { status: "due", checked_at: "2026-11-05T10:00:00Z", age_seconds: 7200, max_age_minutes: 60 },
};

afterEach(() => { vi.restoreAllMocks(); vi.useRealTimers(); });

function LiveNotice() {
  const q = useFeedHealth();
  return <FeedHealthNotice data={q.data} loading={q.loading} error={q.error} onRetry={q.reload} />;
}

it("855-1 initial load says it is checking, not unknown, and asks for no repair", async () => {
  let answer!: (value: FeedHealth) => void;
  vi.spyOn(api, "feedHealth").mockImplementation(() => new Promise<FeedHealth>((resolve) => { answer = resolve; }));
  render(<LiveNotice />);
  const region = screen.getByRole("region", { name: "Work source health" });
  expect(region).toHaveTextContent("Checking work source freshness…");
  expect(region).not.toHaveTextContent("freshness is unknown");
  expect(region).not.toHaveTextContent("Ask Claude");
  await waitFor(() => expect(answer).toBeDefined());
  await act(async () => { answer(current); });
  expect(region).toHaveTextContent("Work sources are current.");
});

it("855-2 a failed health check shows the explained error and Retry, never the unknown text", async () => {
  let answer!: (value: FeedHealth) => void;
  const fetch = vi.spyOn(api, "feedHealth")
    .mockRejectedValueOnce(new ApiError(500, "synthetic health endpoint broke"))
    .mockImplementationOnce(() => new Promise<FeedHealth>((resolve) => { answer = resolve; }));
  render(<LiveNotice />);
  const alert = await screen.findByRole("alert");
  expect(alert).toHaveTextContent("Could not load work source health");
  expect(alert).toHaveTextContent("synthetic health endpoint broke");
  expect(alert).toHaveTextContent("Fix:");
  const region = screen.getByRole("region", { name: "Work source health" });
  expect(region).not.toHaveTextContent("freshness is unknown");
  expect(region).not.toHaveTextContent("Ask Claude");
  fireEvent.click(screen.getByRole("button", { name: "Retry" }));
  expect(screen.getByRole("alert")).toBe(alert);
  expect(screen.getByRole("button", { name: "Retrying…" })).toHaveAttribute("aria-disabled", "true");
  await waitFor(() => expect(answer).toBeDefined());
  await act(async () => { answer(current); });
  expect(fetch).toHaveBeenCalledTimes(2);
  expect(region).toHaveTextContent("Work sources are current.");
});

it("keeps the machine restriction and points to Setup", () => {
  render(<FeedHealthNotice data={current} error="This view is not available here: synthetic detail." />);
  const alert = screen.getByRole("alert");
  expect(alert).toHaveTextContent("not available here");
  expect(alert).toHaveTextContent("Setup");
  expect(alert).toHaveTextContent("synthetic detail. Fix:");
  expect(screen.queryByText("Work sources are current.")).toBeNull();
});

it("855-3 error, loading and unknown each render a distinct message", () => {
  const { rerender } = render(<FeedHealthNotice data={null} loading />);
  const checking = screen.getByRole("region").textContent;
  rerender(<FeedHealthNotice data={null} error="synthetic failure. Fix: retry." onRetry={() => {}} />);
  const failed = screen.getByRole("region").textContent;
  rerender(<FeedHealthNotice data={null} />);
  const unknown = screen.getByRole("region").textContent;
  expect(new Set([checking, failed, unknown]).size).toBe(3);
  expect(failed).toContain("Could not load work source health");
  expect(unknown).toContain("Work source freshness is unknown.");
});

it.each([
  ["missing", "Work sources are not set up."], ["stopped", "Work source refresh is stopped."],
  ["stale", "Work sources need a fresh pull."], ["error", "The latest work source check failed."],
  ["unknown", "Work source freshness is unknown."],
] as const)("406-13 %s has an accessible truthful notice", (status, text) => {
  render(<FeedHealthNotice data={{ ...current, status, commands: ["careerbrew work live cycle"] }} />);
  expect(screen.getByRole("region", { name: "Work source health" })).toHaveTextContent(text);
  expect(screen.getByRole("region")).toHaveTextContent("Recent work may be missing from Today and Standup.");
  expect(screen.getByRole("region")).not.toHaveTextContent("Ask Claude");
  expect(screen.getByRole("region")).toHaveTextContent("In your work chat");
  expect(screen.getByRole("region")).toHaveTextContent("ask for a review of the saved row facts");
  expect(screen.getByRole("region")).toHaveTextContent(status === "missing" ? "Set up my Careerbrew work feed." : status === "stopped" ? "Start refreshing my Careerbrew work feed." : "Check and refresh my Careerbrew work sources.");
  expect(screen.queryByText("careerbrew work live cycle")).not.toBeInTheDocument();
});

it("406-14/15 direct activity preserves old row-fact review and adapter state", () => {
  render(<FeedHealthNotice data={current} />);
  expect(screen.getByRole("region")).toHaveTextContent("Adapters stopped");
  expect(screen.getByRole("region")).toHaveTextContent("review is due");
});

it("explains missing setup and stale sources after a failed refresh (#3288)", () => {
  const health: FeedHealth = { ...current, status: "missing", reason: "no-sources", sources: [
    { ...current.sources[0], health: "stale", health_label: "Stale" },
  ] };
  render(<>
    <FeedHealthNotice data={health} error="synthetic failure" />
    <SourceAge row={{ id: "row", title: "safe", at: "now", kind: "note", source: "evidence", feed_source: "tickets" }} health={health} />
  </>);
  const region = screen.getByRole("region");
  expect(region).toHaveTextContent("Last known status: Work sources were not set up.");
  expect(region).toHaveTextContent("Set up my Careerbrew work feed.");
  expect(region).toHaveTextContent("tickets: needs a fresh pull");
  expect(screen.getByText(/Source needs a fresh pull/)).toHaveTextContent("acquired 14 min ago");
  expect(screen.getByRole("alert")).toHaveTextContent("synthetic failure");
});

it("distinguishes a missing file from a feed that was never set up (#3288)", () => {
  const data: FeedHealth = { ...current, status: "missing", reason: "required-gap" };
  const { rerender } = render(<FeedHealthNotice data={data} />);
  const region = screen.getByRole("region");
  expect(region).toHaveTextContent("A required work source file is missing.");
  expect(region).toHaveTextContent("Restore the missing file");
  expect(region).toHaveTextContent("careerbrew work live cycle");
  rerender(<FeedHealthNotice data={data} error="refresh failed" />);
  expect(region).toHaveTextContent("A required work source file was missing.");
  expect(region).not.toHaveTextContent("Set up my Careerbrew work feed.");
  rerender(<FeedHealthNotice data={{ ...data, reason: "no-sources" }} />);
  expect(region).toHaveTextContent("Set up my Careerbrew work feed.");
});

it("omits the acquisition sentence when no age is available (#3288)", () => {
  const health: FeedHealth = { ...current, status: "unknown", sources: [
    { ...current.sources[0], health: "unknown", age_seconds: null },
  ] };
  render(<>
    <FeedHealthNotice data={health} />
    <SourceAge row={{ id: "row", title: "safe", at: "now", kind: "note", source: "evidence", feed_source: "tickets" }} health={health} />
  </>);
  expect(screen.getByRole("region")).toHaveTextContent("tickets: has no freshness information");
  expect(screen.getByText(/Source has no freshness information/)).toBeVisible();
  expect(document.body).not.toHaveTextContent("Last acquired");
});

it("406-16 an ambiguous id prefix is not source provenance", () => {
  render(<SourceAge row={{ id: "tickets:ambiguous", title: "safe", at: "now", kind: "note", source: "evidence" }} health={current} />);
  expect(screen.getByText(/Source freshness unknown/)).toBeVisible();
});

it("406-17 clock-only expiry refreshes a visible notice and cleans up", async () => {
  vi.useFakeTimers();
  const fetch = vi.spyOn(api, "feedHealth").mockResolvedValueOnce(current).mockResolvedValue({ ...current, status: "stale", next_expiry: null });
  const view = render(<LiveNotice />);
  await act(async () => { await Promise.resolve(); });
  expect(fetch).toHaveBeenCalledTimes(1);
  await act(async () => { await vi.advanceTimersByTimeAsync(12000); });
  expect(fetch).toHaveBeenCalledTimes(2);
  expect(screen.getByRole("region")).toHaveTextContent("need a fresh pull");
  view.unmount();
  expect(vi.getTimerCount()).toBe(0);
});

it("406-17 hidden views pause and recheck immediately on visibility return", async () => {
  vi.useFakeTimers();
  let visible = "hidden";
  vi.spyOn(document, "visibilityState", "get").mockImplementation(() => visible as DocumentVisibilityState);
  const fetch = vi.spyOn(api, "feedHealth").mockResolvedValue(current);
  const view = render(<LiveNotice />);
  await act(async () => { await Promise.resolve(); });
  await act(async () => { await vi.advanceTimersByTimeAsync(120000); });
  expect(fetch).toHaveBeenCalledTimes(1);
  visible = "visible";
  await act(async () => { document.dispatchEvent(new Event("visibilitychange")); await Promise.resolve(); });
  expect(fetch).toHaveBeenCalledTimes(2);
  view.unmount();
  expect(vi.getTimerCount()).toBe(0);
});

it("keeps the refresh failure above a cached healthy answer while retrying", () => {
  render(<FeedHealthNotice data={current} error="synthetic detail" loading onRetry={() => {}} />);
  expect(screen.getByRole("alert")).toHaveTextContent("Could not load work source health");
  expect(screen.getByRole("button", { name: "Retrying…" })).toHaveAttribute("aria-disabled", "true");
  expect(screen.queryByText("Work sources are current.")).toBeNull();
});

it("855-4 a failed refresh labels the last answer, names the refresh error, and recovers without a write", async () => {
  vi.useFakeTimers();
  const fetch = vi.spyOn(api, "feedHealth").mockResolvedValueOnce(current).mockRejectedValueOnce(new Error("synthetic unavailable")).mockResolvedValue({ ...current, status: "stale", next_expiry: null });
  render(<LiveNotice />);
  await act(async () => { await Promise.resolve(); });
  await act(async () => { await vi.advanceTimersByTimeAsync(12000); });
  const region = screen.getByRole("region", { name: "Work source health" });
  expect(region).not.toHaveTextContent("Work sources are current.");
  expect(region).not.toHaveTextContent("freshness is unknown");
  expect(screen.getByRole("alert")).toHaveTextContent("Could not load work source health");
  expect(screen.getByRole("alert")).toHaveTextContent("synthetic unavailable");
  expect(screen.getByRole("alert")).toHaveTextContent("Fix:");
  expect(region).toHaveTextContent("Last known");
  expect(region).toHaveTextContent("1 of 1 required sources");
  expect(screen.getByRole("button", { name: "Retry" })).toBeInTheDocument();
  await act(async () => { await vi.advanceTimersByTimeAsync(60000); });
  expect(fetch).toHaveBeenCalledTimes(3);
  expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  expect(region).toHaveTextContent("need a fresh pull");
});

it("keeps both Slack failures after removing a workspace and shares one pull per warning", () => {
  const pull = "Run `careerbrew work feed pull`";
  const sources = ["slack connector", "slack connector 2"].map((name, index) => ({
    ...current.sources[0], name, health: "error" as const,
    note: `Read only in part since 0${index + 8}:00 UTC. Threads stopped (token_expired). ${pull}.`,
  }));
  const data: FeedHealth = { ...current, status: "error", reason: "connector-gap", sources };
  const { rerender } = render(<FeedHealthNotice data={data} />);
  const warning = screen.getByRole("region", { name: "Work source health" });
  function check(expected: string) {
    expect(warning).toHaveTextContent("08:00 UTC");
    expect(warning).toHaveTextContent("09:00 UTC");
    expect(warning.textContent?.match(/careerbrew work feed pull/g)).toHaveLength(1);
    expect(warning).toHaveTextContent(expected);
  }
  check(pull + ".");
  const limited = { ...sources[1], note: "Read only in part since 09:00 UTC. Threads stopped (ratelimited). " + pull + " again later." };
  for (const rows of [[sources[0], limited], [limited, sources[0]]]) {
    rerender(<FeedHealthNotice data={{ ...data, sources: rows }} />);
    check(pull + " again later.");
  }
});

it("keeps both failed Outlook feeds and shows one repair across the view", () => {
  const sources = ["outlook connector", "outlook connector 2"].map((name, index) => ({
    ...current.sources[0], name, health: "error" as const,
    note: "could not be read since day " + (index + 1) + ". Run `careerbrew connect outlook`.",
  }));
  const data: FeedHealth = { ...current, status: "error", reason: "connector-gap", sources };
  const { rerender } = render(<FeedHealthNotice data={data} />);
  expect(screen.getAllByText(/could not be read since/)).toHaveLength(2);
  expect(screen.getAllByText(/careerbrew connect outlook/)).toHaveLength(1);
  rerender(<FeedHealthNotice data={data} outlookStepShown />);
  expect(screen.getAllByText(/could not be read since/)).toHaveLength(2);
  expect(screen.queryByText(/careerbrew connect outlook/)).toBeNull();
});

it("keeps the two feed failures with one safe settings instruction", () => {
  const sources = ["outlook connector", "outlook connector 2"].map((name, index) => ({
    ...current.sources[0], name, health: "error" as const,
    note: "could not be read since day " + (index + 1) + ". Renew the failed Outlook sign-in in your work feed settings.",
  }));
  const data: FeedHealth = { ...current, status: "error", reason: "connector-gap", sources };
  const { rerender } = render(<FeedHealthNotice data={data} />);
  expect(screen.getAllByText(/work feed settings/)).toHaveLength(1);
  rerender(<FeedHealthNotice data={data} outlookStepShown="feed" />);
  expect(screen.getAllByText(/could not be read since/)).toHaveLength(2);
  expect(screen.queryByText(/work feed settings/)).toBeNull();
});
