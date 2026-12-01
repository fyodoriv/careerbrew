import type { IndieBoard, IndieProject } from "../src/api";

// US-118: a synthetic Indie board for the browser and visual tests. The seed has no personal repos (they would
// need git repos and gh), so the tests answer /api/indie with this board. Dates come from the test clock.

const shift = (today: string, days: number): string => {
  const d = new Date(`${today}T00:00:00Z`);
  d.setUTCDate(d.getUTCDate() + days);
  return d.toISOString().slice(0, 10);
};

const unknown = (why: string) => ({ value: null, source: "", why });

function project(today: string, id: string, over: Partial<IndieProject>): IndieProject {
  return {
    id, path_exists: true, read_at: `${today}T08:00:00+00:00`, cached: true,
    users: unknown(`no source: careerbrew indie bet ${id} --users-command '<command that prints the count>' or --users N`),
    mrr: unknown(`no source: careerbrew indie bet ${id} --mrr-stripe keychain:<item>, --mrr-command '<command>', or --mrr N`),
    revenue: { ...unknown(`no income recorded: careerbrew indie income --bet ${id}`), month: shift(today, -30).slice(0, 7) },
    open_source: { value: true, source: "gh", why: "", visibility: "public" },
    license: { value: "MIT", source: "gh", why: "" },
    ci: { value: "free (public repo)", source: "gh", why: "", status: "green", workflows: 1, branch: "main" },
    rust: { value: false, source: "gh", why: "", share_pct: 0 },
    stars: { value: 3, source: "gh", why: "" },
    open_prs: { value: 1, source: "gh", why: "" },
    outside_authors: { value: 0, source: "gh", why: "" },
    release: unknown("no release yet"),
    tasks: { value: "tasks-md", source: "TASKS.md", why: "", open: { value: 4, source: "TASKS.md", why: "" } },
    bet: { value: "active", source: "indie bets", why: "", kind: "product", hypothesis: "Synthetic owners pay for weekly reports", metric: "weekly users", success: 10, pivot: 3, lacks: [], held: false, reading: "WATCH", reading_at: `${shift(today, -2)}T09:00:00+00:00`, reading_change_pct: 20, deadline: shift(today, 40), days_left: 40 },
    goal: { value: "Ship the paid plan", source: "VISION.md", why: "" },
    next: { kind: "task", do: "Add the weekly report email" },
    last_commit: { value: `${shift(today, -1)}T15:00:00+00:00`, source: "git", why: "", days: 1 },
    outcomes: { value: 6, source: "git (feat, fix, perf)", why: "", days: 28 },
    agent_hours: { value: 9.5, source: "indie end", why: "", days: 28, per_outcome: 1.58 },
    attention: { level: "ok", label: "fine", reasons: [] },
    ...over,
  };
}

export function indieBoard(today: string): IndieBoard {
  const projects = [
    project(today, "synth-api", {
      ci: { value: "free (public repo)", source: "gh", why: "", status: "red", workflows: 2, branch: "main" },
      bet: { value: "active", source: "indie bets", why: "", kind: "product", hypothesis: "Teams pay for a hosted API", metric: "paying teams", success: 5, pivot: 1, lacks: [], held: false, reading: "PIVOT", reading_at: `${shift(today, -1)}T09:00:00+00:00`, reading_change_pct: -25, deadline: shift(today, -3), days_left: -3 },
      users: { value: 128, source: "command", why: "", change_pct: 12.5 },
      mrr: { value: 240, source: "stripe", why: "", change_pct: -4 },
      revenue: { value: 230, source: "indie income", why: "", month: shift(today, -30).slice(0, 7), change_pct: 15 },
      rust: { value: true, source: "gh", why: "", share_pct: 62.5 },
      release: { value: "v1.2.0", source: "gh", why: "", at: `${shift(today, -9)}T12:00:00Z` },
      attention: { level: "now", label: "needs you now", reasons: ["the deadline passed 3 days ago", "CI is red on main"] },
    }),
    project(today, "synth-notes", {
      attention: { level: "soon", label: "look soon", reasons: ["no users or revenue source"] },
      tasks: { value: "github-issues", source: "Agentfile.yaml", why: "", open: { value: 2, source: "gh (tasks.md label)", why: "" } },
    }),
    project(today, "synth-tool", {
      open_source: { value: false, source: "gh", why: "", visibility: "private" },
      license: unknown("no license file: the code is all rights reserved"),
      ci: { value: "none", source: "gh", why: "", status: "no checks", workflows: 0, branch: "main" },
      bet: { value: "proposed", source: "indie bets", why: "", kind: "", hypothesis: "", metric: "", success: null, pivot: null, lacks: ["kind", "hypothesis", "metric", "success", "pivot", "measure"], held: false, reading: "no-data", reading_at: "", reading_change_pct: null, deadline: "", days_left: null },
      goal: unknown("no goal: careerbrew indie bet synth-tool --goal '<next goal>', or a VISION.md"),
      next: { kind: "decide", do: "say how this repo leads to income: careerbrew indie bet synth-tool --hypothesis ..." },
      tasks: { value: "jira", source: ".tasksmd.json", why: "", open: unknown("Jira tasks are not counted here") },
      outcomes: { value: 0, source: "git (feat, fix, perf)", why: "", days: 28 },
      agent_hours: unknown("no session recorded in 28 days"),
      attention: { level: "soon", label: "look soon", reasons: ["the bet waits for its hypothesis"] },
    }),
  ];
  return {
    generated_at: `${today}T08:00:00+00:00`,
    cache_hours: 6,
    projects,
    totals: { projects: 3, users: 128, mrr: 240, revenue: 230, open_source: 2, ci_green: 1, rust: 1, open_tasks: 6, outcomes: 12, agent_hours: 19, needs_you: 1 },
  };
}
