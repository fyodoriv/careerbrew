import { cleanup, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, expect, it, vi } from "vitest";
import { api, ApiError, pairDesktop, signIn } from "../api";
import { DesktopSignIn } from "./DesktopSignIn";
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

it("shows a code to a signed-out tab and keeps the app closed", async () => {
  vi.mocked(signIn).mockResolvedValue("signed-out");
  vi.mocked(pairDesktop).mockResolvedValue({ code: "0123456789" });
  render(<DesktopSignIn><p>the app</p></DesktopSignIn>);
  expect(await screen.findByText("0123456789")).toBeTruthy();
  expect(screen.queryByText("the app")).toBeNull();
  expect(vi.mocked(pairDesktop).mock.calls[0][0]).toMatch(/^[a-f0-9]{64}$/);
});

it("opens the app for a signed-in browser without pairing", async () => {
  vi.mocked(signIn).mockResolvedValue("ok");
  vi.mocked(pairDesktop).mockClear();
  render(<DesktopSignIn><p>the app</p></DesktopSignIn>);
  expect(await screen.findByText("the app")).toBeTruthy();
  expect(pairDesktop).not.toHaveBeenCalled();
});

it("accepts a normal sign-in link while the same tab is waiting for approval", async () => {
  vi.mocked(signIn).mockResolvedValue("signed-out");
  vi.mocked(pairDesktop).mockResolvedValue({ code: "0123456789" });
  render(<DesktopSignIn><p>the app</p></DesktopSignIn>);
  await screen.findByText("0123456789");
  window.location.hash = "#/today&token=synthetic-link";
  expect(await screen.findByText("the app")).toBeTruthy();
  expect(window.location.hash).toBe("#/today");
  expect(screen.queryByText("0123456789")).toBeNull();
});
