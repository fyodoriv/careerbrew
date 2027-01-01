import { expect, test } from "@playwright/test";
import type { Page } from "@playwright/test";
import { NOW, TOKEN } from "../playwright.config";
import { indieBoard } from "./indie-board";

// US-119: the Indie view shows every personal project at once. The seed has no personal repos, so the empty state
// and Refresh run on the real server; the full board is a synthetic answer to /api/indie.

const errorsOf = new WeakMap<Page, string[]>();

test.beforeEach(async ({ page }) => {
  const errors: string[] = [];
  page.on("console", (m) => m.type() === "error" && !/Failed to load resource/.test(m.text()) && errors.push(m.text()));
  page.on("pageerror", (e) => errors.push(e.message));
  errorsOf.set(page, errors);
});

test.afterEach(async ({ page }) => {
  expect(errorsOf.get(page)).toEqual([]);
});

const summary = (page: Page) => page.getByRole("region", { name: "All projects" });
const cards = (page: Page) => page.getByRole("region", { name: "Projects", exact: true });

test("Indie: Refresh reads every repo again and shows the fresh answer", async ({ page }) => {
  await page.goto(`/#/indie&token=${TOKEN}`);
  await expect(summary(page).getByText("careerbrew indie scan")).toBeVisible();
  const ran = page.waitForRequest((r) => r.method() === "POST" && r.url().endsWith("/api/actions/indie.dashboard"));
  const fresh = page.waitForResponse((r) => r.request().method() === "GET" && r.url().endsWith("/api/indie") && r.ok());
  await summary(page).getByRole("button", { name: "Refresh" }).click();
  const body = (await ran).postDataJSON() as { values: Record<string, unknown> };
  expect(body.values).toEqual({ refresh: true });
  await fresh;
  await expect(summary(page).getByRole("button", { name: "Refresh" })).toBeEnabled();
  await expect(summary(page).getByRole("alert")).toHaveCount(0);
});

test("Indie: a failed Refresh shows the command's error and keeps the current board", async ({ page }) => {
  const board = indieBoard(NOW.slice(0, 10));
  let reads = 0;
  await page.route("**/api/indie", (route) => {
    reads += 1;
    return route.fulfill({ contentType: "application/json", body: JSON.stringify(board) });
  });
  await page.route("**/api/actions/indie.dashboard", (route) =>
    route.fulfill({
      contentType: "application/json",
      body: JSON.stringify({
        action: "indie.dashboard",
        argv: ["careerbrew", "indie", "dashboard", "--refresh"],
        exit: 2,
        output: "error: DashboardError: synthetic refresh failure\n",
      }),
    }),
  );
  await page.goto(`/#/indie&token=${TOKEN}`);
  await expect(summary(page).locator("tbody tr")).toHaveCount(3);
  const before = reads;
  await summary(page).getByRole("button", { name: "Refresh" }).click();
  const alert = summary(page).getByRole("alert");
  await expect(alert).toHaveText("DashboardError: synthetic refresh failure. Fix: reload the page and try again.");
  await expect(summary(page).getByRole("button", { name: "Refresh" })).toBeEnabled();
  await expect(summary(page).locator("tbody tr")).toHaveCount(3);
  expect(reads).toBe(before);
});

test("Indie: every project at once, the ones that need you first, each fact with its source or why it is unknown", async ({ page }) => {
  const board = indieBoard(NOW.slice(0, 10));
  await page.route("**/api/indie", (route) => route.fulfill({ contentType: "application/json", body: JSON.stringify(board) }));
  await page.goto(`/#/indie&token=${TOKEN}`);
  const rows = summary(page).locator("tbody tr");
  await expect(rows).toHaveCount(3);
  await expect(rows.first()).toHaveAttribute("data-project", "synth-api");
  await expect(rows.first().locator("[data-attention]")).toHaveAttribute("data-attention", "now");
  await expect(summary(page).locator("tfoot [data-totals]")).toContainText("Total (3)");
  await expect(summary(page).locator("tfoot [data-totals]")).toContainText("1 need you now");

  const api = cards(page).locator('[data-project="synth-api"]');
  await expect(api.getByText("CI is red on main")).toBeVisible();
  await expect(api.locator('[data-fact="users"]')).toContainText("128");
  await expect(api.locator('[data-fact="users"]')).toContainText("+13%");
  await expect(api.locator('[data-fact="mrr"]')).toContainText("−4%");
  await expect(api.locator('[data-fact="rust"]')).toContainText("62.5% of the code");
  await expect(api.locator('[data-fact="deadline"]')).toContainText("3 days late");
  await expect(api.locator('[data-fact="mrr"]')).toContainText("stripe");

  const tool = cards(page).locator('[data-project="synth-tool"]');
  await expect(tool.locator('[data-fact="license"]')).toHaveAttribute("data-known", "no");
  await expect(tool.locator('[data-fact="license"]')).toContainText("all rights reserved");
  await expect(tool.locator('[data-fact="users"]')).toContainText("--users-command");
  await expect(tool.locator('[data-fact="tasks_open"]')).toContainText("Jira tasks are not counted here");
  // Dates read as "Tue Mar 12", never ISO.
  await expect(cards(page)).not.toContainText(/\d{4}-\d{2}-\d{2}T/);
});

test("Indie: hidden and refused on a corporate machine", async ({ page }) => {
  await page.context().route("**/api/overview", async (route) => {
    const res = await route.fetch();
    await route.fulfill({ response: res, json: { ...(await res.json()), role: "corporate" } });
  });
  await page.goto(`/#/dashboard&token=${TOKEN}`);
  await page.getByRole("button", { name: "History, tools and settings" }).click();
  await expect(page.getByRole("navigation", { name: "Views" }).getByRole("link", { name: "Work", exact: true })).toBeVisible();
  await expect(page.getByRole("navigation", { name: "Views" }).getByRole("link", { name: "Indie" })).toHaveCount(0);
});
