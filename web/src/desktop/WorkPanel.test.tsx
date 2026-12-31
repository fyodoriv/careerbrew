import { act, cleanup, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import App from "../App";
import { api, ApiError, pairDesktop, signIn, SIGNED_OUT_EVENT } from "../api";
import { capturePanel } from "./panel";
import { InterviewVim, WorkSessions } from "./WorkPanel";

vi.mock("../api", async original => ({
  ...(await original<typeof import("../api")>()), signIn: vi.fn(), pairDesktop: vi.fn(),
}));

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  sessionStorage.clear();
});

it("moves the project that needs you up and keeps its workers under it", async () => {
  vi.spyOn(api, "desktopSessions").mockResolvedValue({ rows: [
    { key: "1", label: "Quiet", host: "codex", attention: "done" },
    { key: "2", label: "Build", host: "orca", attention: "working" },
    { key: "3", parent: "2", label: "Review", attention: "now" },
  ] });
  const focus = vi.spyOn(api, "desktopFocus").mockResolvedValue({ message: "Opened." });
  render(<WorkSessions />);
  const items = await screen.findAllByRole("listitem");
  expect(items.map(item => item.textContent)).toEqual([
    "Build Working · Orca", "Review Needs you", "Quiet Idle · Codex",
  ]);
  expect(screen.queryByRole("button", { name: "Review" })).toBeNull();
  await userEvent.click(screen.getByRole("button", { name: "Build" }));
  expect(focus).toHaveBeenCalledWith("2");
  expect(await screen.findByText("Opened.")).toBeTruthy();
});

it("says how to connect when no daemon answers", async () => {
  vi.spyOn(api, "desktopSessions").mockRejectedValue(new ApiError(404, "no desktop panel"));
  render(<WorkSessions />);
  expect(await screen.findByText("Run /work in your desktop app to see sessions here.")).toBeTruthy();
});

it("sends this window's key and shows a returned command once", async () => {
  capturePanel("#/today?panel=" + "a".repeat(32));
  const vim = vi.spyOn(api, "desktopVim").mockResolvedValue({ message: "In this app’s terminal, run edit x", command: "edit x" });
  render(<InterviewVim />);
  await userEvent.click(screen.getByRole("button", { name: "Practice in Interview Vim" }));
  expect(vim).toHaveBeenCalledWith("a".repeat(32));
  expect(await screen.findByText("In this app’s terminal, run this:")).toBeTruthy();
  expect(screen.getAllByText("edit x")).toHaveLength(1);
});

it("accepts only a well-formed window key", () => {
  expect(capturePanel("#/today?panel=../x")).toBe("");
  expect(capturePanel("#/today?panel=" + "b".repeat(33))).toBe("");
});

describe("panel sign-in", () => {
  const external = () => screen.queryByRole("button", { name: /signed-in tab|usual sign-in/i });
  const gate = () => screen.queryByRole("heading", { name: "Approve this panel" });
  const wait = (ms = 0) => act(() => vi.advanceTimersByTimeAsync(ms));
  const signOut = () => act(async () => { window.dispatchEvent(new Event(SIGNED_OUT_EVENT)); });
  const open = async () => { render(<App />); await wait(); };

  beforeEach(() => {
    vi.useFakeTimers();
    vi.mocked(signIn).mockReset().mockResolvedValue("signed-out");
    vi.mocked(pairDesktop).mockReset().mockResolvedValue({ code: "0123456789" });
    // Views behind the sign-in stay loading: these cases are about sign-in only.
    vi.stubGlobal("fetch", vi.fn(() => new Promise<Response>(() => {})));
    capturePanel("#/today?panel=" + "a".repeat(32));
  });
  afterEach(() => {
    cleanup();
    vi.useRealTimers();
    vi.unstubAllGlobals();
    window.history.replaceState(null, "", "/#/today");
  });

  it("shows a code to a signed-out tab, with no way out to another browser", async () => {
    await open();
    expect(screen.getByText("0123456789")).toBeVisible();
    expect(external()).toBeNull();
    expect(vi.mocked(pairDesktop).mock.calls[0][0]).toMatch(/^[a-f0-9]{64}$/);
  });

  it("pauses approval checks while hidden and checks once on return", async () => {
    let hidden = false;
    vi.spyOn(document, "hidden", "get").mockImplementation(() => hidden);
    await open();
    expect(pairDesktop).toHaveBeenCalledTimes(1);
    hidden = true;
    document.dispatchEvent(new Event("visibilitychange"));
    await wait(4500);
    expect(pairDesktop).toHaveBeenCalledTimes(1);
    hidden = false;
    document.dispatchEvent(new Event("visibilitychange"));
    await wait();
    expect(pairDesktop).toHaveBeenCalledTimes(2);
    await wait(1500);
    expect(pairDesktop).toHaveBeenCalledTimes(3);
  });

  it("opens the app from the cookie without pairing", async () => {
    vi.mocked(signIn).mockResolvedValue("ok");
    await open();
    expect(gate()).toBeNull();
    expect(pairDesktop).not.toHaveBeenCalled();
  });

  it("shows a fresh code in the same tab after the sign-in expires", async () => {
    vi.mocked(signIn).mockResolvedValueOnce("ok");
    await open();
    expect(gate()).toBeNull();
    await signOut();
    await wait();
    expect(screen.getByText("0123456789")).toBeVisible();
    expect(external()).toBeNull();
  });

  it("replaces an expired code with the next one", async () => {
    vi.mocked(pairDesktop).mockResolvedValueOnce({ code: "aaaaaaaaaa" });
    await open();
    expect(screen.getByText("aaaaaaaaaa")).toBeVisible();
    await wait(1500);
    expect(screen.getByText("0123456789")).toBeVisible();
    expect(screen.queryByText("aaaaaaaaaa")).toBeNull();
  });

  it("opens the app once the owner approves, and pairs again after a rotation", async () => {
    vi.mocked(pairDesktop).mockImplementationOnce(async () => {
      sessionStorage.setItem("careerbrew-token", "synthetic-paired");
      return "ready";
    });
    await open();
    expect(gate()).toBeNull();
    await signOut();
    await wait();
    expect(screen.getByText("0123456789")).toBeVisible();
  });

  it.each([
    ["a failed request", () => vi.mocked(pairDesktop).mockRejectedValueOnce(new TypeError("synthetic"))],
    ["an unavailable daemon", () => vi.mocked(pairDesktop).mockResolvedValueOnce("unavailable")],
  ])("retries after %s", async (_name, fail) => {
    fail();
    await open();
    expect(external()).toBeNull();
    await wait(1500);
    expect(screen.getByText("0123456789")).toBeVisible();
  });

  it("stops after bounded retries and checks again on request", async () => {
    vi.mocked(pairDesktop).mockResolvedValue("unavailable");
    await open();
    await wait(1500 + 3000 + 6000);
    expect(screen.getByRole("alert")).toHaveTextContent("No code yet");
    await wait(60_000);
    expect(pairDesktop).toHaveBeenCalledTimes(4);
    expect(external()).toBeNull();
    vi.mocked(pairDesktop).mockResolvedValue({ code: "0123456789" });
    await act(async () => { screen.getByRole("button", { name: "Check again" }).click(); });
    await wait();
    expect(screen.getByText("0123456789")).toBeVisible();
  });

  it("recovers offline inside the same work chat", async () => {
    vi.mocked(signIn).mockResolvedValue("offline");
    await open();
    expect(document.body).not.toHaveTextContent("careerbrew open");
    expect(document.body).toHaveTextContent("/work");
    expect(external()).toBeNull();
  });

  it("ignores a late refusal when a new link has already signed the panel in", async () => {
    await open();
    let refuse!: () => void;
    vi.mocked(signIn).mockReturnValueOnce(new Promise(resolve => { refuse = () => resolve("signed-out"); }));
    await act(async () => { screen.getByRole("button", { name: "Check again" }).click(); });
    await act(async () => {
      window.location.hash = "#/today&token=synthetic-link";
      window.dispatchEvent(new HashChangeEvent("hashchange"));
    });
    expect(gate()).toBeNull();
    await act(async () => { refuse(); });
    expect(gate()).toBeNull();
  });

  it("opens from the cookie on a recheck, after another tab signed in", async () => {
    await open();
    vi.mocked(signIn).mockResolvedValue("ok");
    await act(async () => { screen.getByRole("button", { name: "Check again" }).click(); });
    await wait();
    expect(gate()).toBeNull();
  });

  it("accepts a sign-in link while the same tab is waiting for approval", async () => {
    await open();
    await act(async () => {
      window.location.hash = "#/today&token=synthetic-link";
      window.dispatchEvent(new HashChangeEvent("hashchange"));
    });
    expect(gate()).toBeNull();
    expect(window.location.hash).toBe("#/today");
  });
});
