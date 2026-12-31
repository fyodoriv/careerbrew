import type { ReactElement } from "react";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { Goal, Goals, Step, Teach } from "./api";
import { GoalsView, TeachView } from "./teach";
import { clearCache } from "./cache";

// Task goals-form-keeps-typed-text: a form in a block that shows the page's cached answer first (issue #142) keeps
// what the owner typed when the fresh answer replaces the cached one, and still takes the fresh lists.

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

const json = (body: unknown) => new Response(JSON.stringify(body));
const goals = (queue: Goal[], long_term: Goals["long_term"] = []): Goals => ({
  today: "2026-12-28", queue, long_term, upcoming: queue[0] ?? null, history: [], focus: { why: "synthetic focus", activities: [] }, days_left: null, kinds: ["interview", "learn", "custom"],
});
const goal = (title: string): Goal => ({ id: title.toLowerCase().replace(/\W+/g, "-"), kind: "learn", title, date: null, company: null, topics: [], minutes_per_day: 30 });

// Serves GET answers by path; a path in `held` waits until the returned release runs. Records every POST body.
function server(answers: Record<string, unknown>, held: string[] = []) {
  let release = () => {};
  const gate = new Promise<void>((r) => (release = r));
  const posts: Record<string, unknown>[] = [];
  vi.stubGlobal("fetch", vi.fn(async (url: string, init?: RequestInit) => {
    const path = String(url);
    if (path.endsWith("/api/tab-key")) return json({ key: null });
    if (init?.method === "POST") {
      const body = JSON.parse(String(init.body)) as { queue?: Goal[] };
      posts.push(body);
      const queue = (body.queue ?? []).map((g) => ({ ...g, id: g.id ?? goal(g.title).id }));
      return json(goals(queue));
    }
    if (held.includes(path)) await gate;
    return json(answers[path]);
  }));
  return { posts, release: () => release() };
}

// The page saw `cached` before (a view switch keeps it in memory); now it shows it while `fresh` is held.
async function showCachedThenHoldFresh(view: () => ReactElement, path: string, cached: unknown, fresh: unknown, ready: string, others: Record<string, unknown> = {}) {
  server({ ...others, [path]: cached });
  const first = render(view());
  await screen.findByText(ready);
  first.unmount();
  const s = server({ ...others, [path]: fresh }, [path]);
  render(view());
  expect(screen.getAllByText(/^Updated \d{2}:\d{2} · refreshing…$/).length).toBeGreaterThan(0);  // the cached answer, at once
  return s;
}
const freshArrived = () => waitFor(() => expect(screen.queryByText(/^Updated /)).toBeNull());

describe("Goals keeps typed text across the cached-to-fresh swap", () => {
  it("accepts Toronto's December 28 when a UTC browser has reached December 29", async () => {
    vi.setSystemTime(new Date("2026-12-29T00:30:00"));
    try {
      const s = server({ "/api/goals": goals([]) });
      render(<GoalsView />);
      const date = await screen.findByLabelText("Goal date");
      expect(date).toHaveAttribute("min", "2026-12-28");
      fireEvent.change(date, { target: { value: "2026-12-28" } });
      fireEvent.change(screen.getByLabelText("Goal kind"), { target: { value: "learn" } });
      fireEvent.change(screen.getByLabelText("Goal title"), { target: { value: "Practice" } });
      fireEvent.click(screen.getByRole("button", { name: "Save and re-plan" }));
      await screen.findByText(/^Saved\./);
      expect(s.posts[0].queue).toEqual([expect.objectContaining({ date: "2026-12-28" })]);
    } finally {
      vi.useRealTimers();
    }
  });

  it("lets the owner change minutes on an expired goal but rejects a different past date", async () => {
    const expired = { ...goal("Study trees"), date: "2001-01-01" };
    const s = server({ "/api/goals": goals([expired]) });
    render(<GoalsView />);
    fireEvent.click(await screen.findByRole("button", { name: "Edit Study trees" }));
    const date = screen.getByLabelText("Goal date");
    expect(date).toBeValid();
    fireEvent.change(date, { target: { value: "2001-01-02" } });
    expect(date).toBeInvalid();
    fireEvent.change(date, { target: { value: expired.date } });
    fireEvent.change(screen.getByLabelText("Minutes a day"), { target: { value: "45" } });
    fireEvent.click(screen.getByRole("button", { name: "Save and re-plan" }));
    await screen.findByText(/^Saved\./);
    expect(s.posts[0].queue).toEqual([expect.objectContaining({ date: expired.date, minutes_per_day: 45 })]);
  });

  it("keeps a title typed into the cached form, and the save sends it", async () => {
    const s = await showCachedThenHoldFresh(() => <GoalsView />, "/api/goals", goals([]), goals([]), "New goal");
    fireEvent.change(screen.getByLabelText("Goal title"), { target: { value: "Practice" } });
    s.release();
    await freshArrived();
    expect(screen.getByLabelText("Goal title")).toHaveValue("Practice");
    fireEvent.click(screen.getByRole("button", { name: "Save and re-plan" }));
    await screen.findByText(/now follow "Practice"/);
    expect((s.posts[0].queue as Goal[]).map((g) => g.title)).toEqual(["Practice"]);
  });

  it("takes goals added elsewhere from the fresh answer, so the save keeps them and the typed goal", async () => {
    const soon = goal("Onsite at Northwind");
    const later = goal("Cloud exam");  // the CLI or an agent added it after the page cached its answer
    const s = await showCachedThenHoldFresh(() => <GoalsView />, "/api/goals", goals([soon]), goals([soon, later], [{ text: "Lead the platform team" }]), "Onsite at Northwind");
    fireEvent.click(screen.getByRole("button", { name: "Add a goal" }));
    fireEvent.change(screen.getByLabelText("Goal title"), { target: { value: "Mock interview" } });
    s.release();
    expect(await screen.findByRole("button", { name: "Edit Cloud exam" })).toBeInTheDocument();
    expect(screen.getByText("Lead the platform team")).toBeInTheDocument();
    expect(screen.getByLabelText("Goal title")).toHaveValue("Mock interview");
    fireEvent.click(screen.getByRole("button", { name: "Save and re-plan" }));
    await screen.findByText(/^Saved\./);
    expect((s.posts[0].queue as Goal[]).map((g) => g.title)).toEqual(["Onsite at Northwind", "Cloud exam", "Mock interview"]);
  });

  it("keeps an edit of a goal that moved in the fresh answer on that same goal", async () => {
    const a = goal("Onsite at Northwind");
    const b = goal("Cloud exam");
    const first = goal("Phone screen at Contoso");  // added elsewhere, ahead of the goal being edited
    const s = await showCachedThenHoldFresh(() => <GoalsView />, "/api/goals", goals([a, b]), goals([first, a, b]), "Cloud exam");
    fireEvent.click(screen.getByRole("button", { name: "Edit Cloud exam" }));
    fireEvent.change(screen.getByLabelText("Goal title"), { target: { value: "Cloud exam, part 2" } });
    s.release();
    expect(await screen.findByRole("button", { name: "Edit Phone screen at Contoso" })).toBeInTheDocument();
    expect(screen.getByLabelText("Goal title")).toHaveValue("Cloud exam, part 2");
    fireEvent.click(screen.getByRole("button", { name: "Save and re-plan" }));
    await screen.findByText(/^Saved\./);
    expect((s.posts[0].queue as Goal[]).map((g) => g.title)).toEqual(["Phone screen at Contoso", "Onsite at Northwind", "Cloud exam, part 2"]);
  });

  it("keeps an edit of a goal removed elsewhere as a new goal, so the typed text is not lost", async () => {
    const a = goal("Onsite at Northwind");
    const b = goal("Cloud exam");
    const s = await showCachedThenHoldFresh(() => <GoalsView />, "/api/goals", goals([a, b]), goals([a]), "Cloud exam");
    fireEvent.click(screen.getByRole("button", { name: "Edit Cloud exam" }));
    fireEvent.change(screen.getByLabelText("Goal title"), { target: { value: "Cloud exam, part 2" } });
    s.release();
    await freshArrived();
    expect(screen.queryByRole("button", { name: "Edit Cloud exam" })).toBeNull();
    expect(screen.getByRole("heading", { name: "New goal" })).toBeInTheDocument();
    expect(screen.getByLabelText("Goal title")).toHaveValue("Cloud exam, part 2");
    fireEvent.click(screen.getByRole("button", { name: "Save and re-plan" }));
    await screen.findByText(/^Saved\./);
    expect((s.posts[0].queue as Goal[]).map((g) => g.title)).toEqual(["Onsite at Northwind", "Cloud exam, part 2"]);
  });
});

describe("Goals refuses a save on an old list (issue #3079)", () => {
  it("names the list it saw, and after a refusal shows the newest one", async () => {
    const [a, b] = [goal("Cloud exam"), goal("Added elsewhere")];
    let stored = [a];
    const posts: { seen?: { queue: Goal[] } }[] = [];
    vi.stubGlobal("fetch", vi.fn(async (url: string, init?: RequestInit) => {
      if (String(url).endsWith("/api/tab-key")) return json({ key: null });
      if (init?.method === "POST") {
        posts.push(JSON.parse(String(init.body)));
        return new Response(JSON.stringify({ error: "Your goals changed somewhere else, so nothing was saved" }), { status: 409 });
      }
      return json(String(url).endsWith("/api/goals") ? goals(stored) : {});
    }));
    render(<GoalsView />);
    const remove = await screen.findByRole("button", { name: "Remove Cloud exam" });
    stored = [a, b];
    fireEvent.click(remove);
    expect(await screen.findByRole("alert")).toHaveTextContent("changed somewhere else, so nothing was saved");
    expect(posts[0].seen?.queue).toEqual([a]);
    expect(await screen.findByRole("button", { name: "Remove Added elsewhere" })).toBeInTheDocument();
  });
});

describe("Teach me keeps typed text across the cached-to-fresh swap", () => {
  // The server stamps `started` on every read of the step, so the cached and the fresh answer differ only there.
  const lesson = (started: string): Teach => ({
    step: { kind: "lesson", title: "Lesson: hashing", why: "learn the idea first", started, pattern: "hashing", lesson: "Use a set.", prompt: "In one sentence, when would you use hashing?" } as Step,
    summary: { steps: 0, minutes: 0, by_kind: {}, mistake_repeat_rate: null },
    rules_version: "1",
  });
  const others = { "/api/goals": goals([goal("Practice")]), "/api/teach/improvements": { improvements: [] } };

  it("shows a lesson's guides as Read more links", async () => {
    const teach = lesson("2026-10-19T09:00:00+00:00");
    teach.step.guides = [{ title: "Hashing guide", url: "https://example.com/hashing" }];
    await showCachedThenHoldFresh(() => <TeachView />, "/api/teach", teach, teach, "Lesson: hashing", others);
    expect(screen.getByRole("link", { name: "Read more: Hashing guide" })).toHaveAttribute("href", "https://example.com/hashing");
  });

  it("keeps an explanation typed into the cached lesson step", async () => {
    const s = await showCachedThenHoldFresh(() => <TeachView />, "/api/teach", lesson("2026-10-19T09:00:00+00:00"), lesson("2026-10-19T09:00:07+00:00"), "Lesson: hashing", others);
    fireEvent.change(screen.getByLabelText("Explain it back"), { target: { value: "To check membership in O(1)." } });
    s.release();
    await freshArrived();
    expect(screen.getByLabelText("Explain it back")).toHaveValue("To check membership in O(1).");
    expect(screen.getByRole("button", { name: "I understand it" })).toBeEnabled();
  });
});

// Issue #857 (teach-draft-save-silent): a rejected teachDraft save must say "Not saved: <reason>" next to the
// editor, keep the typed code, and clear once a later keystroke saves.
describe("Teach me exercise draft saves (issue #857)", () => {
  const exerciseTeach = (id: string): Teach => ({
    step: {
      kind: "exercise", title: "Contains duplicate", why: "next in the curriculum", started: "2026-10-19T09:00:00+00:00", pattern: "arrays",
      exercise: {
        id, order: 1, pattern: "arrays", difficulty: "easy", title: "Contains duplicate",
        statement: "Return True if any value repeats.", signature: "def contains_duplicate(nums):", lesson: "",
        starter: "def contains_duplicate(nums):\n    pass\n", hints: [], tests: [],
      },
    },
    summary: { steps: 0, minutes: 0, by_kind: {}, mistake_repeat_rate: null },
    rules_version: "1",
  });

  function draftServer(teach: Teach, onDraft: (body: { id: string; code: string }, call: number) => Promise<Response> | Response, correct = true) {
    const drafts: { id: string; code: string }[] = [];
    vi.stubGlobal("fetch", vi.fn(async (url: string, init?: RequestInit) => {
      const path = String(url);
      if (path.endsWith("/api/tab-key")) return json({ key: null });
      if (path.endsWith("/api/teach/complete")) return json({
        next: teach.step, message: correct ? "All tests pass." : "Two tests failed.",
        result: {
          grade: correct
            ? { passed: 5, total: 5, correct, score: 0.9, style_checked: false, style: [] }
            : { passed: 3, total: 5, correct, score: 0.42, style: [] },
          failing: [],
        },
      });
      if (path.endsWith("/api/teach/draft") && init?.method === "POST") {
        const body = JSON.parse(String(init.body)) as { id: string; code: string };
        drafts.push(body);
        return onDraft(body, drafts.length);
      }
      if (path.endsWith("/api/teach")) return json(teach);
      if (path.endsWith("/api/goals")) return json(goals([goal("Practice")]));
      if (path.endsWith("/api/teach/improvements")) return json({ improvements: [] });
      throw new Error(`unexpected fetch: ${path}`);
    }));
    return drafts;
  }

  it.each([true, false])("shows unchecked style when Ruff did not run (correct=%s)", async (correct) => {
    draftServer(exerciseTeach("unchecked-style"), () => json({ saved: true }), correct);
    render(<TeachView />);
    fireEvent.click(await screen.findByRole("button", { name: "Run and submit" }));
    const style = await screen.findByRole("group", { name: "Style" });
    expect(style).toHaveTextContent(/^StyleNot checked$/);
  });

  it("Tab indents, and Escape then Tab or Shift+Tab leaves the editor (issue #3079)", async () => {
    const drafts = draftServer(exerciseTeach("editor-keys-3079"), () => json({ saved: true }));
    render(<TeachView />);
    const editor = await screen.findByRole("textbox", { name: "Your solution" });
    expect(editor).toHaveAccessibleDescription("Tab indents. To leave the editor, press Escape, then Tab.");
    expect(fireEvent.keyDown(editor, { key: "Tab" })).toBe(false); // taken: it indents
    for (const shiftKey of [false, true]) {
      fireEvent.keyDown(editor, { key: "Escape" });
      if (shiftKey) fireEvent.keyDown(editor, { key: "Shift", shiftKey });
      expect(fireEvent.keyDown(editor, { key: "Tab", shiftKey })).toBe(true); // left to the browser
    }
    expect(fireEvent.keyDown(editor, { key: "Tab" })).toBe(false);
    // The indent is saved on a timer: let it go out here, not into the next test's server.
    await waitFor(() => expect(drafts).toHaveLength(1), { timeout: 3000 });
  });

  it("shows Not saved with the fix when a save fails, keeps the code, and clears after the next keystroke saves", async () => {
    const id = "draft-save-retry-857";
    const drafts = draftServer(exerciseTeach(id), (_body, call) => call === 1
      ? new Response(JSON.stringify({ error: "synthetic broken drafts file" }), { status: 500 })
      : json({ saved: true }));
    render(<TeachView />);
    const editor = await screen.findByLabelText("Your solution");
    expect(screen.queryByRole("alert")).toBeNull();

    fireEvent.change(editor, { target: { value: "def contains_duplicate(nums):\n    return len(set(nums)) < len(nums)\n" } });
    const alert = await screen.findByRole("alert", {}, { timeout: 3000 });
    expect(alert).toHaveTextContent("Not saved:");
    expect(alert).toHaveTextContent("synthetic broken drafts file");
    expect(alert).toHaveTextContent("Fix:");
    expect(editor).toHaveValue("def contains_duplicate(nums):\n    return len(set(nums)) < len(nums)\n");

    fireEvent.change(editor, { target: { value: "def contains_duplicate(nums):\n    return len(set(nums)) != len(nums)\n" } });
    await waitFor(() => expect(drafts).toHaveLength(2), { timeout: 3000 });
    await waitFor(() => expect(screen.queryByRole("alert")).toBeNull());
    expect(drafts[1].code).toContain("!= len(nums)");
  });

  it("names the sign-in fix when a save fails with 401 after a restart", async () => {
    draftServer(exerciseTeach("draft-save-401-857"), () => new Response(JSON.stringify({ error: "sign in required" }), { status: 401 }));
    render(<TeachView />);
    const editor = await screen.findByLabelText("Your solution");
    fireEvent.change(editor, { target: { value: "def contains_duplicate(nums):\n    return True\n" } });
    const alert = await screen.findByRole("alert", {}, { timeout: 3000 });
    expect(alert).toHaveTextContent("Not saved:");
    expect(alert).toHaveTextContent("sign in required");
    expect(alert).toHaveTextContent("careerbrew open");
    expect(editor).toHaveValue("def contains_duplicate(nums):\n    return True\n");
  });

  it("ignores a failed save that a newer keystroke already replaced", async () => {
    let rejectFirst: (reason?: unknown) => void = () => {};
    const drafts = draftServer(exerciseTeach("draft-save-stale-857"), (_body, call) => call === 1
      ? new Promise<Response>((_resolve, reject) => { rejectFirst = reject; })
      : json({ saved: true }));
    render(<TeachView />);
    const editor = await screen.findByLabelText("Your solution");
    fireEvent.change(editor, { target: { value: "def contains_duplicate(nums):\n    seen = set()\n" } });
    await waitFor(() => expect(drafts).toHaveLength(1), { timeout: 3000 });

    fireEvent.change(editor, { target: { value: "def contains_duplicate(nums):\n    return False\n" } });
    await waitFor(() => expect(drafts).toHaveLength(2), { timeout: 3000 });
    rejectFirst(new TypeError("Failed to fetch"));
    await new Promise((r) => setTimeout(r, 20));
    expect(screen.queryByRole("alert")).toBeNull();
  });
});

// Issue #3101: a box whose read fails says so, with Retry; it never just disappears.
describe("Teach boxes show a failed read", () => {
  it.each([
    ["what the teacher noticed", "/api/teach/improvements", TeachView, { improvements: [{ signal: "slow", proposal: "Shorter drills" }] }, /What the teacher noticed/],
    ["Growing into AI engineering", "/api/growth", GoalsView, { error: "The growth report is empty." }, /The growth report is empty/],
  ] as const)("%s", async (label, path, View, answer, shown) => {
    clearCache();
    let fail = true;
    vi.stubGlobal("fetch", vi.fn((url: string) => {
      const p = String(url);
      if (p === path) return Promise.resolve(fail ? new Response(JSON.stringify({ error: "boom" }), { status: 500 }) : json(answer));
      const others: Record<string, unknown> = { "/api/goals": goals([]), "/api/teach": { step: { kind: "lesson", title: "Lesson", why: "w", started: "2026-10-19T09:00:00+00:00", lesson: "l", prompt: "p" }, summary: { steps: 0, minutes: 0, by_kind: {}, mistake_repeat_rate: null }, rules_version: "1" }, "/api/teach/improvements": { improvements: [] } };
      return Promise.resolve(json(others[p] ?? {}));
    }));
    render(<View />);
    const box = (await screen.findByText(`Could not load ${label}:`, { exact: false })).closest<HTMLElement>(".block-error")!;
    fail = false;
    fireEvent.click(within(box).getByRole("button", { name: "Retry" }));
    expect(await screen.findByText(shown)).toBeInTheDocument();
  });
});

it("keeps the goal and observations when the next step fails (#3276)", async () => {
  clearCache();
  vi.stubGlobal("fetch", vi.fn(async (url: string) => {
    if (url === "/api/teach") return new Response("{}", { status: 500 });
    return json(url === "/api/goals" ? goals([goal("Sample goal")]) : { improvements: [{ signal: "slow", proposal: "Shorter drills" }] });
  }));
  render(<TeachView />);
  expect(await screen.findByRole("alert")).toHaveTextContent("next step");
  expect(await screen.findByText("Sample goal")).toBeVisible();
  expect(await screen.findByText(/What the teacher noticed \(1\)/)).toBeVisible();
});

it("explains missing feedback without a loading message for empty observations (#3276)", async () => {
  vi.stubGlobal("fetch", vi.fn(async (url: string) => {
    if (url === "/api/teach") return new Response("{}", { status: 500 });
    return json(url === "/api/goals" ? goals([]) : { improvements: [] });
  }));
  render(<TeachView />);
  const feedback = screen.getByRole("region", { name: "Help the teacher improve" });
  expect(await within(feedback).findByText(/Retry.*feedback/)).toBeVisible();
  expect(feedback).not.toHaveTextContent(/Loading/);
});

describe("Teach me on a desktop panel writes code in Interview Vim", () => {
  const key = "a".repeat(32);
  const exercise = (id: string): Teach => ({
    step: {
      kind: "exercise", title: id, why: "next in the curriculum", started: "2026-10-19T09:00:00+00:00", pattern: "arrays",
      exercise: {
        id, order: 1, pattern: "arrays", difficulty: "easy", title: id,
        statement: `Statement of ${id}.`, signature: "def solve(nums):", lesson: "",
        starter: "def solve(nums):\n    pass\n", hints: [], tests: [],
      },
    },
    summary: { steps: 0, minutes: 0, by_kind: {}, mistake_repeat_rate: null },
    rules_version: "1",
  });
  const teacher = (role: string, vimStatus = 200) => {
    const state = { teach: exercise("contains-duplicate") };
    const posts: { path: string; body: unknown }[] = [];
    vi.stubGlobal("fetch", vi.fn(async (url: string, init?: RequestInit) => {
      const path = String(url);
      if (path.endsWith("/api/tab-key")) return json({ key: null });
      if (init?.method === "POST") {
        posts.push({ path, body: JSON.parse(String(init.body)) });
        return new Response(JSON.stringify({ message: "Requested Interview Vim in Orca." }), { status: vimStatus });
      }
      if (path.endsWith("/api/overview")) return json({ role, plugins: [], watcher: {} });
      if (path.endsWith("/api/teach")) return json(state.teach);
      if (path.endsWith("/api/goals")) return json(goals([]));
      return json({ improvements: [] });
    }));
    return { state, posts };
  };
  const open = (hash: string) => window.history.replaceState(null, "", hash);

  afterEach(() => {
    vi.restoreAllMocks();
    open("#/teach");
  });

  it("keeps the statement, has no code field, and sends this window's key with the shown exercise", async () => {
    open(`#/teach?panel=${key}`);
    const s = teacher("personal");
    render(<TeachView />);
    expect(await screen.findByText("Statement of contains-duplicate.")).toBeInTheDocument();
    fireEvent.click(await screen.findByRole("button", { name: "Practice in Interview Vim" }));
    expect(await screen.findByText("Requested Interview Vim in Orca.")).toBeInTheDocument();
    expect(screen.queryByRole("textbox", { name: "Your solution" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Run and submit" })).toBeNull();
    expect(screen.getByText("Grade my saved exercise contains-duplicate")).toBeInTheDocument();
    expect(s.posts).toEqual([{ path: "/api/desktop/vim", body: { window: key, expected: "contains-duplicate" } }]);
  });

  it("loads a changed exercise, and drops the reply about the old one", async () => {
    open(`#/teach?panel=${key}`);
    const s = teacher("personal");
    render(<TeachView />);
    fireEvent.click(await screen.findByRole("button", { name: "Practice in Interview Vim" }));
    await screen.findByText("Requested Interview Vim in Orca.");
    s.state.teach = exercise("two-sum");
    fireEvent.click(screen.getByRole("button", { name: "Load the current step" }));
    expect(await screen.findByText("Statement of two-sum.")).toBeInTheDocument();
    // The new problem appears before the machine role finishes loading.
    expect(await screen.findByText("Grade my saved exercise two-sum")).toBeInTheDocument();
    expect(screen.queryByText("Requested Interview Vim in Orca.")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Practice in Interview Vim" }));
    await screen.findByText("Requested Interview Vim in Orca.");
    expect(s.posts.map(post => post.body)).toEqual([
      { window: key, expected: "contains-duplicate" },
      { window: key, expected: "two-sum" },
    ]);
  });

  it("says why Vim did not open, and can leave an exercise that is no longer current", async () => {
    open(`#/teach?panel=${key}`);
    const s = teacher("personal", 502);
    render(<TeachView />);
    fireEvent.click(await screen.findByRole("button", { name: "Practice in Interview Vim" }));
    expect(await screen.findByText(/Check the current exercise/)).toBeInTheDocument();
    s.state.teach = { ...exercise("x"), step: { kind: "done", title: "Done for today", why: "nothing is due", started: "2026-10-19T10:00:00+00:00" } as Step };
    fireEvent.click(screen.getByRole("button", { name: "Load the current step" }));
    expect(await screen.findByText("nothing is due")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Practice in Interview Vim" })).toBeNull();
  });

  it("asks the chat to open the exercise on a corporate machine, where the button opens general practice", async () => {
    open(`#/teach?panel=${key}`);
    teacher("corporate");
    render(<TeachView />);
    expect(await screen.findByText("Open exercise contains-duplicate in Interview Vim")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Practice in Interview Vim" })).toBeNull();
    expect(screen.queryByRole("textbox", { name: "Your solution" })).toBeNull();
  });

  it("stays a desktop panel after a view change when tab storage is disabled", async () => {
    // Only the panel key is refused: the API client needs its own tab token.
    for (const method of ["getItem", "setItem"] as const) {
      const real = Storage.prototype[method] as (this: Storage, ...args: string[]) => string | null;
      vi.spyOn(Storage.prototype, method).mockImplementation(function (this: Storage, ...args: string[]) {
        if (args[0] === "careerbrew-panel") throw new Error("blocked");
        return real.apply(this, args) as never;
      });
    }
    open(`#/today?panel=${key}`);
    vi.resetModules();
    const fresh = await import("./teach");
    open("#/teach");
    teacher("corporate");
    render(<fresh.TeachView />);
    expect(await screen.findByText("Grade my saved exercise contains-duplicate")).toBeInTheDocument();
    expect(screen.queryByRole("textbox", { name: "Your solution" })).toBeNull();
  });
});
