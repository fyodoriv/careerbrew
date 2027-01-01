import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { DashboardCopyBar, DayLog, EarlierDays, InboxBlock, PmCopyBar, PmUpdate, SettingsEditor } from "./daylog";
import { pmEdits, useDayLog } from "./useDayLog";
import { clearCache, markAllStale } from "./cache";

const view = {
  log: { day: "2026-10-19", tomorrow: "2026-10-20", done: { Shipped: ["Merged the invoice export"] }, planned: ["t002 Backfill old invoices"], blockers: [], questions: ["What was the impact of: invoice export?"], advice: [] },
  markdown: "",
  pm: { subject: "Daily update 2026-10-19", body: "Done today:\n- Merged the invoice export", to: "pm@example.com", via: "email" },
  inbox: [
    { id: "goal-1", type: "proposal", kind: "goal", text: "New goal: close the Technical design gap", status: "open" },
    { id: "impact-1", type: "question", kind: "impact", text: "What was the impact of: invoice export?", status: "open" },
  ],
  history: ["2026-10-19", "2026-10-18"],
};

it("marks both Today blocks fresh only after the current day log succeeds", async () => {
  clearCache();
  const releases: ((response: Response) => void)[] = [];
  vi.stubGlobal("fetch", vi.fn((url: string) => String(url).endsWith("/api/daylog")
    ? new Promise<Response>(resolve => { releases.push(resolve); })
    : Promise.resolve(new Response(JSON.stringify(view), { status: 200 }))));
  const { container } = render(<DayLogPanel withCopy />);
  const markers = () => [container.querySelector('[data-block="copy-update"]'), container.querySelector('[data-block="pm-update"]')];
  await waitFor(() => expect(releases).toHaveLength(1));
  expect(markers().map(node => node?.getAttribute("data-daylog-fresh"))).toEqual(["false", "false"]);
  act(() => { window.dispatchEvent(new Event("careerbrew:changed")); });
  await waitFor(() => expect(releases).toHaveLength(2));
  await act(async () => { releases[0](new Response(JSON.stringify(view), { status: 200 })); });
  expect(markers().map(node => node?.getAttribute("data-daylog-fresh"))).toEqual(["false", "false"]);
  await act(async () => { releases[1](new Response(JSON.stringify(view), { status: 200 })); });
  await waitFor(() => expect(markers().map(node => node?.getAttribute("data-daylog-fresh"))).toEqual(["true", "true"]));
  clearCache();
});

it("does not mark a failed Day log load fresh", () => {
  const data = view as unknown as Parameters<typeof PmUpdate>[0]["log"]["data"];
  const { container } = render(<PmUpdate log={{ data, error: "Synthetic failure", loading: false, cached: null, reload: () => {} }} />);
  expect(container.querySelector('[data-block="pm-update"]')).toHaveAttribute("data-daylog-fresh", "false");
});

// Today's day-log blocks (issue #146), in Today's order, on their shared reads.
function DayLogPanel({ withCopy = false }: { withCopy?: boolean }) {
  const day = useDayLog();
  return (
    <>
      {withCopy && <PmCopyBar log={day.log} />}
      <PmUpdate log={day.log} />
      <InboxBlock type="question" items={day.items} onDone={day.onDone} />
      <InboxBlock type="proposal" items={day.items} onDone={day.onDone} />
      <DayLog log={day.log} />
      <EarlierDays log={day.log} />
    </>
  );
}

afterEach(async () => {
  // Let unmount saves start with this case's fetch stub before discarding its page state.
  await act(async () => { cleanup(); });
  vi.useRealTimers();
  vi.unstubAllGlobals();
  Reflect.deleteProperty(navigator, "clipboard");
});

function clipboard(writeText: (text: string) => Promise<void>) {
  const spy = vi.fn(writeText);
  Object.defineProperty(navigator, "clipboard", { value: { writeText: spy }, configurable: true });
  return spy;
}

describe("day log completions (#3375)", () => {
  const draft = "Other: next: Review notes.";
  const pm = { ...view.pm, via: "slack", to: "#updates", slack_configured: true, edited: true, body: "Ready", draft };
  const receipt = () => Response.json({ sent: { via: "slack", to: pm.to, ts: "1" } });

  afterEach(() => {
    vi.useRealTimers();
    clearCache();
  });

  it("restores and sends the generated draft after clearing a saved edit with Tab", async () => {
    clearCache();
    let edited = true;
    const sent: string[] = [];
    vi.stubGlobal("fetch", async (url: string, init?: RequestInit) => {
      if (url.endsWith("/pm/draft")) {
        edited = JSON.parse(String(init?.body)).text !== "";
        return Response.json({ saved: true, edited });
      }
      if (url.endsWith("/pm/send")) {
        sent.push(JSON.parse(String(init?.body)).text);
        return receipt();
      }
      return Response.json({ ...view, pm: edited ? pm : { ...pm, edited, body: draft } });
    });
    render(<DayLogPanel />);
    const box = await screen.findByDisplayValue("Ready");
    fireEvent.change(box, { target: { value: "" } });
    fireEvent.blur(box);
    await screen.findByText("Back to the generated draft.");
    await act(async () => { window.dispatchEvent(new Event("careerbrew:changed")); });
    fireEvent.click(screen.getByText("Send to Slack #updates"));
    await screen.findByText("Sent to #updates");
    expect.soft(sent).toEqual([`*${pm.subject}*\n${draft}`]);
    expect(box).toHaveValue(draft);
  });

  it("does not apply an eight-second Slack receipt to the next autosaved update", async () => {
    clearCache();
    let body = "Ready";
    const sends: unknown[] = [];
    vi.stubGlobal("fetch", async (url: string, init?: RequestInit) => {
      if (url.endsWith("/pm/send")) {
        sends.push(JSON.parse(String(init?.body)));
        await new Promise((resolve) => setTimeout(resolve, 8000));
        return receipt();
      }
      if (url.endsWith("/pm/draft")) {
        body = JSON.parse(String(init?.body)).text;
        return Response.json({ saved: true, edited: true });
      }
      return Response.json({ ...view, pm: { ...pm, body } });
    });
    render(<DayLogPanel />);
    const box = await screen.findByDisplayValue("Ready");
    vi.useFakeTimers();
    fireEvent.click(screen.getByText("Send to Slack #updates"));
    fireEvent.change(box, { target: { value: "Blocked" } });
    await act(async () => { await vi.advanceTimersByTimeAsync(800); });
    expect(body).toBe("Blocked");
    await act(async () => { window.dispatchEvent(new Event("careerbrew:changed")); });
    await act(async () => { await vi.advanceTimersByTimeAsync(7200); });
    expect(sends).toEqual([{ text: `*${pm.subject}*\nReady`, to: "#updates", again: false }]);
    expect(box).toHaveValue("Blocked");
    expect(screen.getByText("Changes not sent")).toBeInTheDocument();
    expect(screen.getByText("Send to Slack #updates")).toBeEnabled();
  });

  it("keeps the Dashboard heading but waits for the other tab's edit before copying", async () => {
    clearCache();
    const writes = clipboard(async () => {});
    vi.stubGlobal("fetch", async () => Response.json({ ...view, pm: { ...pm, body: "Blocked" } }));
    const dashboard = render(<DashboardCopyBar />);
    await screen.findByText("Monday, Oct 19");
    dashboard.unmount();
    markAllStale();
    let refresh!: () => void;
    vi.stubGlobal("fetch", () => new Promise<Response>((resolve) => {
      refresh = () => resolve(Response.json({ ...view, pm: { ...pm, body: "Fixed" } }));
    }));
    render(<DashboardCopyBar />);
    expect(screen.getByText("Monday, Oct 19")).toBeInTheDocument();
    const button = screen.getByText("Copy update");
    fireEvent.click(button);
    expect.soft(writes).not.toHaveBeenCalled();
    expect.soft(button).toBeDisabled();
    expect(screen.getByText("New data, refreshing…")).toBeInTheDocument();
    await act(async () => { refresh(); });
    expect(button).toBeEnabled();
    fireEvent.click(button);
    expect(writes).toHaveBeenCalledWith("Fixed");
  });

  it("keeps words added while an impact answer succeeds", async () => {
    clearCache();
    const writes = clipboard(async () => {});
    const posts: unknown[] = [];
    let finish!: () => void;
    let inbox = view.inbox;
    vi.stubGlobal("fetch", async (url: string, init?: RequestInit) => {
      if (url.endsWith("/impact-1/answer")) {
        posts.push(JSON.parse(String(init?.body)));
        await new Promise<void>((resolve) => { finish = resolve; });
        inbox = [];
      }
      return Response.json({ ...view, inbox });
    });
    render(<DayLogPanel />);
    const field = await screen.findByLabelText(/^Answer: /);
    fireEvent.change(field, { target: { value: "Cut load time" } });
    fireEvent.click(screen.getByText("Answer"));
    fireEvent.change(field, { target: { value: "Cut load time by half" } });
    await act(async () => { finish(); });
    expect(posts).toEqual([{ text: "Cut load time" }]);
    expect(field).not.toBeInTheDocument();
    fireEvent.click(screen.getByText("Copy answer"));
    expect(writes).toHaveBeenCalledWith("Cut load time by half");
  });
});

describe("daily log panel", () => {
  it("an empty plan for tomorrow says today's plan holds every open task, not that no task fits", async () => {
    const held = { ...view, log: { ...view.log, planned: [], today_holds: 2 } };
    vi.stubGlobal("fetch", vi.fn((url: string) => Promise.resolve(new Response(JSON.stringify(String(url).includes("/api/inbox") ? { inbox: [] } : held), { status: 200 }))));
    render(<DayLogPanel />);
    expect(await screen.findByText("Nothing left for Tue Oct 20: today's plan holds every open task.")).toBeInTheDocument();
    expect(screen.queryByText(/No task fits yet/)).toBeNull();
  });

  it.each([
    ["2026-10-19T12:00:00Z", "Sun Oct 18 09:00 added by user"],
    ["2027-01-01T12:00:00Z", "Sun Oct 18, 2026 09:00 added by user"],
  ])("opens a Plan row's details: link, project, why, related, history at %s", async (now, expectedHistory) => {
    vi.useFakeTimers({ toFake: ["Date"] });
    try {
      vi.setSystemTime(new Date(now));
      const detailed = { ...view, log: { ...view.log, details: { done: { Shipped: [] }, planned: [{ task: "t002", title: "Backfill old invoices", url: "https://jira.example.com/browse/PROJ-9", project: "billing", why: "Placed on the plan by score.", related: ["PROJ-9"], history: [{ at: "2026-10-18T09:00:00", event: "added by user" }] }] } } };
      vi.stubGlobal("fetch", vi.fn(() => Promise.resolve(new Response(JSON.stringify(detailed), { status: 200 }))));
      render(<DayLogPanel />);
      fireEvent.click(await screen.findByText("t002 Backfill old invoices"));
      expect(screen.getByRole("link", { name: "https://jira.example.com/browse/PROJ-9" })).toBeInTheDocument();
      expect(screen.getByText("billing")).toBeInTheDocument();
      expect(screen.getByText("PROJ-9")).toBeInTheDocument();
      expect(screen.getByText("added by user", { exact: false }).closest("li")).toHaveTextContent(expectedHistory);
    } finally {
      vi.useRealTimers();
    }
  });

  it("shows done and planned work, a PM draft to copy or send, and asks for approval", async () => {
    const calls: string[] = [];
    vi.stubGlobal("fetch", vi.fn((url: string) => { calls.push(String(url)); return Promise.resolve(new Response(JSON.stringify(view), { status: 200 })); }));
    render(<DayLogPanel />);
    expect(await screen.findByText("Merged the invoice export")).toBeInTheDocument();
    expect(screen.getByText("t002 Backfill old invoices")).toBeInTheDocument();
    const send = screen.getByRole("link", { name: "Email pm@example.com" });
    expect(send.getAttribute("href")).toMatch(/^mailto:pm%40example\.com\?subject=Daily%20update/);
    fireEvent.change(screen.getByLabelText("PM update"), { target: { value: "Edited update" } });
    expect(screen.getByRole("link", { name: "Email pm@example.com" }).getAttribute("href")).toContain("Edited%20update");
    fireEvent.click(screen.getByRole("button", { name: "Approve goal" }));
    await screen.findByText("Merged the invoice export");
    expect(calls.some((c) => c.endsWith("/api/inbox/goal-1/accept"))).toBe(true);
  });

  it("shows a newer live answer after an Accept, not the Accept's reply until the view unmounts (issue #847)", async () => {
    clearCache();
    const accepted = { ...view, pm: { ...view.pm, body: "After the accept" }, inbox: view.inbox.filter((i) => i.id !== "goal-1") };
    const newer = {
      ...accepted,
      pm: { ...view.pm, body: "Newer work from the watcher" },
      inbox: [...accepted.inbox, { id: "impact-2", type: "question", kind: "impact", text: "What was the impact of: report cache?", status: "open" }],
    };
    let server: typeof view = view;
    vi.stubGlobal("fetch", vi.fn((url: string, init?: RequestInit) => {
      if (init?.method === "POST") server = accepted;
      const out = String(url).endsWith("/api/inbox") ? { inbox: server.inbox } : server;
      return Promise.resolve(new Response(JSON.stringify(out), { status: 200 }));
    }));
    render(<DayLogPanel />);
    fireEvent.click(await screen.findByRole("button", { name: "Approve goal" }));
    await waitFor(() => expect(screen.getByLabelText("PM update")).toHaveValue("After the accept"));
    server = newer;
    act(() => { window.dispatchEvent(new Event("careerbrew:changed")); });
    await waitFor(() => expect(screen.getByLabelText("PM update")).toHaveValue("Newer work from the watcher"));
    expect(screen.getByText("What was the impact of: report cache?")).toBeInTheDocument();
    clearCache();
  });

  it("keeps a refused answer to copy after another view dismissed the question (issue #1877)", async () => {
    clearCache();
    const ask = { id: "impact-9", type: "question", kind: "impact", text: "What was the impact of: synthetic cache?", status: "open" };
    let open = [ask];
    let refuse = () => {};
    const posts: string[] = [];
    vi.stubGlobal("fetch", vi.fn((url: string, init?: RequestInit) => {
      if (init?.method === "POST") {
        posts.push(String(url));
        if (String(url).endsWith("/dismiss")) {
          open = [];
          return Promise.resolve(new Response(JSON.stringify({ ...view, inbox: [] }), { status: 200 }));
        }
        return new Promise<Response>((done) => { refuse = () => done(new Response(JSON.stringify({ error: "impact-9 is already dismissed" }), { status: 400 })); });
      }
      const out = String(url).endsWith("/api/inbox") ? { inbox: open } : { ...view, inbox: open };
      return Promise.resolve(new Response(JSON.stringify(out), { status: 200 }));
    }));
    const first = within(render(<DayLogPanel />).container);
    const second = within(render(<DayLogPanel />).container);
    const field = await first.findByRole("textbox", { name: `Answer: ${ask.text}` });
    fireEvent.change(field, { target: { value: "Cut the synthetic load time" } });
    fireEvent.click(first.getByRole("button", { name: "Answer" }));
    fireEvent.change(field, { target: { value: "Cut the synthetic load time by half" } });  // typed while the server answers
    fireEvent.click(await second.findByRole("button", { name: "Skip" }));
    act(() => { window.dispatchEvent(new Event("careerbrew:changed")); });
    await waitFor(() => expect(first.queryByRole("textbox", { name: `Answer: ${ask.text}` })).toBeNull());
    await act(async () => { refuse(); });
    expect(await first.findByRole("textbox", { name: `Kept answer: ${ask.text}` })).toHaveValue("Cut the synthetic load time by half");
    expect(first.getByRole("alert")).toHaveTextContent("impact-9 is already dismissed");
    expect(second.queryByRole("textbox", { name: /Kept answer/ })).toBeNull();
    const copied = clipboard(() => Promise.resolve());
    fireEvent.click(first.getByRole("button", { name: "Copy answer" }));
    expect(copied).toHaveBeenCalledWith("Cut the synthetic load time by half");
    fireEvent.click(first.getByRole("button", { name: "Discard" }));
    expect(first.queryByRole("textbox", { name: /Kept answer/ })).toBeNull();
    expect(posts.map((url) => url.split("/api/inbox/")[1])).toEqual(["impact-9/answer", "impact-9/dismiss"]);
    clearCache();
  });

  it("keeps both the draft failure and uncertain Slack delivery visible", async () => {
    const data = { ...view, pm: { ...view.pm, via: "slack", to: "#billing-pm", slack_configured: true } };
    const attempts: boolean[] = [];
    vi.stubGlobal("fetch", vi.fn(async (url: string, init?: RequestInit) => {
      if (url.endsWith("/api/pm/draft")) return Response.json({ error: "Add a link" }, { status: 400 });
      if (url.endsWith("/api/pm/send")) {
        attempts.push((JSON.parse(String(init?.body)) as { again: boolean }).again);
        return attempts.length === 1 ? Response.json({ error: "synthetic detail" }, { status: 502 })
          : Response.json({ sent: { to: "#billing-pm" } });
      }
      return Response.json(data);
    }));
    render(<DayLogPanel />);
    const box = await screen.findByLabelText("PM update");
    fireEvent.change(box, { target: { value: "New draft" } });
    fireEvent.blur(box);
    await screen.findByText(/Add a link/);
    fireEvent.click(screen.getByRole("button", { name: "Send to Slack #billing-pm" }));
    expect(await screen.findByText(/Check the conversation before you send again/)).toHaveAttribute("role", "alert");
    expect(screen.getByText(/Add a link/)).toHaveAttribute("role", "alert");
    expect(screen.getByRole("button", { name: "Check Slack" })).toBeDisabled();
    expect(screen.queryByText(/synthetic detail/)).toBeNull();
    fireEvent.click(screen.getByLabelText(/I checked Slack/));
    expect(attempts).toEqual([false]);
    expect(screen.getByText(/Check the conversation before you send again/)).toBeVisible();
    fireEvent.click(screen.getByRole("button", { name: "Send again" }));
    expect(await screen.findByRole("button", { name: "Sent to #billing-pm" })).toBeDisabled();
    expect(attempts).toEqual([false, true]);
    pmEdits.delete(view.log.day);
    clearCache();
  });

  it("shows the Slack transport reason before the conversation check", async () => {
    const data = { ...view, pm: { ...view.pm, via: "slack", to: "#billing-pm", slack_configured: true } };
    const error = "Slack could not be reached: HTTP Error 500: Internal Server Error. Slack delivery is uncertain. Check the conversation before you send again.";
    vi.stubGlobal("fetch", vi.fn(async (url: string) => url.endsWith("/api/pm/send")
      ? Response.json({ error }, { status: 502 }) : Response.json(data)));
    render(<DayLogPanel />);
    fireEvent.click(await screen.findByRole("button", { name: "Send to Slack #billing-pm" }));
    expect(await screen.findByRole("alert")).toHaveTextContent(error);
    expect(screen.getByRole("button", { name: "Check Slack" })).toBeDisabled();
    fireEvent.click(screen.getByLabelText(/I checked Slack/));
    expect(screen.getByRole("button", { name: "Send again" })).toBeEnabled();
  });

  it("keeps the server repair and lets the owner check Slack before retrying", async () => {
    const data = { ...view, pm: { ...view.pm, via: "slack", to: "#billing-pm", slack_configured: true } };
    vi.stubGlobal("fetch", vi.fn(async (url: string) => {
      if (url.endsWith("/api/pm/send")) throw new TypeError("offline");
      return Response.json(data);
    }));
    render(<DayLogPanel />);
    fireEvent.click(await screen.findByRole("button", { name: "Send to Slack #billing-pm" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("careerbrew is not answering");
    fireEvent.click(screen.getByLabelText(/I checked Slack/));
    expect(screen.getByRole("button", { name: "Send again" })).toBeEnabled();
  });

  it("warns about an unsaved receipt without inviting another send", async () => {
    const data = { ...view, pm: { ...view.pm, via: "slack", to: "#billing-pm", slack_configured: true } };
    vi.stubGlobal("fetch", vi.fn(async (url: string) => Response.json(url.endsWith("/api/pm/send")
      ? { sent: { to: "#billing-pm", warning: "receipt missing" } } : data)));
    render(<DayLogPanel />);
    fireEvent.click(await screen.findByRole("button", { name: "Send to Slack #billing-pm" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("receipt was not saved. Check the conversation before you send again.");
    expect(screen.getByRole("button", { name: "Check Slack" })).toBeDisabled();
  });

  it("sends the edited update to Slack by default", async () => {
    const posts: { url: string; body: string }[] = [];
    const slackView = { ...view, pm: { ...view.pm, via: "slack", to: "#billing-pm", slack_configured: true } };
    vi.stubGlobal("fetch", vi.fn((url: string, init?: RequestInit) => {
      if (init?.method === "POST") posts.push({ url: String(url), body: String(init.body) });
      const out = String(url).endsWith("/api/pm/send") ? { sent: { via: "slack", to: "#billing-pm", ts: "1" } } : slackView;
      return Promise.resolve(new Response(JSON.stringify(out), { status: 200 }));
    }));
    render(<DayLogPanel />);
    await screen.findByRole("button", { name: "Send to Slack #billing-pm" });  // the slack view has loaded
    fireEvent.change(screen.getByLabelText("PM update"), { target: { value: "Shipped the export" } });
    fireEvent.click(screen.getByRole("button", { name: "Send to Slack #billing-pm" }));
    expect(await screen.findByRole("button", { name: "Sent to #billing-pm" })).toBeDisabled();
    expect(posts[0].url).toMatch(/\/api\/pm\/send$/);
    expect(posts[0].body).toContain("Shipped the export");
  });

  it("saves the edited PM update for the day when the box loses focus", async () => {
    const posts: { url: string; body: string }[] = [];
    vi.stubGlobal("fetch", vi.fn((url: string, init?: RequestInit) => {
      if (init?.method === "POST") posts.push({ url: String(url), body: String(init.body) });
      const out = String(url).endsWith("/api/pm/draft") ? { saved: true, edited: true } : view;
      return Promise.resolve(new Response(JSON.stringify(out), { status: 200 }));
    }));
    render(<DayLogPanel />);
    const box = await screen.findByLabelText("PM update");
    fireEvent.change(box, { target: { value: "My own words" } });
    fireEvent.blur(box);
    expect(await screen.findByText("Your edits are saved for this day.")).toBeInTheDocument();
    expect(posts[0].url).toMatch(/\/api\/pm\/draft$/);
    expect(JSON.parse(posts[0].body)).toEqual({ day: "2026-10-19", text: "My own words" });
  });

  it("saves the PM update after a pause in typing, with the focus still in the box (issue #3079)", async () => {
    const posts: unknown[] = [];
    vi.stubGlobal("fetch", vi.fn((url: string, init?: RequestInit) => {
      if (init?.method === "POST") posts.push(JSON.parse(String(init.body)));
      const out = String(url).endsWith("/api/pm/draft") ? { saved: true, edited: true } : view;
      return Promise.resolve(new Response(JSON.stringify(out), { status: 200 }));
    }));
    render(<DayLogPanel />);
    const box = await screen.findByLabelText("PM update");
    box.focus();
    fireEvent.change(box, { target: { value: "My own" } });
    fireEvent.change(box, { target: { value: "My own words" } });
    expect(await screen.findByText("Your edits are saved for this day.", {}, { timeout: 3000 })).toBeInTheDocument();
    expect(posts).toEqual([{ day: "2026-10-19", text: "My own words" }]);
  });

  it("does not call newer text saved when an older save answers late (issue #3079)", async () => {
    let answer: (() => void) | undefined;
    vi.stubGlobal("fetch", vi.fn((url: string, init?: RequestInit) => {
      const reply = () => new Response(JSON.stringify(init?.method === "POST" ? { saved: true, edited: true } : view), { status: 200 });
      if (!String(url).endsWith("/api/pm/draft")) return Promise.resolve(reply());
      return new Promise<Response>((resolve) => { answer = () => resolve(reply()); });
    }));
    render(<DayLogPanel />);
    const box = await screen.findByLabelText("PM update");
    fireEvent.change(box, { target: { value: "First words" } });
    fireEvent.blur(box);
    await waitFor(() => expect(answer).toBeDefined()); // the save is on its way
    fireEvent.change(box, { target: { value: "First words and more" } });
    await act(async () => { answer!(); await new Promise((r) => setTimeout(r, 20)); });
    expect(screen.queryByText("Your edits are saved for this day.")).toBeNull();
  });

  it("does not call the first text saved while a later one still waits, when the person types it again (issue #3101)", async () => {
    const answers: (() => void)[] = [];
    const sent: string[] = [];
    vi.stubGlobal("fetch", vi.fn((url: string, init?: RequestInit) => {
      const reply = () => new Response(JSON.stringify(init?.method === "POST" ? { saved: true, edited: true } : view), { status: 200 });
      if (!String(url).endsWith("/api/pm/draft")) return Promise.resolve(reply());
      sent.push((JSON.parse(String(init?.body)) as { text: string }).text);
      return new Promise<Response>((resolve) => { answers.push(() => resolve(reply())); });
    }));
    render(<DayLogPanel />);
    const box = await screen.findByLabelText("PM update");
    fireEvent.change(box, { target: { value: "Text A" } });
    fireEvent.blur(box);
    await waitFor(() => expect(answers).toHaveLength(1));
    fireEvent.change(box, { target: { value: "Text B" } });
    fireEvent.blur(box); // B waits behind A
    fireEvent.change(box, { target: { value: "Text A" } });
    await act(async () => { answers[0](); });
    await waitFor(() => expect(answers).toHaveLength(2));
    await act(async () => { answers[1](); await new Promise((r) => setTimeout(r, 20)); });
    expect(screen.queryByText("Your edits are saved for this day.")).toBeNull(); // the server holds B
    fireEvent.blur(box);
    await waitFor(() => expect(answers).toHaveLength(3));
    expect(sent).toEqual(["Text A", "Text B", "Text A"]);
    await act(async () => { answers[2](); });
    expect(await screen.findByText("Your edits are saved for this day.")).toBeInTheDocument();
  });

  it("restores a PM refusal that arrives after leaving Today", async () => {
    clearCache();
    let refuse!: (response: Response) => void;
    const pending = new Promise<Response>((resolve) => { refuse = resolve; });
    vi.stubGlobal("fetch", vi.fn((_url: string, init?: RequestInit) =>
      init?.method === "POST" ? pending : Promise.resolve(new Response(JSON.stringify(view)))));
    const page = render(<DayLogPanel />);
    const box = await screen.findByLabelText("PM update");
    fireEvent.change(box, { target: { value: "Merged #12" } });
    fireEvent.blur(box);
    page.unmount();
    await act(async () => { refuse(new Response(JSON.stringify({ error: "Add a link" }), { status: 400 })); });
    render(<DayLogPanel />);
    expect(await screen.findByLabelText("PM update")).toHaveValue("Merged #12");
    expect(await screen.findByRole("alert")).toHaveTextContent("Add a link");
  });

  it("saves typed text for its own day when the new day replaces the box before the pause ends (issue #3101)", async () => {
    clearCache();
    let today = view;
    const posts: unknown[] = [];
    vi.stubGlobal("fetch", vi.fn((url: string, init?: RequestInit) => {
      if (String(url).endsWith("/api/pm/draft")) posts.push(JSON.parse(String(init?.body)));
      return Promise.resolve(new Response(JSON.stringify(init?.method === "POST" ? { saved: true, edited: true } : today)));
    }));
    render(<DayLogPanel />);
    fireEvent.change(await screen.findByLabelText("PM update"), { target: { value: "Late words" } });
    today = { ...view, log: { ...view.log, day: "2026-10-20" }, pm: { ...view.pm, body: "The new day's draft" } };
    act(() => { window.dispatchEvent(new Event("careerbrew:changed")); });
    await waitFor(() => expect(screen.getByLabelText("PM update")).toHaveValue("The new day's draft"));
    await waitFor(() => expect(posts).toEqual([{ day: "2026-10-19", text: "Late words" }]));
    await waitFor(() => expect(pmEdits.has(view.log.day)).toBe(false));
    clearCache();
  });

  it("shows the log of the day chosen last, when the first choice answers late (issue #3101)", async () => {
    const answers: Record<string, () => void> = {};
    vi.stubGlobal("fetch", vi.fn((url: string) => {
      const day = /\/api\/daylog\/([\d-]+)$/.exec(String(url))?.[1];
      if (!day) return Promise.resolve(new Response(JSON.stringify({ ...view, history: ["2026-10-19", "2026-10-18", "2026-10-17"] })));
      return new Promise<Response>((resolve) => { answers[day] = () => resolve(new Response(JSON.stringify({ day, markdown: `Log of ${day}` }))); });
    }));
    render(<DayLogPanel />);
    const list = await screen.findByLabelText("Earlier day");
    fireEvent.change(list, { target: { value: "2026-10-18" } });
    fireEvent.change(list, { target: { value: "2026-10-17" } });
    await waitFor(() => expect(answers["2026-10-17"]).toBeDefined());
    await act(async () => { answers["2026-10-17"](); });
    await act(async () => { answers["2026-10-18"]?.(); await new Promise((r) => setTimeout(r, 20)); });
    expect(screen.getByText("Log of 2026-10-17")).toBeInTheDocument();
    expect(screen.queryByText("Log of 2026-10-18")).toBeNull();
  });

  // Task goals-form-keeps-typed-text: a new answer with a new draft (the fresh one after the page's cached one,
  // issue #142, or a live refresh after the watcher found new work) never drops what the owner is typing.
  async function cachedThenNewDraft() {
    const newer = { ...view, pm: { ...view.pm, body: "Done today:\n- Merged the invoice export\n- Fixed the login bug" } };
    vi.stubGlobal("fetch", vi.fn(() => Promise.resolve(new Response(JSON.stringify(view)))));
    const first = render(<DayLogPanel />);
    expect(await screen.findByLabelText("PM update")).toHaveValue(view.pm.body);
    first.unmount();
    let release = () => {};
    const gate = new Promise<void>((r) => (release = r));
    vi.stubGlobal("fetch", vi.fn(async () => { await gate; return new Response(JSON.stringify(newer)); }));
    render(<DayLogPanel />);
    return { newer, release: async () => { release(); await waitFor(() => expect(screen.queryByText(/^Updated /)).toBeNull()); } };
  }

  it("keeps unsaved typing in the PM box when a new answer changes the draft", async () => {
    const s = await cachedThenNewDraft();
    fireEvent.change(screen.getByLabelText("PM update"), { target: { value: "My own words" } });
    await s.release();
    expect(screen.getByLabelText("PM update")).toHaveValue("My own words");
  });

  it("shows the new draft when the PM box holds no typing", async () => {
    const s = await cachedThenNewDraft();
    await s.release();
    expect(screen.getByLabelText("PM update")).toHaveValue(s.newer.pm.body);
  });

  // Task pm-draft-autosave-race: a fresh answer that replaces the cached draft, then a blur or an unmount
  // (the page closes), saves nothing when the owner typed nothing.
  it("sends no draft save after a fresh answer, a blur and an unmount with no typing", async () => {
    const s = await cachedThenNewDraft();
    const posts: string[] = [];
    const gated = globalThis.fetch;
    vi.stubGlobal("fetch", vi.fn((url: string, init?: RequestInit) => {
      if (init?.method === "POST") posts.push(String(url));
      return gated(url, init);
    }));
    screen.getByLabelText("PM update").focus();
    await s.release();
    expect(screen.getByLabelText("PM update")).toHaveValue(s.newer.pm.body);
    fireEvent.blur(screen.getByLabelText("PM update"));
    cleanup();
    await act(async () => { await Promise.resolve(); });
    expect(posts.filter((url) => url.endsWith("/api/pm/draft"))).toEqual([]);
  });
});

describe("Today's day-log blocks page their lists (issue #146)", () => {
  it("shows 10 suggestions at a time with a kind filter, and Housekeeping folded with its count", async () => {
    window.history.replaceState(null, "", "#/today");
    const suggestions = Array.from({ length: 23 }, (_, i) => ({ id: `s${i + 1}`, type: "proposal", kind: i < 20 ? "agent-task" : "goal", text: `Suggestion ${i + 1}`, status: "open" }));
    const busy = { ...view, log: { ...view.log, housekeeping: ["billing: check https://wiki.example.com/billing"] }, inbox: [...view.inbox, ...suggestions] };
    vi.stubGlobal("fetch", vi.fn(() => Promise.resolve(new Response(JSON.stringify(busy), { status: 200 }))));
    render(<DayLogPanel />);
    const block = await screen.findByRole("region", { name: "careerbrew suggests (24)" });
    expect(block).toHaveAttribute("data-block", "suggestions");
    expect(within(block).getAllByRole("listitem")).toHaveLength(10);
    expect(within(block).getByRole("group", { name: "Pages of suggestions" })).toHaveTextContent("Showing 1–10 of 24");
    fireEvent.click(within(block).getByRole("button", { name: "goal (4)" }));
    expect(window.location.hash).toBe("#/today?suggestions-filter=goal");
    await waitFor(() => expect(within(block).getAllByRole("listitem")).toHaveLength(4));
    expect(within(block).queryByRole("group", { name: "Pages of suggestions" })).toBeNull();
    const housekeeping = screen.getByRole("heading", { name: "Housekeeping (1)" }).closest("details")!;
    expect(housekeeping.open).toBe(false);
    expect(screen.getByRole("region", { name: "Questions for you (1)" })).toHaveAttribute("data-block", "questions");
  });
});

describe("the suggestions inbox explains itself (issue #147)", () => {
  const row = (id: string, extra: object = {}) => ({
    id, type: "proposal", kind: "source", status: "open", text: `Add tracker ${id} to project syn-onboarding`, what: `Add tracker ${id} to project syn-onboarding: Synthetic child ticket ${id}`,
    why: `${id} is a child of SYN-1, which project syn-onboarding already follows`, accept: "Adds it to the sources of project syn-onboarding.", dismiss: "Nothing changes; this suggestion is hidden and does not come back.",
    added_by: "careerbrew: research on project syn-onboarding", links: [{ label: id, url: `https://tickets.example.com/browse/${id}` }], lands: { label: "Work: Projects", url: "#/work" },
    project: "syn-onboarding", priority: 1, created_at: "2026-10-19T09:00:00-04:00", ...extra,
  });
  const group = {
    id: "grp-0123456789", kind: "source", count: 3, label: "Add 3 trackers to project syn-onboarding", why: "each is a child of SYN-1, which project syn-onboarding already follows",
    accept: "Adds all 3 to the sources of project syn-onboarding.", dismiss: "Hides all 3; they do not come back.", added_by: "careerbrew: research on project syn-onboarding",
    links: [{ label: "SYN-1 (parent)", url: "https://tickets.example.com/browse/SYN-1" }], lands: { label: "Work: Projects", url: "#/work" }, project: "syn-onboarding", priority: 1, created_at: "2026-10-19T09:00:00-04:00", ids: ["SYN-11", "SYN-12", "SYN-13"],
  };
  const lone = row("SYN-20", { kind: "agent-task", what: "Plan task t009 (Review acme/shop#12)", added_by: "an agent", project: "", priority: null, maybe_done: { what: "PR acme/shop#12 merged", url: "https://github.com/acme/shop/pull/12", at: "2026-10-19T10:00:00Z" } });
  const gone = row("SYN-30", { status: "expired", expired: { what: "you gave a review (github)", url: "https://github.com/acme/shop/pull/30", at: "2026-10-19T12:00:00Z" } });
  const inboxView = { ...view, inbox: [...["SYN-11", "SYN-12", "SYN-13"].map((id) => row(id, { group: group.id })), lone], groups: [group], expired: [gone] };
  const serve = (posts: { url: string; body: string }[]) => vi.stubGlobal("fetch", vi.fn((url: string, init?: RequestInit) => {
    if (init?.method === "POST") posts.push({ url: String(url), body: String(init.body) });
    const decided = { ...view, inbox: [lone], groups: [], expired: [gone], result: { decided: 3, failed: [] } };
    return Promise.resolve(new Response(JSON.stringify(init?.method === "POST" ? decided : inboxView), { status: 200 }));
  }));
  const suggests = () => screen.findByRole("region", { name: "careerbrew suggests (4)" });

  it("names a kind in the filter with its words, for a row alone and for a group (issue #1624)", async () => {
    window.history.replaceState(null, "", "#/today");
    // Filter buttons show only when the list is longer than one page of ten.
    const more = Array.from({ length: 12 }, (_, n) => row(`SYN-4${n}`, { kind: "goal", kind_label: "Goal idea" }));
    const named = { ...inboxView, inbox: [...inboxView.inbox.map((i) => ({ ...i, kind_label: i.kind === "source" ? "Tracker source" : "Agent task" })), ...more], groups: [{ ...group, kind_label: "Tracker source" }] };
    vi.stubGlobal("fetch", vi.fn(() => Promise.resolve(new Response(JSON.stringify(named), { status: 200 }))));
    render(<DayLogPanel />);
    const block = await screen.findByRole("region", { name: "careerbrew suggests (16)" });
    expect(within(block).getByRole("button", { name: /^Tracker source \(/ })).toBeInTheDocument();
    expect(within(block).getByRole("button", { name: /^Agent task \(/ })).toBeInTheDocument();
  });

  it("says what a suggestion is, and each row shows its source, links, and what Accept and Dismiss will do", async () => {
    window.history.replaceState(null, "", "#/today");
    serve([]);
    render(<DayLogPanel />);
    const block = await suggests();
    expect(within(block).getByText(/^A suggestion is a change careerbrew proposes/)).toHaveTextContent("Nothing changes until you press Accept");
    const item = block.querySelector('li[data-inbox="agent-task"]') as HTMLElement;
    expect(within(item).getByText("an agent")).toBeInTheDocument();
    expect(within(item).getByRole("link", { name: "Work: Projects" })).toHaveAttribute("href", "#/work");  // where Accept lands it
    expect(within(item).getByRole("link", { name: "SYN-20" })).toHaveAttribute("href", "https://tickets.example.com/browse/SYN-20");
    expect(within(item).getByText("Accept will")).toBeInTheDocument();
    expect(within(item).getByText("Dismiss will")).toBeInTheDocument();
    expect(within(item).getByRole("note")).toHaveTextContent("Maybe done already: PR acme/shop#12 merged");
    const g = block.querySelector('li[data-group="grp-0123456789"]') as HTMLElement;
    expect(within(g).getByText("Add 3 trackers to project syn-onboarding")).toBeInTheDocument();
    expect(within(g).getByRole("link", { name: "SYN-1 (parent)" })).toBeInTheDocument();
    expect(within(g).getByText("Accept all will")).toBeInTheDocument();
    expect(block.querySelectorAll("li[data-inbox]")).toHaveLength(1);  // the 3 alike rows are one group row until Review each
  });

  it("Accept all asks first: Cancel changes nothing, Yes sends yes and the ids it showed once, and the group goes", async () => {
    const posts: { url: string; body: string }[] = [];
    serve(posts);
    render(<DayLogPanel />);
    const block = await suggests();
    const g = block.querySelector('li[data-group="grp-0123456789"]') as HTMLElement;
    fireEvent.click(within(g).getByRole("button", { name: "Accept all" }));
    const confirm = within(g).getByRole("group", { name: "Confirm Accept all" });
    expect(confirm).toHaveTextContent("Accept all 3? Adds all 3 to the sources of project syn-onboarding. This is hard to undo.");
    fireEvent.click(within(confirm).getByRole("button", { name: "Cancel" }));
    expect(within(g).queryByRole("group", { name: "Confirm Accept all" })).toBeNull();
    expect(posts).toEqual([]);
    fireEvent.click(within(g).getByRole("button", { name: "Accept all" }));
    fireEvent.click(within(g).getByRole("button", { name: "Yes, accept all" }));
    await waitFor(() => expect(screen.queryByText("Add 3 trackers to project syn-onboarding")).toBeNull());
    expect(posts).toEqual([{ url: "/api/inbox-group/grp-0123456789/accept", body: JSON.stringify({ yes: true, ids: ["SYN-11", "SYN-12", "SYN-13"] }) }]);  // only the rows it counted
  });

  it("Review each shows every row of the group with its own buttons; Dismiss all asks first too", async () => {
    serve([]);
    render(<DayLogPanel />);
    const g = (await suggests()).querySelector('li[data-group="grp-0123456789"]') as HTMLElement;
    const review = within(g).getByRole("button", { name: "Review each" });
    expect(review).toHaveAttribute("aria-expanded", "false");
    fireEvent.click(review);
    expect(review).toHaveAttribute("aria-expanded", "true");
    expect(g.querySelectorAll('li[data-inbox="source"]')).toHaveLength(3);
    expect(within(g).getByText("Add tracker SYN-11 to project syn-onboarding: Synthetic child ticket SYN-11")).toBeInTheDocument();  // each row's ticket title
    expect(within(g).getAllByRole("button", { name: "Accept" })).toHaveLength(3);
    fireEvent.click(within(g).getByRole("button", { name: "Dismiss all" }));
    expect(within(g).getByRole("group", { name: "Confirm Dismiss all" })).toHaveTextContent("Dismiss all 3? Hides all 3; they do not come back.");
    expect(within(g).getByRole("button", { name: "Yes, dismiss all" })).toBeInTheDocument();
  });

  it("keeps the failed tracker when two approvals dissolve the group", async () => {
    const partial = { ...view, inbox: [row("SYN-13")], groups: [],
      result: { decided: 2, failed: [{ id: "SYN-13", error: "Use a tracker link" }], left: 0 } };
    clearCache();
    let decided = false;
    vi.stubGlobal("fetch", vi.fn(async (_url: string, init?: RequestInit) => {
      if (init?.method === "POST") decided = true;
      return new Response(JSON.stringify(decided ? partial : inboxView));
    }));
    render(<DayLogPanel />);
    const list = await suggests();
    fireEvent.click(within(list).getByText("Accept all"));
    fireEvent.click(within(list).getByText("Yes, accept all"));
    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent("2 accepted, 1 failed");
    expect(alert).toHaveTextContent("SYN-13: Use a tracker link");
    expect(screen.queryByText("Accept all")).toBeNull();
  });

  // Issue #848: a group reply with failed members keeps the group open and names every failure, like the CLI.
  it("Accept all keeps the group open and names each failed member and the rows added since in an alert", async () => {
    const remaining = ["SYN-12", "SYN-13", "SYN-14"].map((id) => row(id, { group: group.id }));
    const partial = {
      ...view,
      inbox: remaining,
      groups: [{ ...group, ids: ["SYN-12", "SYN-13", "SYN-14"] }],
      result: {
        decided: 1,
        failed: [
          { id: "SYN-12", error: "unknown project syn-onboarding" },
          { id: "SYN-13", error: "feed analysis changed; refresh suggestions before accepting" },
        ],
        left: 1,
      },
    };
    vi.stubGlobal("fetch", vi.fn((_url: string, init?: RequestInit) => Promise.resolve(new Response(JSON.stringify(init?.method === "POST" ? partial : inboxView), { status: 200 }))));
    render(<DayLogPanel />);
    const g = (await suggests()).querySelector('li[data-group="grp-0123456789"]') as HTMLElement;
    fireEvent.click(within(g).getByRole("button", { name: "Accept all" }));
    fireEvent.click(within(g).getByRole("button", { name: "Yes, accept all" }));
    const alert = await within(g).findByRole("alert");
    expect(alert).toHaveTextContent("1 accepted, 2 failed (still open), 1 added since (still open)");
    expect(alert).toHaveTextContent("SYN-12: unknown project syn-onboarding");
    expect(alert).toHaveTextContent("SYN-13: feed analysis changed; refresh suggestions before accepting");
    expect(within(g).queryByRole("group", { name: "Confirm Accept all" })).toBeNull();
    expect(within(g).getByRole("button", { name: "Accept all" })).toBeInTheDocument();
    fireEvent.click(within(g).getByRole("button", { name: "Review each" }));
    expect(g.querySelectorAll('li[data-inbox="source"]')).toHaveLength(3);
  });

  it("Dismiss all shows the count and the first three errors when more than three rows fail", async () => {
    const failed = ["SYN-11", "SYN-12", "SYN-13"].map((id) => ({ id, error: `unknown project ${id}` }));
    const partial = {
      ...view,
      inbox: [row("SYN-11", { group: group.id }), row("SYN-12", { group: group.id }), row("SYN-13", { group: group.id }), lone],
      groups: [group],
      result: { decided: 0, failed, left: 0 },
    };
    vi.stubGlobal("fetch", vi.fn((_url: string, init?: RequestInit) => Promise.resolve(new Response(JSON.stringify(init?.method === "POST" ? partial : inboxView), { status: 200 }))));
    render(<DayLogPanel />);
    const g = (await suggests()).querySelector('li[data-group="grp-0123456789"]') as HTMLElement;
    fireEvent.click(within(g).getByRole("button", { name: "Dismiss all" }));
    fireEvent.click(within(g).getByRole("button", { name: "Yes, dismiss all" }));
    const alert = await within(g).findByRole("alert");
    expect(alert).toHaveTextContent("0 dismissed, 3 failed (still open)");
    expect(alert).not.toHaveTextContent("added since");
    for (const f of failed) expect(alert).toHaveTextContent(`${f.id}: ${f.error}`);
  });

  it("caps a long failure list at the count and the first three errors", async () => {
    const failed = ["SYN-11", "SYN-12", "SYN-13", "SYN-14"].map((id) => ({ id, error: `unknown project ${id}` }));
    const partial = {
      ...view,
      inbox: ["SYN-11", "SYN-12", "SYN-13", "SYN-14"].map((id) => row(id, { group: group.id })),
      groups: [{ ...group, count: 4, ids: ["SYN-11", "SYN-12", "SYN-13", "SYN-14"] }],
      result: { decided: 0, failed, left: 0 },
    };
    vi.stubGlobal("fetch", vi.fn((_url: string, init?: RequestInit) => Promise.resolve(new Response(JSON.stringify(init?.method === "POST" ? partial : inboxView), { status: 200 }))));
    render(<DayLogPanel />);
    const g = (await suggests()).querySelector('li[data-group="grp-0123456789"]') as HTMLElement;
    fireEvent.click(within(g).getByRole("button", { name: "Accept all" }));
    fireEvent.click(within(g).getByRole("button", { name: "Yes, accept all" }));
    const alert = await within(g).findByRole("alert");
    expect(alert).toHaveTextContent("4 failed (still open)");
    for (const f of failed.slice(0, 3)) expect(alert).toHaveTextContent(`${f.id}: ${f.error}`);
    expect(alert).not.toHaveTextContent("SYN-14");
    expect(alert).toHaveTextContent("and 1 more");
  });

  it("lists the suggestions done elsewhere, folded, with the signal and Bring back", async () => {
    const posts: { url: string; body: string }[] = [];
    serve(posts);
    render(<DayLogPanel />);
    const block = await suggests();
    const fold = within(block).getByRole("heading", { name: "Done elsewhere (1)" }).closest("details")!;
    expect(fold.open).toBe(false);
    expect(within(fold).getByRole("link", { name: "you gave a review (github)" })).toHaveAttribute("href", "https://github.com/acme/shop/pull/30");
    fireEvent.click(within(fold).getByRole("button", { name: "Bring back" }));
    await waitFor(() => expect(posts.map((x) => x.url)).toEqual(["/api/inbox/SYN-30/reopen"]));
  });
});

describe("Copy update at the top (issue #145)", () => {
  const slackView = { ...view, pm: { ...view.pm, via: "slack", to: "#billing-pm", slack_configured: true, edited: false, updated_at: "2026-10-19T15:45-04:00" } };
  const serve = (v: object) => vi.stubGlobal("fetch", vi.fn(() => Promise.resolve(new Response(JSON.stringify(v), { status: 200 }))));

  it("copies the body without the subject for Slack in one click, and says so in a toast", async () => {
    serve(slackView);
    const writes = clipboard(() => Promise.resolve());
    render(<DashboardCopyBar />);
    expect(await screen.findByRole("heading", { name: "Monday, Oct 19" })).toBeInTheDocument();
    expect(screen.getByText("generated draft · updated 15:45")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Copy update" }));
    expect(writes).toHaveBeenCalledWith("Done today:\n- Merged the invoice export");
    expect(await screen.findByRole("status")).toHaveTextContent("Copied, paste it in Slack");
  });

  it("puts the subject first for email, and names the owner's edit", async () => {
    serve({ ...view, pm: { ...view.pm, edited: true, updated_at: "2026-10-19T09:05-04:00" } });
    const writes = clipboard(() => Promise.resolve());
    render(<DashboardCopyBar />);
    expect(await screen.findByText("your edit · updated 09:05")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Copy update" }));
    expect(writes).toHaveBeenCalledWith("Daily update 2026-10-19\n\nDone today:\n- Merged the invoice export");
    expect(await screen.findByRole("status")).toHaveTextContent("Copied, paste it in your email");
  });

  it("copies the PM box's unsaved edit, not the text the server last sent", async () => {
    serve(slackView);
    const writes = clipboard(() => Promise.resolve());
    render(<DayLogPanel withCopy />);
    fireEvent.change(await screen.findByLabelText("PM update"), { target: { value: "• billing: [the ledger](https://jira.example.com/browse/BILL-7)" } });
    fireEvent.click(screen.getByRole("button", { name: "Copy update" }));
    expect(writes).toHaveBeenCalledWith("• billing: the ledger <https://jira.example.com/browse/BILL-7>");
  });

  async function copyWhenReady() {
    const button = screen.getByRole("button", { name: "Copy update" });
    await waitFor(() => expect(button).toBeEnabled());
    fireEvent.click(button);
  }

  it("shows the text selected to copy by hand when the browser refuses the clipboard", async () => {
    serve(slackView);
    clipboard(() => Promise.reject(new DOMException("Write permission denied.", "NotAllowedError")));
    render(<DashboardCopyBar />);
    await copyWhenReady();
    expect(await screen.findByRole("alert")).toHaveTextContent("The browser did not allow the copy");
    const box = screen.getByLabelText("Update to copy") as HTMLTextAreaElement;
    expect(box.value).toBe("Done today:\n- Merged the invoice export");
    await waitFor(() => expect([box.selectionStart, box.selectionEnd]).toEqual([0, box.value.length]));
    fireEvent.click(screen.getByRole("button", { name: "Close" }));
    expect(screen.queryByLabelText("Update to copy")).not.toBeInTheDocument();
  });

  it("falls back the same way when there is no clipboard API at all", async () => {
    serve(slackView);
    render(<DashboardCopyBar />);
    await copyWhenReady();
    expect(await screen.findByLabelText("Update to copy")).toHaveValue("Done today:\n- Merged the invoice export");
  });

  // Issue #142: the bar is a block like any other: a visible loading label, its own error with the fix and Retry.
  it("warns before copying an old update after a live read fails", async () => {
    clearCache();
    let fail = false;
    vi.stubGlobal("fetch", vi.fn(async () => fail ? new Response(JSON.stringify({ error: "Rebuild failed" }), { status: 500 }) : new Response(JSON.stringify(slackView))));
    render(<DashboardCopyBar />);
    await screen.findByText(/generated draft/);
    fail = true;
    act(() => { window.dispatchEvent(new Event("careerbrew:changed")); });
    expect(await screen.findByRole("alert")).toHaveTextContent(/outdated.*Rebuild failed/i);
    fail = false;
    fireEvent.click(screen.getByText("Retry"));
    await waitFor(() => expect(screen.queryByRole("alert")).toBeNull());
  });

  it("says it loads, fails on its own with the fix and Retry, and Retry loads it", async () => {
    let fail = true;
    vi.stubGlobal("fetch", vi.fn(() => Promise.resolve(fail
      ? new Response(JSON.stringify({ error: "synthetic failure" }), { status: 500 })
      : new Response(JSON.stringify(slackView), { status: 200 }))));
    render(<DashboardCopyBar />);
    expect(screen.getByText("Loading the PM update…")).toBeVisible();
    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent("Could not load the PM update: synthetic failure");
    expect(alert).toHaveTextContent("Fix:");
    fail = false;
    fireEvent.click(screen.getByRole("button", { name: "Retry" }));
    expect(await screen.findByText("generated draft · updated 15:45")).toBeInTheDocument();
    expect(screen.queryByRole("alert")).toBeNull();
  });
});

describe("Why it matters notes (issue #214)", () => {
  const why = [{ label: "billing", note: "Helps the support team; expected: fewer failed exports." }];
  const withWhy = { ...view, pm: { ...view.pm, via: "slack", to: "#billing-pm", slack_configured: true, why } };

  it("shows one owner-only note per line, and Copy and Send never carry it", async () => {
    const posts: { url: string; body: string }[] = [];
    vi.stubGlobal("fetch", vi.fn((url: string, init?: RequestInit) => {
      if (init?.method === "POST") posts.push({ url, body: String(init.body) });
      const answer = url.includes("/api/pm/send") ? { sent: { via: "slack", to: "#billing-pm" } } : withWhy;
      return Promise.resolve(new Response(JSON.stringify(answer), { status: 200 }));
    }));
    const writes = clipboard(() => Promise.resolve());
    render(<DayLogPanel />);
    const notes = await screen.findByText(/for you only: never copied or sent/);
    expect(notes.closest("[data-pm-why]")).toHaveTextContent("billing: Helps the support team; expected: fewer failed exports.");
    fireEvent.click(screen.getByRole("button", { name: "Copy" }));
    expect(writes).toHaveBeenCalledWith("Done today:\n- Merged the invoice export");
    fireEvent.click(screen.getByRole("button", { name: "Send to Slack #billing-pm" }));
    await waitFor(() => expect(posts.some((p) => p.url.includes("/api/pm/send"))).toBe(true));
    expect(posts.every((p) => !p.body.includes("support team"))).toBe(true);
  });

  it("shows nothing when no line has a note", async () => {
    vi.stubGlobal("fetch", vi.fn(() => Promise.resolve(new Response(JSON.stringify({ ...view, pm: { ...view.pm, why: [] } }), { status: 200 }))));
    render(<DayLogPanel />);
    await screen.findByLabelText("PM update");
    expect(document.querySelector("[data-pm-why]")).toBeNull();
  });
});

describe("Content checks (issue #226)", () => {
  const checks = [{ rule: "time-estimate", line: "billing: next: backfill, ETA Friday.", fix: "no time estimates: say what is done and what is next" }];

  it("lists each line that breaks a rule, with its fix, and Copy never carries it", async () => {
    vi.stubGlobal("fetch", vi.fn(() => Promise.resolve(new Response(JSON.stringify({ ...view, pm: { ...view.pm, via: "slack", to: "#billing-pm", slack_configured: true, checks } }), { status: 200 }))));
    const writes = clipboard(() => Promise.resolve());
    render(<DayLogPanel />);
    const box = (await screen.findByText(/Content checks/)).closest("[data-pm-checks]");
    expect(box).toHaveTextContent("no time estimates: say what is done and what is next: billing: next: backfill, ETA Friday.");
    fireEvent.click(screen.getByRole("button", { name: "Copy" }));
    expect(writes).toHaveBeenCalledWith("Done today:\n- Merged the invoice export");
  });

  it("shows nothing when every line passes", async () => {
    vi.stubGlobal("fetch", vi.fn(() => Promise.resolve(new Response(JSON.stringify({ ...view, pm: { ...view.pm, checks: [] } }), { status: 200 }))));
    render(<DayLogPanel />);
    await screen.findByLabelText("PM update");
    expect(document.querySelector("[data-pm-checks]")).toBeNull();
  });
});


describe("Slack setup for the PM update (issue #375)", () => {
  function renderPm(via: "slack" | "email", to: string, configured: boolean, refusal?: string) {
    const posts: string[] = [];
    const data = { ...view, pm: { ...view.pm, via, to, slack_configured: configured } };
    vi.stubGlobal("fetch", vi.fn((url: string, init?: RequestInit) => {
      if (String(url).endsWith("/api/pm/send") && init?.method === "POST") {
        posts.push(String(init.body));
        return Promise.resolve(new Response(JSON.stringify({ error: refusal ?? "synthetic send must stay local" }), { status: 400 }));
      }
      return Promise.resolve(new Response(JSON.stringify(data), { status: 200 }));
    }));
    render(<DayLogPanel />);
    return posts;
  }

  it("P01 shows Slack setup before a disconnected send can be attempted", async () => {
    const posts = renderPm("slack", "#billing-pm", false, "Slack is not connected");
    const button = await screen.findByRole("button", { name: "Send to Slack #billing-pm" });
    if (!(button instanceof HTMLButtonElement)) throw new Error("Expected a native Send button");
    const enabled = !button.disabled;
    const setupHint = screen.queryByText("careerbrew connect slack") !== null;
    if (enabled) {
      fireEvent.click(button);
      await screen.findByRole("alert");
    }
    const observed = { enabled, setupHint, postCount: posts.length };
    expect(observed).toEqual({ enabled: false, setupHint: true, postCount: 0 });
  });

  it("asks again before the same update is posted twice", async () => {
    const posts: string[] = [];
    const data = { ...view, pm: { ...view.pm, via: "slack", to: "#billing-pm", slack_configured: true } };
    vi.stubGlobal("fetch", vi.fn((url: string, init?: RequestInit) => {
      if (String(url).endsWith("/api/pm/send") && init?.method === "POST") {
        posts.push(String(init.body));
        return Promise.resolve(new Response(JSON.stringify({ error: "already sent" }), { status: 409 }));
      }
      return Promise.resolve(new Response(JSON.stringify(data), { status: 200 }));
    }));
    render(<DayLogPanel />);
    fireEvent.click(await screen.findByRole("button", { name: "Send to Slack #billing-pm" }));
    fireEvent.click(await screen.findByRole("button", { name: "Send to Slack #billing-pm again" }));
    await waitFor(() => expect(posts.map((post) => (JSON.parse(post) as { again: boolean; to: string }).again)).toEqual([false, true]));
  });

  it("clears an armed resend when the receipt becomes unavailable", async () => {
    const attempts: boolean[] = [];
    const data = { ...view, pm: { ...view.pm, via: "slack", to: "#billing-pm", slack_configured: true } };
    vi.stubGlobal("fetch", vi.fn((url: string, init?: RequestInit) => {
      if (String(url).endsWith("/api/pm/send") && init?.method === "POST") {
        attempts.push((JSON.parse(String(init.body)) as { again: boolean }).again);
        const unavailable = attempts.length === 2;
        const error = unavailable ? "The PM delivery record is unavailable" : "Already sent";
        return Promise.resolve(new Response(JSON.stringify({ error }), { status: unavailable ? 503 : 409 }));
      }
      return Promise.resolve(new Response(JSON.stringify(data), { status: 200 }));
    }));
    render(<DayLogPanel />);
    const normalSend = { name: "Send to Slack #billing-pm" };
    const confirmSend = { name: "Send to Slack #billing-pm again" };
    fireEvent.click(await screen.findByRole("button", normalSend));
    const confirmed = await screen.findByRole("button", confirmSend);
    await waitFor(() => expect(confirmed).toBeEnabled());
    fireEvent.click(confirmed);
    expect(await screen.findByText(/^The PM delivery record is unavailable\. Fix: /)).toBeInTheDocument();
    expect(screen.queryByRole("button", confirmSend)).not.toBeInTheDocument();
    const retry = screen.getByRole("button", normalSend);
    await waitFor(() => expect(retry).toBeEnabled());
    fireEvent.click(retry);
    await waitFor(() => expect(attempts).toEqual([false, true, false]));
  });

  it("C02 keeps the destination hint when Slack is configured without a destination", async () => {
    const posts = renderPm("slack", "", true);
    expect(await screen.findByRole("button", { name: "Send to Slack" })).toBeDisabled();
    expect(screen.getByText("careerbrew config set pm_slack #channel-or-member-id")).toBeInTheDocument();
    expect(posts).toEqual([]);
  });

  it("C03 opens the existing mail draft without a Slack request", async () => {
    const posts = renderPm("email", "pm@example.com", false);
    const mail = await screen.findByRole("link", { name: "Email pm@example.com" });
    expect(mail).toHaveAttribute("href", "mailto:pm%40example.com?subject=Daily%20update%202026-10-19&body=Done%20today%3A%0A-%20Merged%20the%20invoice%20export");
    expect(posts).toEqual([]);
  });

  it("C05 keeps the configured provider refusal and does not report success", async () => {
    const posts = renderPm("slack", "#billing-pm", true, "Slack refused: channel_not_found");
    const button = await screen.findByRole("button", { name: "Send to Slack #billing-pm" });
    fireEvent.click(button);
    expect(await screen.findByRole("alert")).toHaveTextContent("channel_not_found");
    expect(button).toBeEnabled();
    expect(screen.queryByRole("button", { name: /Sent to/ })).toBeNull();
    expect(posts).toHaveLength(1);
  });
});

describe("Settings list values (#860)", () => {
  afterEach(() => { cleanup(); vi.unstubAllGlobals(); clearCache(); });

  it("shows a work_steps list with a mapping as JSON and pre-fills valid JSON", async () => {
    clearCache();
    const steps = ["standup", { step: "triage", cycle: 30 }];
    const settings = [
      { key: "work_steps", value: steps, source: "config", default: [], help: "your own /work steps" },
      { key: "work_days", value: ["mon", "tue"], source: "default", default: ["mon", "tue"], help: "work weekdays" },
    ];
    vi.stubGlobal("fetch", vi.fn(() => Promise.resolve(new Response(JSON.stringify({ settings }), { status: 200 }))));
    render(<SettingsEditor />);
    const row = (await screen.findByText("work_steps")).closest("tr")!;
    const shown = row.querySelectorAll("td")[1].textContent ?? "";
    expect(shown).not.toContain("[object Object]");
    expect(JSON.parse(shown)).toEqual(steps);
    const plain = screen.getByText("work_days").closest("tr")!;
    expect(plain.querySelectorAll("td")[1].querySelector("code")).toHaveTextContent("mon,tue");
    expect(plain.querySelectorAll("td")[1]).toHaveTextContent(/^mon,tue$/);
    fireEvent.click(within(row).getByRole("button", { name: "Change" }));
    const input = screen.getByLabelText("New value for work_steps") as HTMLInputElement;
    expect(JSON.parse(input.value)).toEqual(steps);
  });
});
