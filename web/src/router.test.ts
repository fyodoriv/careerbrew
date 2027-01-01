import { describe, expect, it } from "vitest";
import { detailsFor, isBlocked, menuFor, parseHash, parseState, tabsFor, VIEWS, withState } from "./router";

describe("parseHash", () => {
  it("maps every view id and falls back to Today", () => {
    for (const v of VIEWS) expect(parseHash(`#/${v.id}`).view).toBe(v.id);
    expect(parseHash("").view).toBe("today");
    expect(parseHash("#/nonsense").view).toBe("today");
  });
  it("reads a decoded parameter for company pages", () => {
    expect(parseHash("#/interviews/Example%20Co")).toEqual({ view: "interviews", param: "Example Co" });
  });
  it("reads the route before the view's state (issue #146)", () => {
    expect(parseHash("#/today?suggestions=2")).toEqual({ view: "today", param: undefined });
    expect(parseHash("#/notifications/n-1?open=2")).toEqual({ view: "notifications", param: "n-1" });
    expect(parseHash("#/?stale-sources=2").view).toBe("today");
  });
});

describe("the view's state in the hash (issue #146)", () => {
  it("keeps bare tokens only, so typed text never lands in the URL", () => {
    expect(parseState("#/today?suggestions=2&suggestions-filter=agent-task")).toEqual({ suggestions: "2", "suggestions-filter": "agent-task" });
    expect(parseState("#/today")).toEqual({});
    // Upper case, spaces, encoded text, a second "=", an empty value, and a key ending in "token" are all dropped.
    expect(parseState("#/today?q=Example%20Co&Big=1&a=b=c&e=&mytoken=x&ok=1")).toEqual({ ok: "1" });
  });

  it("writes sorted keys after the route, drops nulls and anything not bare, and keeps the route", () => {
    expect(withState("#/today", { suggestions: "2" })).toBe("#/today?suggestions=2");
    expect(withState("#/today?suggestions=2", { "open-asks": "3", suggestions: null })).toBe("#/today?open-asks=3");
    expect(withState("#/today?suggestions=2", { suggestions: null })).toBe("#/today");
    expect(withState("#/interviews/Example%20Co", { companies: "2" })).toBe("#/interviews/Example%20Co?companies=2");
    expect(withState("#/library", { filter: "my private note" })).toBe("#/library");
    expect(withState("#/today", { token: "abc", "x-token": "abc" })).toBe("#/today");
    expect(withState("", { days: "14" })).toBe("#/?days=14");
  });

  it("a written state reads back the same", () => {
    const hash = withState("#/week", { days: "14", rows: "3" });
    expect(parseState(hash)).toEqual({ days: "14", rows: "3" });
    expect(parseHash(hash).view).toBe("week");
  });
});

describe("the panel's navigation (US-124, issue #65)", () => {
  const ids = (views: { id: string }[]) => views.map((v) => v.id);
  const menu = (role: string | null | undefined) => menuFor(VIEWS, role).map((g) => `${g.group}: ${ids(g.views).join(",")}`);

  it("gives every view exactly one place: a tab, a detail of a tab, or the menu", () => {
    for (const v of VIEWS) expect(["tab" in v, "home" in v, "menu" in v].filter(Boolean), v.id).toHaveLength(1);
  });

  it("shows three tabs on a personal machine, and history, evidence and tools in the menu", () => {
    expect(ids(tabsFor(VIEWS, "personal"))).toEqual(["today", "jobs", "practice"]);
    expect(menu("personal")).toEqual(["History and plans: dashboard,goals,week,review,reports", "Work evidence: work", "Tools and settings: indie,actions,setup"]);
    expect(ids(detailsFor(VIEWS, "today", "personal"))).toEqual(["standup", "notifications"]);
    expect(ids(detailsFor(VIEWS, "jobs", "personal"))).toEqual(["interviews"]);
    expect(ids(detailsFor(VIEWS, "practice", "personal"))).toEqual(["library"]);
  });

  it("leaves out every job-hunt view unless the role is confirmed personal (#3275)", () => {
    expect(VIEWS.filter((v) => isBlocked(v, "corporate")).map((v) => v.id)).toEqual(["search", "jobs", "interviews", "library", "indie"]);
    for (const role of ["corporate", null, "unknown"]) {
      expect(ids(tabsFor(VIEWS, role))).toEqual(["today", "practice"]);
      expect(menu(role)).toEqual(["History and plans: dashboard,goals,week,review,reports", "Work evidence: work", "Tools and settings: actions,setup"]);
      expect(detailsFor(VIEWS, "jobs", role)).toEqual([]);
      expect(detailsFor(VIEWS, "practice", role)).toEqual([]);
    }
  });

  it("keeps pages that repeat their tab out of navigation, at their old address", () => {
    const reachable = [...tabsFor(VIEWS, "personal"), ...["today", "jobs", "practice"].flatMap((t) => detailsFor(VIEWS, t, "personal")), ...menuFor(VIEWS, "personal").flatMap((g) => g.views)];
    expect(ids(VIEWS.filter((v) => !reachable.includes(v)))).toEqual(["teach", "workday", "search"]);
    for (const id of ["teach", "workday", "search"]) expect(parseHash(`#/${id}`).view).toBe(id);
  });

  it("shows nothing until the role is known, so no blocked link flashes", () => {
    expect(tabsFor(VIEWS, undefined)).toEqual([]);
    expect(menuFor(VIEWS, undefined)).toEqual([]);
  });

  it("says what Actions is for in the first line under its title", () => {
    expect(VIEWS.find((v) => v.id === "actions")!.hint).toMatch(/^Run any careerbrew command from the browser/);
  });
});
