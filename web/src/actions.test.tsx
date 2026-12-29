import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import { ActionsView } from "./actions";

const catalog = {
  actions: [
    { name: "config.set", command: "careerbrew config set", help: "validate and save a setting", ui: true, terminal_only: null, confirm: null,
      args: [{ name: "key", flag: null, kind: "text", choices: null, required: true, many: false, help: "", default: null }, { name: "value", flag: null, kind: "text", choices: null, required: true, many: false, help: "", default: null }] },
    { name: "day.question.add", command: "careerbrew day question add", help: "add a question", ui: true, terminal_only: null, confirm: null,
      args: [{ name: "text", flag: null, kind: "text", choices: null, required: true, many: false, help: "", default: null }, { name: "option", flag: "--option", kind: "text", choices: null, required: false, many: true, help: "", default: null }] },
    { name: "machine.set", command: "careerbrew machine set", help: "set the role", ui: true, terminal_only: null, confirm: "changes this machine's role",
      args: [{ name: "role", flag: null, kind: "choice", choices: ["personal", "corporate"], required: true, many: false, help: "", default: null }] },
    { name: "secret.set", command: "careerbrew secret set", help: "hidden prompt", ui: false, terminal_only: "the secret goes to a hidden prompt", confirm: null, args: [] },
  ],
};

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

describe("Actions view", () => {
  it.each([
    ["checkup", 1, "pass  files\nFAIL  settings  -> restore /sample/local.yaml\ncheckup: 1/2 passed", "checkup: 1/2 passed"],
    ["work.task", 2, "error: hours must be a number from 0.05 to 200", "hours must be a number from 0.05 to 200"],
    ["work.task", 2, "error: the title is empty", "the title is empty"],
  ] as const)("keeps the reason or report for %s (#3275)", async (name, exit, output, reason) => {
    const actions = [{ ...catalog.actions[0], name, args: [] }];
    vi.stubGlobal("fetch", vi.fn(async (_url: string, init?: RequestInit) => Response.json(init?.method === "POST"
      ? { action: name, argv: [], exit, output } : { actions })));
    render(<ActionsView name={name} />);
    fireEvent.click(await screen.findByRole("button", { name: "Run" }));
    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent(reason);
    expect(alert).not.toHaveTextContent("/sample");
    if (exit === 1) expect(alert).toHaveTextContent("FAIL settings -> restore");
  });

  it.each(["", "Traceback (most recent call last)", "error: Retry.\nprivate marker"])("hides failed command output and arguments (#3275): %s", async (output) => {
    const failed = { action: "config.set", argv: ["synthetic argument"], exit: 2, output };
    vi.stubGlobal("fetch", vi.fn(async (_url: string, init?: RequestInit) => Response.json(init?.method === "POST" ? failed : catalog)));
    render(<ActionsView name="config.set" />);
    fireEvent.click(await screen.findByRole("button", { name: "Run" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("config set failed. Check the settings before trying again.");
    expect(document.body).not.toHaveTextContent(/synthetic argument|Traceback|sample\/input|private marker|exit 2/);
  });
  it("removes only the private part of a validation error from an older server", async () => {
    const failed = { action: "config.set", argv: ["synthetic argument"], exit: 2, output: "error: synthetic argument is invalid. Check /sample/input" };
    vi.stubGlobal("fetch", vi.fn(async (_url: string, init?: RequestInit) => Response.json(init?.method === "POST" ? failed : catalog)));
    render(<ActionsView name="config.set" />);
    fireEvent.click(await screen.findByRole("button", { name: "Run" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("[value] is invalid. Check [path]");
    expect(document.body).not.toHaveTextContent(/synthetic argument|sample\/input/);
  });

  it("shows the connector name and keeps its command value", async () => {
    const args = [{ name: "kind", name_label: "Kind", kind: "choice", choices: ["pagerduty"], choices_labels: { pagerduty: "PagerDuty" } }];
    const actions = [{ ...catalog.actions[0], name: "connect", name_label: "Connect", args }];
    vi.stubGlobal("fetch", vi.fn(async () => new Response(JSON.stringify({ actions }))));
    render(<ActionsView />);
    fireEvent.click(await screen.findByRole("button", { name: "Connect" }));
    expect(await screen.findByRole("option", { name: "PagerDuty" })).toHaveValue("pagerduty");
  });

  it("builds a form per action, runs it, asks to confirm, and points terminal-only actions to the terminal", async () => {
    const posts: { url: string; body: string }[] = [];
    vi.stubGlobal("fetch", vi.fn((url: string, init?: RequestInit) => {
      if (init?.method === "POST") posts.push({ url: String(url), body: String(init.body) });
      const out = init?.method === "POST" ? { action: "config.set", argv: ["careerbrew", "config", "set", "work_end", "18:00"], exit: 0, output: "work_end = 18:00 (saved to settings.yaml)" } : catalog;
      return Promise.resolve(new Response(JSON.stringify(out), { status: 200 }));
    }));
    render(<ActionsView />);
    fireEvent.click(await screen.findByRole("button", { name: "config.set" }));
    fireEvent.change(screen.getByLabelText("key"), { target: { value: "work_end" } });
    fireEvent.change(screen.getByLabelText("value"), { target: { value: "18:00" } });
    fireEvent.click(screen.getByRole("button", { name: "Run" }));
    expect(await screen.findByText("work_end = 18:00 (saved to settings.yaml)")).toBeInTheDocument();
    expect(screen.queryByRole("alert")).toBeNull();
    expect(JSON.parse(posts[0].body)).toEqual({ values: { key: "work_end", value: "18:00" }, confirm: false });
    fireEvent.click(screen.getByRole("button", { name: "machine.set" }));
    expect(screen.getByRole("button", { name: "Run" })).toBeDisabled();
    fireEvent.click(screen.getByLabelText(/I understand/));
    expect(screen.getByRole("button", { name: "Run" })).toBeEnabled();
    const role = screen.getByRole("combobox", { name: "role" });
    expect(role).toBeRequired();
    expect(role.closest("label")).toHaveTextContent(/^role \(required\)/);
    fireEvent.click(screen.getByRole("button", { name: "secret.set" }));
    expect(screen.getByText(/Terminal only/)).toHaveTextContent("careerbrew secret set");
  });

  it("sends no value for a field that was typed and erased (#1793)", async () => {
    const posts: string[] = [];
    vi.stubGlobal("fetch", vi.fn((_url: string, init?: RequestInit) => {
      if (init?.method === "POST") posts.push(String(init.body));
      const out = init?.method === "POST" ? { action: "config.set", argv: [], exit: 0, output: "saved" } : catalog;
      return Promise.resolve(new Response(JSON.stringify(out)));
    }));
    render(<ActionsView name="config.set" />);
    const value = await screen.findByLabelText("value");
    fireEvent.change(screen.getByLabelText("key"), { target: { value: "work_end" } });
    fireEvent.change(value, { target: { value: "18:00" } });
    fireEvent.change(value, { target: { value: "" } });
    fireEvent.submit(screen.getByRole("form", { name: "Run config.set" }));
    expect(await screen.findByText("saved")).toBeInTheDocument();
    expect(JSON.parse(posts[0])).toEqual({ values: { key: "work_end" }, confirm: false });
  });

  it("announces a nonzero exit and keeps a safe repair visible (#853)", async () => {
    const failed = { action: "config.set", argv: ["careerbrew", "config", "set"], exit: 1, output: "error: Invalid setting. Choose a listed value." };
    vi.stubGlobal("fetch", vi.fn((_url: string, init?: RequestInit) =>
      Promise.resolve(new Response(JSON.stringify(init?.method === "POST" ? failed : catalog)))));
    render(<ActionsView name="config.set" />);
    fireEvent.click(await screen.findByRole("button", { name: "Run" }));
    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent("Invalid setting. Choose a listed value.");
    expect(alert).not.toHaveTextContent("exit 1");
    expect(alert).toHaveClass("error");
  });

  it("clears the confirm tick after each run, so a second send needs a new tick (#845)", async () => {
    const posts: string[] = [];
    let fail = false;
    vi.stubGlobal("fetch", vi.fn((_url: string, init?: RequestInit) => {
      if (init?.method !== "POST") return Promise.resolve(new Response(JSON.stringify(catalog), { status: 200 }));
      posts.push(String(init.body));
      if (fail) return Promise.resolve(new Response(JSON.stringify({ error: "role not saved" }), { status: 500 }));
      return Promise.resolve(new Response(JSON.stringify({ action: "machine.set", argv: ["careerbrew", "machine", "set", "personal", "--yes"], exit: 0, output: "role = personal" }), { status: 200 }));
    }));
    render(<ActionsView />);
    fireEvent.click(await screen.findByRole("button", { name: "machine.set" }));
    fireEvent.change(screen.getByLabelText("role"), { target: { value: "personal" } });
    fireEvent.click(screen.getByLabelText(/I understand/));
    fireEvent.click(screen.getByRole("button", { name: "Run" }));
    expect(await screen.findByText("role = personal")).toBeInTheDocument();
    expect(JSON.parse(posts[0]).confirm).toBe(true);
    expect(screen.getByLabelText(/I understand/)).not.toBeChecked();
    expect(screen.getByRole("button", { name: "Run" })).toBeDisabled();
    // A submit that skips the disabled Run button must not send again.
    fireEvent.submit(screen.getByRole("form", { name: "Run machine.set" }));
    expect(posts).toHaveLength(1);
    // A failed run clears the tick too.
    fail = true;
    fireEvent.click(screen.getByLabelText(/I understand/));
    fireEvent.click(screen.getByRole("button", { name: "Run" }));
    expect(await screen.findByRole("alert")).toBeInTheDocument();
    expect(screen.queryByText("role = personal")).toBeNull();
    expect(posts).toHaveLength(2);
    expect(screen.getByLabelText(/I understand/)).not.toBeChecked();
    expect(screen.getByRole("button", { name: "Run" })).toBeDisabled();
  });

  it("keeps raw text while typing a list field and splits on commas only at submit (#843)", async () => {
    const user = userEvent.setup();
    const posts: string[] = [];
    vi.stubGlobal("fetch", vi.fn((_url: string, init?: RequestInit) => {
      if (init?.method !== "POST") return Promise.resolve(new Response(JSON.stringify(catalog), { status: 200 }));
      posts.push(String(init.body));
      return Promise.resolve(new Response(JSON.stringify({ action: "day.question.add", argv: [], exit: 0, output: "question added" }), { status: 200 }));
    }));
    render(<ActionsView />);
    await user.click(await screen.findByRole("button", { name: "day.question.add" }));
    await user.type(screen.getByLabelText("text"), "Ship now?");
    const option = screen.getByLabelText("option");
    await user.type(option, "Ship today, Wait");
    expect(option).toHaveValue("Ship today, Wait");
    await user.click(screen.getByRole("button", { name: "Run" }));
    expect(await screen.findByText("question added")).toBeInTheDocument();
    expect(JSON.parse(posts[0])).toEqual({ values: { text: "Ship now?", option: ["Ship today", "Wait"] }, confirm: false });
  });

  it("offers one input per item with add and remove, so a list value can contain a comma (#843)", async () => {
    const user = userEvent.setup();
    const posts: string[] = [];
    vi.stubGlobal("fetch", vi.fn((_url: string, init?: RequestInit) => {
      if (init?.method !== "POST") return Promise.resolve(new Response(JSON.stringify(catalog), { status: 200 }));
      posts.push(String(init.body));
      return Promise.resolve(new Response(JSON.stringify({ action: "day.question.add", argv: [], exit: 0, output: "question added" }), { status: 200 }));
    }));
    render(<ActionsView />);
    await user.click(await screen.findByRole("button", { name: "day.question.add" }));
    await user.type(screen.getByLabelText("text"), "Ship now?");
    await user.click(screen.getByRole("button", { name: "Add option" }));
    await user.type(screen.getByLabelText("option 1"), "Ship, today");
    await user.type(screen.getByLabelText("option 2"), "Wait");
    await user.click(screen.getByRole("button", { name: "Add option" }));
    await user.type(screen.getByLabelText("option 3"), "Dropped");
    await user.click(screen.getByRole("button", { name: "Remove option 3" }));
    expect(screen.queryByLabelText("option 3")).not.toBeInTheDocument();
    expect(screen.getByLabelText("option 1")).toHaveValue("Ship, today");
    await user.click(screen.getByRole("button", { name: "Run" }));
    expect(await screen.findByText("question added")).toBeInTheDocument();
    expect(JSON.parse(posts[0])).toEqual({ values: { text: "Ship now?", option: ["Ship, today", "Wait"] }, confirm: false });
  });

  it("accepts decimals such as 1.5 in number fields while int fields still refuse them (#844)", async () => {
    const numberCatalog = {
      actions: [
        { name: "work.done", command: "careerbrew work done", help: "mark a task done with actual hours", ui: true, terminal_only: null, confirm: null,
          args: [{ name: "id", flag: null, kind: "text", choices: null, required: true, many: false, help: "", default: null }, { name: "hours", flag: null, kind: "number", choices: null, required: true, many: false, help: "", default: null }] },
        { name: "cards.next", command: "careerbrew cards next", help: "show due cards", ui: true, terminal_only: null, confirm: null,
          args: [{ name: "count", flag: "--count", kind: "int", choices: null, required: false, many: false, help: "", default: null }] },
      ],
    };
    const posts: { url: string; body: string }[] = [];
    vi.stubGlobal("fetch", vi.fn((url: string, init?: RequestInit) => {
      if (init?.method === "POST") posts.push({ url: String(url), body: String(init.body) });
      const out = init?.method === "POST" ? { action: "work.done", argv: ["careerbrew", "work", "done", "task-1", "1.5"], exit: 0, output: "logged 1.5h" } : numberCatalog;
      return Promise.resolve(new Response(JSON.stringify(out), { status: 200 }));
    }));
    render(<ActionsView />);
    fireEvent.click(await screen.findByRole("button", { name: "work.done" }));
    const form = screen.getByRole("form", { name: "Run work.done" });
    const hours = screen.getByLabelText("hours") as HTMLInputElement;
    expect(hours).toHaveAttribute("type", "number");
    expect(hours).toHaveAttribute("step", "any");
    expect(hours).toHaveAttribute("inputmode", "decimal");
    fireEvent.change(screen.getByLabelText("id"), { target: { value: "task-1" } });
    fireEvent.change(hours, { target: { value: "1.5" } });
    expect(hours.validity.stepMismatch).toBe(false);
    expect(form.checkValidity()).toBe(true);
    fireEvent.click(screen.getByRole("button", { name: "Run" }));
    expect(await screen.findByText("logged 1.5h")).toBeInTheDocument();
    expect(posts).toHaveLength(1);
    expect(posts[0].url).toBe("/api/actions/work.done");
    expect(JSON.parse(posts[0].body)).toEqual({ values: { id: "task-1", hours: "1.5" }, confirm: false });

    fireEvent.click(screen.getByRole("button", { name: "cards.next" }));
    const intForm = screen.getByRole("form", { name: "Run cards.next" });
    const count = screen.getByLabelText("count") as HTMLInputElement;
    expect(count).toHaveAttribute("type", "number");
    expect(count).toHaveAttribute("step", "1");
    expect(count).not.toHaveAttribute("inputmode", "decimal");
    count.value = "1.5";
    expect(count.validity.stepMismatch).toBe(true);
    expect(count.checkValidity()).toBe(false);
    expect(intForm.checkValidity()).toBe(false);
  });

  it("shows the form of a new action address while the view is open (#3089)", async () => {
    vi.stubGlobal("fetch", vi.fn(() => Promise.resolve(new Response(JSON.stringify(catalog)))));
    const view = render(<ActionsView />);
    await screen.findByRole("button", { name: "config.set" });
    view.rerender(<ActionsView name="config.set" />);
    expect(screen.getByRole("form", { name: "Run config.set" })).toBeInTheDocument();
    view.rerender(<ActionsView name="machine.set" />);
    expect(screen.getByRole("form", { name: "Run machine.set" })).toBeInTheDocument();
    view.rerender(<ActionsView />);
    expect(screen.queryByRole("form")).toBeNull();
  });
});
