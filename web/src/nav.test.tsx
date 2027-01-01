import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { Decision, Disclosure } from "./disclosure";
import { BackLink, DetailNav, PanelNav } from "./nav";

afterEach(() => {
  cleanup();
  window.location.hash = "";
  localStorage.clear();
});

describe("the one panel's navigation (US-124)", () => {
  const menuButton = () => screen.getByRole("button", { name: "History, tools and settings" });

  it("keeps history, tools and settings behind the menu; Escape closes it and returns focus", async () => {
    render(<PanelNav current="today" role="personal" />);
    expect(within(screen.getByRole("navigation", { name: "Views" })).getAllByRole("link").map((l) => l.textContent)).toEqual(["Today", "Jobs", "Practice"]);
    fireEvent.click(menuButton());
    expect(menuButton()).toHaveAttribute("aria-expanded", "true");
    expect(screen.getByRole("link", { name: "Setup" })).toHaveAttribute("href", "#/setup");
    fireEvent.keyDown(document, { key: "Escape" });
    await waitFor(() => expect(screen.queryByRole("link", { name: "Setup" })).toBeNull());
    expect(menuButton()).toHaveFocus();
  });

  it("closes the menu on a press outside it", async () => {
    render(<><PanelNav current="today" role="personal" /><p>Outside</p></>);
    fireEvent.click(menuButton());
    fireEvent.pointerDown(screen.getByText("Outside"));
    await waitFor(() => expect(menuButton()).toHaveAttribute("aria-expanded", "false"));
  });

  it("marks the tab of a detail page and leads back to it", () => {
    render(<><PanelNav current="interviews" role="personal" /><BackLink current="interviews" /></>);
    expect(screen.getByRole("link", { name: "Jobs" })).toHaveAttribute("aria-current", "true");
    expect(screen.getByRole("link", { name: "← Back to Jobs" })).toHaveAttribute("href", "#/jobs");
  });

  it("shows Today and Practice on a corporate machine, without job-hunt pages", () => {
    render(<><PanelNav current="today" role="corporate" /><DetailNav home="jobs" role="corporate" /><DetailNav home="practice" role="corporate" /></>);
    expect(screen.getAllByRole("link", { name: /^(Today|Jobs|Practice)$/ }).map((l) => l.textContent)).toEqual(["Today", "Practice"]);
    expect(screen.queryByRole("navigation", { name: "More in Practice" })).toBeNull();
    expect(screen.queryByRole("navigation", { name: "More in Jobs" })).toBeNull();
  });
});

describe("a decision block", () => {
  it("folds to one line when nothing waits, and keeps its content when it fills or empties", () => {
    const block = (empty: boolean) => <Decision label="Questions" empty={empty}><input aria-label="Answer" /></Decision>;
    const { container, rerender } = render(block(false));
    const details = container.querySelector("details")!;
    fireEvent.change(screen.getByLabelText("Answer"), { target: { value: "draft" } });
    expect(details).toHaveAttribute("open");
    rerender(block(true));
    expect(details).not.toHaveAttribute("open");
    expect(screen.getByText("Questions: nothing waiting")).toBeInTheDocument();
    expect(screen.getByLabelText("Answer")).toHaveValue("draft");
  });
});

describe("a decision block in the desktop panel", () => {
  const preview = { count: 25, items: [{ key: "1", text: "Synthetic ask" }] };
  const block = (props: { alert?: boolean }) => (
    <Decision label="Open asks" empty={false} preview={preview} lists={["open-asks"]} {...props}><input aria-label="Answer" /></Decision>
  );

  it("folds to a count and the first items, and opens for an error", () => {
    const { container, rerender } = render(block({}));
    const details = container.querySelector("details")!;
    expect(details).not.toHaveAttribute("open");
    expect(screen.getByText("Open asks (25)")).toBeInTheDocument();
    expect(screen.getByText("Synthetic ask")).toBeInTheDocument();
    rerender(block({ alert: true }));
    expect(details).toHaveAttribute("open");
  });

  it("opens for a link to a page of its list", () => {
    window.location.hash = "#/today?open-asks=2";
    const { container } = render(block({}));
    expect(container.querySelector("details")).toHaveAttribute("open");
  });
});

describe("Today's sections", () => {
  beforeEach(() => localStorage.removeItem("careerbrew-open"));
  it("read nothing until opened, stay open for the next visit, and keep what was typed", async () => {
    const read = vi.fn();
    const Body = () => { read(); return <input aria-label="Note" />; };
    const first = render(<Disclosure id="update" title="Daily update"><Body /></Disclosure>);
    expect(read).not.toHaveBeenCalled();
    const summary = screen.getByText("Daily update");
    fireEvent.click(summary);
    fireEvent.change(await screen.findByLabelText("Note"), { target: { value: "draft" } });
    fireEvent.click(summary);
    await waitFor(() => expect(localStorage.getItem("careerbrew-open")).toBe(""));
    expect(screen.getByLabelText("Note")).toHaveValue("draft");
    fireEvent.click(summary);
    await waitFor(() => expect(localStorage.getItem("careerbrew-open")).toBe("update"));
    first.unmount();
    render(<Disclosure id="update" title="Daily update"><Body /></Disclosure>);
    expect(screen.getByLabelText("Note")).toBeInTheDocument();
  });

  it("opens for a link to a page of a list inside, without saving that as a choice", () => {
    window.location.hash = "#/today?results=2";
    render(<Disclosure id="plan" title="Plan for today" lists={["results"]}><p>Results</p></Disclosure>);
    expect(screen.getByText("Results")).toBeInTheDocument();
    expect(localStorage.getItem("careerbrew-open")).toBeNull();
  });
});
