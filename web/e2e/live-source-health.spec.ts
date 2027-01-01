import AxeBuilder from "@axe-core/playwright";
import { expect, test, type JSHandle } from "@playwright/test";
import { TOKEN } from "../playwright.config";
import { changeDiff, changeMetadata, trackInitialDayLog, waitForTodayDayLogs } from "./health-setup";

test("US-61 US-65 US-97 both views expire without data writes and refresh after outside direct intake", async ({ browser, request }) => {
  test.setTimeout(150000);
  const port = process.env.CAREERBREW_LIVE_HEALTH_PORT;
  const root = process.env.CAREERBREW_LIVE_HEALTH_ROOT;
  if (!port || !/^[0-9]+$/.test(port) || !root) throw new Error("Owned source-health fixture did not announce its bindings");
  const origin = `http://127.0.0.1:${port}`;
  const headers = { "X-Careerbrew-Token": TOKEN };
  const complete = async (file: string) => {
    const add = await request.post(`${origin}/api/actions/work.feed.add`, { headers, data: { values: { file: `${root}/${file}.jsonl`, source: "pagerduty" } } });
    expect(add.ok()).toBeTruthy();
    expect((await add.json()).exit).toBe(0);
    const cycle = await request.post(`${origin}/api/actions/work.feed.cycle`, { headers, data: { values: {} } });
    expect(cycle.ok()).toBeTruthy();
    expect((await cycle.json()).exit).toBe(0);
  };
  await complete("initial");
  const context = await browser.newContext({ reducedMotion: "reduce", viewport: { width: 1280, height: 900 } });
  try {
    await context.addInitScript(() => localStorage.setItem("careerbrew-open", "plan,projects,update"));
    const today = await context.newPage(), standup = await context.newPage();
    const initialDayLogs = [trackInitialDayLog(today), trackInitialDayLog(standup)];
    for (const [page, view] of [[today, "today"], [standup, "standup"]] as const) {
      await page.goto(`${origin}/#/today&token=${TOKEN}`);
      await expect(page.locator('[data-block="pm-update"]')).toHaveAttribute("data-daylog-fresh", "true");
      if (view !== "today") await page.goto(`${origin}/#/${view}`);
      await expect(page.getByRole("region", { name: "Work source health" })).toContainText("Work sources are current");
      await expect(page.getByRole("region", { name: "Work source health" })).toContainText("review is due");
      await expect(page.getByRole("region", { name: "Work source health" })).toContainText("Adapters stopped");
    }
    await waitForTodayDayLogs(today, initialDayLogs);
    const files = changeMetadata(root);
    const before = await request.get(`${origin}/api/changes`, { headers }).then((r) => r.json());
    await expect(today.getByRole("region", { name: "Work source health" })).toContainText("need a fresh pull", { timeout: 85000 });
    await expect(standup.getByRole("region", { name: "Work source health" })).toContainText("need a fresh pull", { timeout: 65000 });
    // Exercise the same read as a late cache warm, even on a quiet runner.
    const todayRead = await request.get(`${origin}/api/today`, { headers });
    expect(todayRead.ok()).toBeTruthy();
    const after = await request.get(`${origin}/api/changes`, { headers }).then((r) => r.json());
    if (after.version !== before.version) {
      console.error("Source-health expiry changed watched files:\n" + (changeDiff(files, changeMetadata(root)) || "No persistent metadata difference"));
    }
    expect(after).toEqual(before);
    await complete("update");
    expect(await request.get(`${origin}/api/changes`, { headers }).then((r) => r.json())).not.toEqual(before);
    await expect(today.getByRole("region", { name: "Work source health" })).toContainText("Work sources are current");
    await expect(standup.getByRole("region", { name: "Work source health" })).toContainText("Work sources are current");
    await expect(today.getByText("Resolved second synthetic incident", { exact: true })).toBeVisible();
    await expect(standup.getByText("Resolved second synthetic incident", { exact: true })).toBeVisible();
    await expect(standup.getByRole("region", { name: "Work source health" })).toContainText("review is due");
  } finally {
    await context.close();
  }
});

test("US-61 US-65 a failed feed-health read shows its error and Retry on Today and Standup (#855)", async ({ page }) => {
  let retry: JSHandle<{ clicked: boolean }> | undefined;
  await page.route("**/api/feed/health", async (route) => {
    if (route.request().method() === "GET" && !(await retry?.evaluate(state => state.clicked))) {
      return route.fulfill({ status: 500, json: { error: "synthetic feed health failure" } });
    }
    return route.fallback();
  });
  await page.goto(`/#token=${TOKEN}`);
  for (const view of ["today", "standup"]) {
    await page.goto(`/#/${view}`);
    const notice = page.getByRole("region", { name: "Work source health" });
    const alert = notice.getByRole("alert");
    await expect(alert).toContainText("Could not load work source health: synthetic feed health failure");
    await expect(alert).toContainText("Fix:");
    await expect(notice).not.toContainText("freshness is unknown");
    await expect(notice).not.toContainText("Ask Claude");
    // Capture the actual click before React starts the retry. The alert itself
    // is replaced during loading, so listen on the enclosing notice for this view.
    retry = await notice.evaluateHandle(region => {
      const state = { clicked: false };
      region.addEventListener("click", () => { state.clicked = true; }, { capture: true, once: true });
      return state;
    });
    // A live update can arrive while Playwright is preparing the click (#1058).
    const refresh = page.waitForResponse("**/api/feed/health");
    await page.evaluate(() => window.dispatchEvent(new Event("careerbrew:changed")));
    expect((await refresh).status()).toBe(500);
    await alert.getByRole("button", { name: "Retry" }).click();
    await expect(notice.getByRole("alert")).toHaveCount(0);
    await expect(notice).toContainText("Set up my Careerbrew work feed.");
    await retry.dispose();
    retry = undefined;
  }
});

for (const width of [390, 1280]) for (const colorScheme of ["light", "dark"] as const) {
  test(`US-61 US-65 source notice comfort ${width} ${colorScheme}`, async ({ page }) => {
    await page.setViewportSize({ width, height: 900 });
    await page.emulateMedia({ colorScheme, reducedMotion: "reduce" });
    await page.goto(`/#token=${TOKEN}`);
    for (const view of ["today", "standup"]) {
      await page.goto(`/#/${view}`);
      const notice = page.getByRole("region", { name: "Work source health" });
      await expect(notice).toContainText("Recent work may be missing from Today and Standup.");
      await expect(notice).toContainText("Set up my Careerbrew work feed.");
      await expect(notice).not.toContainText("<file.yaml>");
      const violations = await new AxeBuilder({ page }).include('[aria-label="Work source health"]').withTags(["wcag2a", "wcag2aa", "wcag21aa"]).analyze();
      expect(violations.violations.filter((v) => v.impact === "serious" || v.impact === "critical")).toEqual([]);
      expect(await notice.evaluate((el) => [...el.querySelectorAll("*")].filter((node) => node.textContent?.trim() && parseFloat(getComputedStyle(node).fontSize) < 14).length)).toBe(0);
      expect(await page.evaluate(() => document.documentElement.scrollWidth > document.documentElement.clientWidth + 1)).toBe(false);
      expect(await notice.evaluate((el) => [...el.querySelectorAll("a,button,input,select")].filter((node) => { const box = node.getBoundingClientRect(); return box.width < 44 || box.height < 44; }).length)).toBe(0);
    }
  });
}
