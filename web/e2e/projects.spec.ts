import AxeBuilder from "@axe-core/playwright";
import { expect, test } from "@playwright/test";
import type { Page } from "@playwright/test";
import { NOW, TOKEN, TRACE_IN_SANDBOX } from "../playwright.config";

// US-107 (issue #520): the Projects page (`#/work/projects`, `/api/work/projects`) lists every project once in
// Active and Inactive groups. Deactivate requires a one-line reason and runs `work.project.deactivate`; Activate
// runs `work.project.activate`. Each test creates its own projects and removes them afterwards, so no seed row
// another spec reads is ever changed.

const HEADERS = { "X-Careerbrew-Token": TOKEN };
const OWNED = ["status-page-check", "status-page-archived", "status-page-prep", "status-page-check-v2"];

async function run(page: Page, action: string, values: Record<string, unknown>, confirm = false) {
  const res = await page.request.post(`/api/actions/${action}`, { headers: HEADERS, data: { values, confirm } });
  return (await res.json()) as { exit: number; output: string };
}

async function names(page: Page, status: "active" | "inactive"): Promise<string[]> {
  const res = await run(page, "work.project.list", { status, json: true });
  expect(res.exit, res.output).toBe(0);
  const { projects } = JSON.parse(res.output) as { projects: { name: string }[] };
  return projects.map((p) => p.name);
}

test.beforeEach(async ({ page }) => {
  const errors: string[] = [];
  page.on("console", (m) => m.type() === "error" && !/Failed to load resource/.test(m.text()) && !TRACE_IN_SANDBOX.test(m.text()) && errors.push(m.text()));
  page.on("pageerror", (e) => errors.push(e.message));
  (page as unknown as { __errors: string[] }).__errors = errors;
});

test.afterEach(async ({ page }) => {
  for (const name of OWNED) await run(page, "work.project.remove", { name, yes: true }, true);
  expect((page as unknown as { __errors: string[] }).__errors).toEqual([]);
});

const activeGroup = (page: Page) => page.getByRole("region", { name: /^Active \(\d+\)$/ });
const inactiveGroup = (page: Page) => page.getByRole("region", { name: /^Inactive \(\d+\)$/ });

test("Projects: deactivate with a required reason, list filters agree, and Activate restores the project", async ({ page }) => {
  expect((await run(page, "work.project.add", { name: "status-page-check", title: "Browser status check", group: "q4" })).exit).toBe(0);
  expect((await run(page, "work.project.add", { name: "status-page-archived" })).exit).toBe(0);
  expect((await run(page, "work.project.archive", { name: "status-page-archived" })).exit).toBe(0);

  await page.goto(`/#/work/projects&token=${TOKEN}`);
  await expect(page.getByRole("heading", { level: 1, name: "Projects" })).toBeVisible();
  await expect(activeGroup(page).locator('[data-project="status-page-check"]')).toContainText("Browser status check");
  const archived = inactiveGroup(page).locator('[data-project="status-page-archived"]');
  await expect(archived).toContainText("Reason: archived");
  expect(await names(page, "inactive")).toEqual(expect.arrayContaining(["status-page-archived"]));

  const check = activeGroup(page).locator('[data-project="status-page-check"]');
  await check.getByRole("button", { name: "Deactivate status-page-check" }).click();
  await expect(check.getByRole("button", { name: "Pause project" })).toBeDisabled();
  await check.getByRole("button", { name: "Cancel" }).click();
  await expect(check.getByLabel("Reason for pausing status-page-check")).toHaveCount(0);
  expect(await names(page, "active")).toContain("status-page-check");

  await check.getByRole("button", { name: "Deactivate status-page-check" }).click();
  await check.getByLabel("Reason for pausing status-page-check").fill("Paused from the Projects page");
  const [saved] = await Promise.all([
    page.waitForResponse((r) => r.url().endsWith("/api/actions/work.project.deactivate") && r.request().method() === "POST"),
    check.getByRole("button", { name: "Pause project" }).click(),
  ]);
  expect((await saved.json()).exit).toBe(0);
  const paused = inactiveGroup(page).locator('[data-project="status-page-check"]');
  await expect(paused).toContainText("Reason: Paused from the Projects page");
  await expect(paused).toContainText("Inactive since");
  expect(await names(page, "inactive")).toEqual(expect.arrayContaining(["status-page-archived", "status-page-check"]));
  expect(await names(page, "active")).not.toContain("status-page-check");

  const overlap = await run(page, "work.project.add", { name: "status-page-check-v2" });
  expect(overlap.exit).toBe(0);
  expect(overlap.output).toContain("overlaps an inactive project");

  const [activated] = await Promise.all([
    page.waitForResponse((r) => r.url().endsWith("/api/actions/work.project.activate") && r.request().method() === "POST"),
    paused.getByRole("button", { name: "Activate status-page-check" }).click(),
  ]);
  expect((await activated.json()).exit).toBe(0);
  await expect(activeGroup(page).locator('[data-project="status-page-check"]')).toBeVisible();
  expect(await names(page, "active")).toContain("status-page-check");
  expect(await names(page, "inactive")).not.toContain("status-page-check");

  await page.getByRole("link", { name: "Work overview" }).click();
  await expect(page).toHaveURL(/#\/work$/);
  await expect(page.getByRole("heading", { level: 1, name: "Work" })).toBeVisible();
});

test("Projects: a refused deactivation keeps the reason and shows the CLI error", async ({ page }) => {
  expect((await run(page, "work.project.add", { name: "status-page-prep", kind: "prep", event_on: NOW.slice(0, 10) })).exit).toBe(0);
  await page.goto(`/#/work/projects&token=${TOKEN}`);
  const prep = activeGroup(page).locator('[data-project="status-page-prep"]');
  await prep.getByRole("button", { name: "Deactivate status-page-prep" }).click();
  await prep.getByLabel("Reason for pausing status-page-prep").fill("Not ready yet");
  await prep.getByRole("button", { name: "Pause project" }).click();
  await expect(prep.getByRole("alert")).toContainText("gate(s) open");
  await expect(prep.getByLabel("Reason for pausing status-page-prep")).toHaveValue("Not ready yet");
  expect(await names(page, "active")).toContain("status-page-prep");
});

test("Projects: loading, error with Retry, cached reload, and comfort budget", async ({ page }) => {
  test.setTimeout(180_000);
  await page.goto(`/#/goals&token=${TOKEN}`);
  await page.evaluate(() => Object.keys(sessionStorage).filter((k) => k.startsWith("careerbrew-cache")).forEach((k) => sessionStorage.removeItem(k)));
  let fail = false;
  let release = () => {};
  let gate = Promise.resolve();
  await page.route("**/api/work/projects", async (route) => {
    await gate;
    if (fail) return route.fulfill({ status: 500, json: { error: "synthetic projects read failure" } });
    return route.fallback();
  });
  gate = new Promise<void>((r) => (release = r));
  await page.goto(`/#/work/projects`);
  await expect(page.locator("main .skeleton-label").first()).toHaveText("Loading your projects…");
  fail = true;
  release();
  const alert = page.getByRole("alert").filter({ hasText: "synthetic projects read failure" });
  await expect(alert).toContainText("Fix:");
  await page.unroute("**/api/work/projects");
  await alert.getByRole("button", { name: "Retry" }).click();
  await expect(activeGroup(page).locator('[data-project="billing"]')).toBeVisible();

  for (const width of [390, 1280]) {
    for (const colorScheme of ["light", "dark"] as const) {
      await page.setViewportSize({ width, height: 800 });
      await page.emulateMedia({ colorScheme, reducedMotion: "reduce" });
      await page.goto(`/#/work/projects`);
      await expect(activeGroup(page).locator('[data-project="billing"]')).toBeVisible();
      const axe = await new AxeBuilder({ page }).include("main").analyze();
      expect(axe.violations.filter((v) => v.impact === "serious" || v.impact === "critical")).toEqual([]);
      await activeGroup(page).getByRole("button", { name: "Deactivate billing" }).click();
      await expect(activeGroup(page).getByLabel("Reason for pausing billing")).toBeVisible();
      const geometry = await page.locator("main").evaluate((element) => ({
        overflow: document.documentElement.scrollWidth > window.innerWidth,
        controls: [...element.querySelectorAll<HTMLElement>("button, input")].map((control) => {
          const rect = control.getBoundingClientRect();
          return { name: control.getAttribute("aria-label") || control.textContent, width: rect.width, height: rect.height, font: parseFloat(getComputedStyle(control).fontSize) };
        }),
      }));
      expect(geometry.overflow, `${width}px ${colorScheme}`).toBe(false);
      expect(geometry.controls.filter((c) => c.width < 44 || c.height < 44 || c.font < 14), `${width}px ${colorScheme}`).toEqual([]);
      await activeGroup(page).getByRole("button", { name: "Cancel" }).click();
    }
  }
});
