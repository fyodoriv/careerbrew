import { expect, test } from "@playwright/test";
import type { Page } from "@playwright/test";
import { NOW, TOKEN } from "../playwright.config";
import { indieBoard } from "./indie-board";

// Issue #1624: a person reads words, never ids. This opens every view on synthetic data, collects the ids the
// server sent (indie project ids, action names, setting keys, and enum values), and fails when one shows as text.
// Text in code and pre is a command a person types, so it keeps the id. Names the owner typed are not ids.

const VIEWS = ["dashboard", "teach", "today", "standup", "notifications", "goals", "week", "search", "jobs",
  "interviews", "practice", "library", "indie", "work", "workday", "work/projects", "review", "reports", "actions", "setup"];
const ID_FIELDS = new Set(["kind", "status", "state", "source", "level", "stage", "area", "role", "topic", "value", "reading",
  "origin", "tier", "chosen", "metric", "health", "allowed", "next_topic"]);
// English words a view writes itself ("now" on a badge, an action named "open", a "note" count) read as words.
// "careerbrew" is the product name; here it is also a checkout folder in a setting.
const PLAIN_WORDS = new Set(["none", "unknown", "yes", "no", "now", "open", "note", "careerbrew"]);

const ID = /^[a-z][a-z0-9._-]{1,59}$/;
const VERSION = /^v\d+(\.\d+)*$/;

interface Ids { words: Set<string> }

function collect(value: unknown, path: string, ids: Ids) {
  if (Array.isArray(value)) return value.forEach((v) => collect(v, path, ids));
  if (value === null || typeof value !== "object") return;
  for (const [key, v] of Object.entries(value)) {
    // The typical order is a plain list of step ids; no field name marks its items.
    if (key === "typical_order" && Array.isArray(v)) v.forEach((s: string) => ids.words.add(s));
    if (typeof v !== "string") { collect(v, path, ids); continue; }
    const known = ID_FIELDS.has(key) || key === "key" || (key === "name" && /[._]/.test(v))
      || (key === "id" && (path === "/api/indie" || /[._]/.test(v)));
    if (known && ID.test(v) && !VERSION.test(v) && !PLAIN_WORDS.has(v)) ids.words.add(v);
  }
}

// Every text a person reads in the page body, one entry per text node, filter options included.
function texts(page: Page): Promise<string[]> {
  return page.evaluate(() => {
    document.querySelectorAll("main details").forEach((d) => ((d as HTMLDetailsElement).open = true));
    const out: string[] = [];
    const walk = document.createTreeWalker(document.querySelector("main")!, NodeFilter.SHOW_TEXT);
    for (let node = walk.nextNode(); node; node = walk.nextNode()) {
      const parent = node.parentElement!;
      if (parent.closest("code, pre, kbd, textarea, script, style")) continue;
      if (!parent.closest("option") && !parent.checkVisibility()) continue;
      const text = (node.textContent ?? "").replace(/\s+/g, " ").trim();
      // The checklist marks completed steps on both Today and Dashboard.
      if (text === "done" && parent.matches('[data-block="first-run"] li[data-done="yes"] > .tag')) continue;
      if (text) out.push(text);
    }
    return out;
  });
}

// An id with a dot or an underscore is never prose, so it counts inside a sentence too. A plain word counts only
// when it is the whole text ("open" in a sentence is a word).
function shownIds(text: string, ids: Ids): string[] {
  const whole = text.replace(/ \(\d+\)$/, "").replace(/^[·: ]+|[·: ]+$/g, "");
  if (ids.words.has(whole)) return [whole];
  return [...ids.words].filter((id) => /[._]/.test(id) && text.split(/[^a-z0-9._-]+/).includes(id));
}

test("Labels: no view shows an id as text", async ({ page }) => {
  test.setTimeout(360_000);
  const ids: Ids = { words: new Set() };
  const reads: Promise<void>[] = [];
  page.on("response", (res) => {
    const path = new URL(res.url()).pathname;
    if (!path.startsWith("/api/") || !res.ok()) return;
    reads.push(res.json().then((body) => collect(body, path, ids), () => undefined));
  });
  // The seed has no personal repos, so the board is synthetic. It carries the labels the server would send.
  const board = indieBoard(NOW.slice(0, 10));
  // A project folder named like a word in the word list keeps its own name.
  board.projects.push({ ...board.projects[0], id: "gh" });
  await page.route("**/api/indie", (route) => route.fulfill({ json: withLabels(board) }));
  // The seed has no work steps: two synthetic ones make the page show its state words.
  await page.route("**/api/workday", async (route) => {
    const step = { step: "/standup", status: "done", summary: "", needs_you: "", link: "", started: "", ended: "", next: "", seconds: null };
    const body = await (await route.fetch()).json();
    await route.fulfill({ json: withLabels({ ...body, steps: [step, { ...step, step: "/inbox", status: "blocked" }] }) });
  });
  const found = new Map<string, string>();
  const seen: [string, string[]][] = [];
  await page.goto(`/#/dashboard&token=${TOKEN}`);
  for (const view of VIEWS) {
    await page.goto(`/#/${view}`);
    await expect(page.locator("main h1, main section").first()).toBeVisible();
    await expect(page.locator("main .skeleton-label")).toHaveCount(0, { timeout: 60_000 });
    seen.push([view, await texts(page)]);
    if (view === "indie") {
      const card = page.locator('article[data-project="gh"]');
      await expect(card.locator("h3")).toHaveText("Gh");
      await expect(card.locator("code").first()).toHaveText("gh");
    }
    if (view === "setup") {
      // A setting with no fixed list of choices is the person's own text: exact, in code.
      const ladder = page.locator("tr.setting-row").filter({ has: page.getByText("ladder", { exact: true }) });
      await expect(ladder.locator("td").nth(1).locator("code")).toHaveText("generic-swe");
    }
  }
  // A held-open request never sends its body: without a limit this wait ran into the test timeout.
  await Promise.race([Promise.all(reads), page.waitForTimeout(10_000)]);
  // Read the ids after every view: a view may show an id that only another view's answer named.
  for (const [view, list] of seen) for (const text of list) for (const id of shownIds(text, ids)) {
    found.set(`${view}: ${id}`, text.slice(0, 80));
  }
  expect(ids.words.size).toBeGreaterThan(20);
  console.log(`visible ids: ${found.size}`);
  // Each entry names the text the id was found in, so one run is enough to repair it.
  expect([...found].map(([where, text]) => `${where} in "${text}"`).sort()).toEqual([]);
});

// The server's rule for one object, for the synthetic board only (crates/web/src/labels.rs holds the real one).
function withLabels(value: unknown): unknown {
  // A project id never goes through the word list.
  if (Array.isArray(value)) return value.map(withLabels);
  if (value === null || typeof value !== "object") return value;
  const out: Record<string, unknown> = {};
  for (const [key, v] of Object.entries(value)) {
    out[key] = withLabels(v);
    if (typeof v === "string" && (ID_FIELDS.has(key) || key === "id") && ID.test(v) && !VERSION.test(v)) {
      const words = v.replace(/[._-]+/g, " ");
      out[`${key}_label`] = v === "gh" && !("path_exists" in value) ? "GitHub" : words[0].toUpperCase() + words.slice(1);
    }
  }
  return out;
}
