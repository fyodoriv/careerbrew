import AxeBuilder from "@axe-core/playwright";
import { expect } from "@playwright/test";
import type { Locator, Page } from "@playwright/test";
import { test } from "./comfort-fixtures";
import { openScreens } from "./comfort-screen";
import { inLanes, LANES } from "./lanes";
import { company, switchData } from "./switch-data";
import type { Payload } from "./switch-data";
import { writeFileSync, mkdirSync } from "node:fs";
import { OUT, TOKEN, TRACE_IN_SANDBOX } from "../playwright.config";
import { VIEWS } from "../src/router";
import { MENU } from "./open-view";

// The comfort budget (goal 2026-10-22, the ui-ux-rankings comfort patterns): every view, on a phone and a desktop,
// in light and dark, with reduced motion, after it has loaded:
//   0 serious or critical axe problems, 0 text under 14 px, 0 text that spills out of its box, 0 sideways scroll,
//   and 0 click or touch targets under 44 px (desktop too, issue #284).
// It only reads, so it can run anywhere in the suite. Each run writes what it found and a screenshot per view to
// test-results/comfort/<mode>/ (the before/after pairs of a design change come from there).

// Each page waits for its own marker after the hash changes, so the checks never read the view before it.
// The seed is a personal machine: on a corporate one a blocked view keeps its title and h1 but not its content.
type Marker = (page: Page) => Promise<void>;
const titled = (label: string): Marker => async (page) => {
  await expect(page).toHaveTitle(`${label} · careerbrew`);
  await expect(page.locator("main h1")).toHaveText(label);
};
const PAGES: { name: string; hash: string; ready: Marker }[] = [
  ...VIEWS.map((v) => ({ name: v.id, hash: `#/${v.id}`, ready: titled(v.label) })),
  { name: "company", hash: "#/interviews/Datadog", ready: async (page) => { await expect(page.getByRole("heading", { name: "Interview loop: Datadog" })).toBeVisible(); } },
  { name: "action-form", hash: "#/actions/work.task", ready: async (page) => { await expect(page.getByRole("button", { name: "Run", exact: true })).toBeVisible(); } },
  { name: "repair-form", hash: "#/actions/day.start", ready: async (page) => {
    await page.getByLabel("Filter actions").fill("day.start");
    await page.getByRole("button", { name: "Day start", exact: true }).click();
    await expect(page.getByRole("form", { name: "Run Day start" })).toBeVisible();
  } },
];

const MIN_TEXT = 14;
const MIN_TARGET = 44;

const MODES = [
  { name: "phone-light", width: 375, height: 812, scheme: "light" as const, touch: true },
  { name: "phone-dark", width: 375, height: 812, scheme: "dark" as const, touch: true },
  { name: "desktop-light", width: 1280, height: 900, scheme: "light" as const, touch: false },
  { name: "desktop-dark", width: 1280, height: 900, scheme: "dark" as const, touch: false },
];

async function settle(page: Page, p: (typeof PAGES)[number]) {
  const stays = await page.evaluate((h) => {
    const same = window.location.hash.split("/")[1] === h.split("/")[1];
    window.location.hash = h;
    return same;
  }, p.hash);
  // A view that is already open keeps its state (the Actions view keeps its picked action), and which lane gets a
  // page differs from run to run: load it fresh, so every walk sees the same page.
  if (stays) await page.reload();
  await p.ready(page);
  await expect(page.locator(".skeleton")).toHaveCount(0);
  await expect(page.getByText("refreshing…")).toHaveCount(0);
  await page.evaluate(() => document.fonts.ready);
}

// Visible text smaller than MIN_TEXT, one line per distinct element kind (tag.class) with a sample.
async function smallText(page: Page): Promise<string[]> {
  return page.evaluate((min) => {
    const seen = new Map<string, string>();
    for (const el of document.querySelectorAll<HTMLElement>("body *")) {
      const own = [...el.childNodes].some((n) => n.nodeType === Node.TEXT_NODE && n.textContent!.trim());
      if (!own || !el.getClientRects().length) continue;
      const cs = getComputedStyle(el);
      if (cs.visibility === "hidden" || cs.opacity === "0" || el.closest("[aria-hidden=true], .sr-only")) continue;
      const size = parseFloat(cs.fontSize);
      if (size >= min) continue;
      const key = `${el.tagName.toLowerCase()}${el.className && typeof el.className === "string" ? "." + el.className.trim().split(/\s+/).join(".") : ""} ${size}px`;
      if (!seen.has(key)) seen.set(key, el.textContent!.trim().slice(0, 40));
    }
    // form controls hold their text in a value, not a child node (and iOS zooms into an input under 16 px)
    for (const el of document.querySelectorAll<HTMLElement>("input:not([type=checkbox]):not([type=radio]):not([type=hidden]), select, textarea")) {
      const size = parseFloat(getComputedStyle(el).fontSize);
      if (el.getClientRects().length && size < min) seen.set(`${el.tagName.toLowerCase()} ${size}px`, el.getAttribute("aria-label") ?? "");
    }
    return [...seen].map(([k, v]) => `${k} "${v}"`);
  }, MIN_TEXT);
}

// Controls whose tap area is under MIN_TARGET in either direction. A checkbox or radio counts its label's box.
async function smallTargets(page: Page): Promise<string[]> {
  return page.evaluate((min) => {
    const out = new Set<string>();
    const sel = "a[href], button, input:not([type=hidden]), select, textarea, summary, [role=button], [role=tab], [tabindex='0']";
    for (const el of document.querySelectorAll<HTMLElement>(sel)) {
      if (!el.getClientRects().length || el.closest("[aria-hidden=true], [inert]")) continue;
      const box = (el.matches("input[type=checkbox], input[type=radio]") && el.closest("label")) || el;
      const r = box.getBoundingClientRect();
      // a link inside a sentence needs the height, not the width (WCAG 2.5.8 exempts targets in a sentence)
      const inSentence = el.matches("p a, dd a, .callout a") && [...el.parentElement!.childNodes].some((n) => n.nodeType === Node.TEXT_NODE && n.textContent!.trim());
      if ((r.width >= min || inSentence) && r.height >= min) continue;
      const name = (el.getAttribute("aria-label") || el.textContent || (el as HTMLInputElement).placeholder || el.tagName).trim().slice(0, 30);
      out.add(`${el.tagName.toLowerCase()} "${name}" ${Math.round(r.width)}x${Math.round(r.height)}`);
    }
    return [...out];
  }, MIN_TARGET);
}

// Text wider than its own box: it spills over its neighbours without scrolling, so the sideways check misses it
// (the blind judge found "goal:promotion" over the Week columns). A number cell that breaks a number counts too.
async function spills(page: Page): Promise<string[]> {
  return page.evaluate(() => {
    const out = new Set<string>();
    for (const el of document.querySelectorAll<HTMLElement>("main *")) {
      const own = [...el.childNodes].some((n) => n.nodeType === Node.TEXT_NODE && n.textContent!.trim());
      if (!own || !el.getClientRects().length || getComputedStyle(el).display === "inline" || el.closest(".sr-only")) continue;
      const what = `${el.tagName.toLowerCase()}${typeof el.className === "string" && el.className ? "." + el.className.trim().split(/\s+/).join(".") : ""}`;
      if (el.scrollWidth > el.clientWidth + 1 && getComputedStyle(el).textOverflow !== "ellipsis") out.add(`${what} "${el.textContent!.trim().slice(0, 30)}" spills ${el.scrollWidth - el.clientWidth}px`);
      if (el.matches("td.num")) {  // a number on more than one line
        const range = document.createRange();
        range.selectNodeContents(el);
        const lines = new Set([...range.getClientRects()].filter((r) => r.width).map((r) => Math.round(r.top)));
        if (lines.size > 1) out.add(`${what} "${el.textContent!.trim()}" breaks a number`);
      }
    }
    // an inline element (a link, code, an id) wider than the block it sits in
    for (const el of document.querySelectorAll<HTMLElement>("main *")) {
      if (!/^inline/.test(getComputedStyle(el).display) || !el.textContent!.trim() || el.closest(".sr-only")) continue;
      let box = el.parentElement!;
      while (getComputedStyle(box).display === "inline" && box.parentElement) box = box.parentElement;
      const r = el.getBoundingClientRect(), b = box.getBoundingClientRect();
      if (!r.width || r.right <= b.right + 1) continue;
      const ox = getComputedStyle(box).overflowX;
      if (ox === "visible") out.add(`${el.tagName.toLowerCase()} "${el.textContent!.trim().slice(0, 30)}" spills past its box`);
      else if ((ox === "hidden" || ox === "clip") && getComputedStyle(box).textOverflow !== "ellipsis") out.add(`${el.tagName.toLowerCase()} "${el.textContent!.trim().slice(0, 30)}" is cut off by its box`);
    }
    return [...out];
  });
}

// A raw ISO date the owner reads ("due 2026-10-21"): the UI says "Wed Oct 21" (keepDates, dates.ts). Typed values
// (inputs), code, and imported pages (the owner's own text) keep theirs.
async function isoDates(page: Page): Promise<string[]> {
  return page.evaluate(() => {
    const out = new Set<string>();
    const walk = document.createTreeWalker(document.querySelector("main")!, NodeFilter.SHOW_TEXT);
    for (let n = walk.nextNode(); n; n = walk.nextNode()) {
      const el = n.parentElement!;
      if (!el.getClientRects().length || el.closest("input, textarea, select, code, pre, .prose, .page, .sr-only, [aria-hidden=true]")) continue;
      if (/\d{4}-\d{2}-\d{2}/.test(n.textContent!)) out.add(`${el.tagName.toLowerCase()} "${n.textContent!.trim().slice(0, 40)}"`);
    }
    return [...out];
  });
}

async function sideways(page: Page): Promise<boolean> {
  return page.evaluate(() => document.documentElement.scrollWidth > document.documentElement.clientWidth + 1);
}

for (const mode of MODES) {
  test(`all pages meet the comfort budget (${mode.name})`, async ({ screen }) => {
    test.setTimeout(240_000);
    const errors: string[] = [];
    const open = async () => {
      const page = await screen({ viewport: { width: mode.width, height: mode.height }, colorScheme: mode.scheme, reducedMotion: "reduce", hasTouch: mode.touch });
      page.on("pageerror", (e) => errors.push(e.message));
      page.on("console", (m) => m.type() === "error" && !TRACE_IN_SANDBOX.test(m.text()) && errors.push(m.text()));
      await page.goto(`/#token=${TOKEN}`);
      return page;
    };
    // The checks only read, so a few browser pages walk the views at once (lanes.ts).
    const pages = await openScreens(LANES, open);
    const dir = `${OUT}/comfort/${mode.name}`;
    mkdirSync(dir, { recursive: true });
    const found: Record<string, { axe: string[]; text: string[]; targets: string[]; spills: string[]; dates?: string[]; sideways: boolean }> = {};
    let page = pages[0]; // the page that walked the last view: the menu is measured there
    const checked = await inLanes(PAGES, LANES, async (p, lane) => {
      const own = pages[lane];
      if (p === PAGES[PAGES.length - 1]) page = own;
      await settle(own, p);
      // every folded part open, so its content is checked too
      await own.evaluate(() => document.querySelectorAll("details").forEach((d) => { d.open = true; }));
      const axe = await new AxeBuilder({ page: own }).withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"]).analyze();
      const result = {
        axe: axe.violations.filter((v) => v.impact === "serious" || v.impact === "critical")
          .map((v) => `${v.id}: ${v.nodes.slice(0, 3).map((n) => n.target.join(" ")).join(" | ")}`),
        text: await smallText(own),
        targets: await smallTargets(own),
        spills: await spills(own),
        dates: await isoDates(own),
        sideways: await sideways(own),
      };
      await own.screenshot({ path: `${dir}/${p.name}.png`, fullPage: true });
      return result;
    });
    PAGES.forEach((p, i) => { found[p.name] = checked[i]; });
    // On a phone, open the menu once and measure its links too.
    if (mode.touch) {
      await page.getByRole("button", { name: MENU }).click();
      await expect(page.locator("#views-menu")).toBeVisible();
      found.menu = { axe: [], text: await smallText(page), targets: await smallTargets(page), spills: await spills(page), sideways: await sideways(page) };
      await page.screenshot({ path: `${dir}/menu.png` });
      await page.getByRole("button", { name: MENU }).click();
    }
    writeFileSync(`${dir}/found.json`, JSON.stringify(found, null, 2));
    // The number of today, in the log: each small control once per page, and each different control once.
    const low = Object.values(found).flatMap((f) => f.targets);
    console.log(`comfort ${mode.name}: ${low.length} targets under ${MIN_TARGET}px, ${new Set(low).size} different`);
    const problems = Object.entries(found).flatMap(([name, f]) => [
      ...f.axe.map((x) => `${name}: axe ${x}`),
      ...f.text.map((x) => `${name}: text under ${MIN_TEXT}px: ${x}`),
      ...f.targets.map((x) => `${name}: target under ${MIN_TARGET}px: ${x}`),
      ...f.spills.map((x) => `${name}: text spills: ${x}`),
      ...(f.dates ?? []).map((x) => `${name}: an ISO date in the UI: ${x}`),
      ...(f.sideways ? [`${name}: scrolls sideways`] : []),
    ]);
    expect(problems, `comfort budget problems (${mode.name}); details in ${dir}/found.json`).toEqual([]);
    expect(errors).toEqual([]);
  });
}

// The pairs of click areas that cover each other.
const covering = (links: Locator) => links.evaluateAll((els) => {
  const boxes = els.map((e) => ({ name: e.textContent!.trim(), r: e.getBoundingClientRect() })).filter((b) => b.r.width);
  return boxes.flatMap((a, i) => boxes.slice(i + 1)
    .filter((b) => Math.min(a.r.right, b.r.right) - Math.max(a.r.left, b.r.left) > 0.5 && Math.min(a.r.bottom, b.r.bottom) - Math.max(a.r.top, b.r.top) > 0.5)
    .map((b) => `"${a.name}" covers "${b.name}"`));
});

// A size check cannot see a link that another link covers, so these stacked links are measured against each other.
test("neighbour links in the job switch, the guide list and a source list do not cover each other", async ({ screen }) => {
  for (const mode of MODES.filter((m) => m.scheme === "light")) {
    const page = await screen({ viewport: { width: mode.width, height: mode.height }, hasTouch: mode.touch });
    await page.route("**/api/jobs/search", async (route) => {
      const res = await route.fetch();
      const d = (await res.json()) as Payload;
      const data = switchData(d.today);
      data.ask.push(company("Fabrikam", 0, 8, "ask", { canada_note: "Names Remote, no country" }));
      d.switch = data;
      await route.fulfill({ response: res, json: d });
    });
    await page.route("**/api/teach", async (route) => {
      const res = await route.fetch();
      const d = (await res.json()) as { step: object };
      const guides = ["First guide", "Second guide"].map((title, i) => ({ title, url: `https://learn.example.com/${i}` }));
      d.step = { ...d.step, kind: "lesson", lesson: "A synthetic lesson.", prompt: "Explain it", guides, example: undefined };
      await route.fulfill({ response: res, json: d });
    });
    await page.goto(`/#/search&token=${TOKEN}`);
    const rows = page.locator("main .switch :is(td, li) a");
    await expect(rows.filter({ hasText: "Job post" }).first()).toBeVisible();
    await page.evaluate(() => document.querySelectorAll("details").forEach((d) => { d.open = true; }));
    expect(await covering(rows), `job switch links (${mode.name})`).toEqual([]);
    await page.evaluate(() => { window.location.hash = "#/teach"; });
    const guides = page.locator("main .guides a");
    await expect(guides).toHaveCount(2);
    expect(await covering(guides), `guide links (${mode.name})`).toEqual([]);
    await page.evaluate(() => { window.location.hash = "#/interviews/Datadog"; });
    const sources = page.getByRole("region", { name: "Sources" });
    await sources.locator("summary").click();
    await expect(sources.getByRole("link").nth(1)).toBeVisible();
    expect(await covering(sources.getByRole("link")), `source links (${mode.name})`).toEqual([]);
  }
});

test("the desktop top bar and its open menu show every link without a scroll", async ({ screen }) => {
  const page = await screen({ viewport: { width: 1280, height: 800 }, hasTouch: false });
  await page.goto(`/#token=${TOKEN}`);
  await page.getByRole("button", { name: MENU }).click();
  const nav = page.getByRole("navigation", { name: "Views" });
  await expect(nav.getByRole("link")).toHaveCount(VIEWS.filter((v) => !("home" in v)).length);
  await page.evaluate(() => document.fonts.ready);
  const wrong = await page.locator(".side a").evaluateAll((els, limit) => els.flatMap((el) => {
    const r = el.getBoundingClientRect();
    const fits = r.top >= 0 && r.bottom <= window.innerHeight && r.height >= limit;
    return fits ? [] : [`"${el.textContent!.trim()}" top ${Math.round(r.top)} bottom ${Math.round(r.bottom)} height ${Math.round(r.height)}`];
  }), MIN_TARGET);
  expect(wrong, "top bar and menu links at 1280x800").toEqual([]);
});

test("comfort budget: the narrow Jobs menu covers the steps behind it", async ({ screen }) => {
  const page = await screen({ viewport: { width: 752, height: 1090 } });
  await page.goto(`/#/jobs&token=${TOKEN}`);
  await expect(page.locator("main .phases li").first()).toBeVisible();
  await page.getByRole("button", { name: MENU }).click();
  const menu = page.locator(".side .menu");
  await expect(menu).toBeVisible();
  const exposed = await menu.evaluate(element => {
    const { left, top, bottom, right } = element.getBoundingClientRect();
    for (let y = top + 10; y < bottom - 10; y += 10) {
      for (let x = left + 10; x < right - 10; x += 10) {
        if (!element.contains(document.elementFromPoint(x, y))) return { x, y };
      }
    }
    return null;
  });
  expect(exposed).toBeNull();
});

// The phone shell: the three tabs stay visible; one button opens the rest, and opening a page closes it.
test("on a phone, the menu button opens the other pages, and opening one closes the menu", async ({ screen }) => {
  const page = await screen({ viewport: { width: 375, height: 812 }, hasTouch: true });
  await page.goto(`/#token=${TOKEN}`);
  const menu = page.getByRole("button", { name: MENU });
  const nav = page.getByRole("navigation", { name: "Views" });
  const work = nav.getByRole("link", { name: "Work", exact: true });
  await expect(menu).toHaveAttribute("aria-expanded", "false");
  await expect(nav.getByRole("link", { name: "Today", exact: true })).toBeVisible();
  await expect(work).toBeHidden();
  await menu.click();
  await expect(menu).toHaveAttribute("aria-expanded", "true");
  await work.click();
  await expect(page.getByRole("heading", { level: 1, name: "Work" })).toBeVisible();
  await expect(work).toBeHidden();
  await expect(menu).toHaveAttribute("aria-expanded", "false");
  // the view you are on closes the menu too: the route stays, so only the click can close it
  await menu.click();
  await work.click();
  await expect(work).toBeHidden();
  await page.screenshot({ path: `${OUT}/phone-menu.png` });
});

// Taps per everyday job (the KLM-style budget from the comfort patterns): each job counts its clicks and asserts
// the budget. The count is the steps written here, so the budget pins the path: a control that moves behind a
// fold fails its locator, not the count. These jobs change no seed state, so later files see the same data.
test("everyday jobs fit their tap budget on a phone", async ({ screen }) => {
  const page = await screen({ viewport: { width: 375, height: 812 }, hasTouch: true, permissions: ["microphone", "clipboard-read", "clipboard-write"] });
  await page.goto(`/#token=${TOKEN}`);
  await expect(page.getByRole("heading", { level: 1, name: "Today" })).toBeVisible();
  let taps = 0;
  const tap = async (l: ReturnType<Page["getByRole"]>) => { taps += 1; await l.click(); };
  const job = async (name: string, budget: number, run: () => Promise<void>) => {
    taps = 0;
    await run();
    expect(taps, `${name}: taps`).toBeLessThanOrEqual(budget);
  };
  await page.evaluate(() => { window.location.hash = "#/week"; });
  await job("open Today from another view", 1, async () => {
    await tap(page.getByRole("navigation", { name: "Views" }).getByRole("link", { name: "Today", exact: true }));
    await expect(page.getByRole("heading", { level: 1, name: "Today" })).toBeVisible();
  });
  await job("copy the PM update", 1, async () => {
    await tap(page.getByRole("button", { name: "Copy update", exact: true }));
    await expect(page.getByText("Copied, paste it in Slack")).toBeVisible();
  });
  await page.evaluate(() => { window.location.hash = "#/practice"; });
  await job("see a flashcard's answer", 1, async () => {
    await tap(page.getByRole("button", { name: "Show answer (Space)" }));
    await expect(page.getByRole("button", { name: /Good/ })).toBeVisible();
  });
});

test("comfort budget leaves no test-created contexts", async ({ browser }) => {
  const count = browser.contexts().length;
  mkdirSync(OUT, { recursive: true });
  writeFileSync(`${OUT}/comfort-context-count.json`, JSON.stringify(count));
  expect(count).toBe(0);
});
