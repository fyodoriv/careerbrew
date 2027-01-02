import { expect, test } from "@playwright/test";
import { NOW, TOKEN } from "../playwright.config";

test.use({ viewport: { width: 360, height: 780 }, storageState: { cookies: [], origins: [] } });

test("US-81 and US-139: one step per alert, including after opening the plan", async ({ page, context }) => {
  const requests: string[] = [];
  const reconnect = "Reconnect Outlook: run `careerbrew connect outlook` in your terminal";
  let expired = true;
  let shared = false;
  let warning: string | null = "near";
  await page.route("**/api/changes", async route => {
    const response = await route.fetch();
    const data = await response.json();
    const optedIn = route.request().headers()["x-careerbrew-budget"] === "1";
    await route.fulfill({ response, json: { ...data, version: shared ? "unknown-source" : expired ? "unchanged" : "reconnected", budget_warning: optedIn ? warning : undefined } });
  });
  page.on("request", req => { requests.push(new URL(req.url()).pathname); });
  await page.route("**/api/desktop/sessions", route => route.fulfill({ json: { rows: [] } }));
  await page.route("**/api/feed/health", async route => {
    const response = await route.fetch();
    const data = await response.json();
    if (expired) {
      data.status = "error";
      data.sources = [{ name: "outlook connector", health: "error", note: "could not be read since " + NOW.slice(0, 10) + " 16:15 UTC (ReconnectNeeded). Run `careerbrew connect outlook`." }];
    }
    await route.fulfill({ response, json: data });
  });
  await page.route("**/api/today", async route => {
    const response = await route.fetch();
    const data = await response.json();
    if (expired) {
      data.outlook_reconnect = true;
      data.budget_warning = "near";
      data.plan.calendar_errors = [reconnect, "Other calendar note"];
    }
    await route.fulfill({ response, json: data });
  });
  await page.route("**/api/setup", async route => {
    const response = await route.fetch();
    const outlook = { kind: "outlook", origin: "user", ready: !expired || shared, steps: expired && !shared ? [reconnect] : [] };
    await route.fulfill({ response, json: { ...await response.json(), connectors: shared ? [outlook, outlook] : [outlook], outlook_reconnect: shared, budget_warning: "near" } });
  });
  await page.goto("/?panel=" + "c".repeat(32) + "#/today&token=" + TOKEN);
  const alerts = page.getByRole("complementary", { name: "Work reminders" });
  await expect(alerts).toContainText("careerbrew connect outlook");
  await expect(alerts).toContainText("monthly AI budget");
  await expect(page.getByRole("region", { name: "Work source health" })).toContainText("could not be read since");
  await expect(alerts.locator("input, textarea")).toHaveCount(0);
  expect(requests).not.toContain("/api/setup");
  expect(requests).not.toContain("/api/actions/day.budget");
  await page.locator("summary").filter({ hasText: "Plan for today" }).click();
  await expect(page.getByText(/Other calendar note/)).toBeVisible();
  await expect(page.getByText(/careerbrew connect outlook/)).toHaveCount(1);
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
  // An expiry has no file write. Never reload Today or open Setup to clear it.
  warning = null;
  await expect(alerts.getByRole("link")).toHaveCount(0, { timeout: 12000 });
  await expect(alerts).toContainText("careerbrew connect outlook");
  warning = "near";
  await alerts.getByRole("link").click({ timeout: 12000 });
  await expect(page.getByText("careerbrew day budget", { exact: true })).toBeVisible();
  warning = null;
  await expect(page.getByText("careerbrew day budget", { exact: true })).toHaveCount(0, { timeout: 12000 });
  // Folded settings also explain the command in the client ID help text.
  const connectors = page.getByRole("region", { name: "Connectors" });
  const instructions = page.getByText(/careerbrew connect outlook/).filter({ visible: true });
  await expect(instructions).toHaveCount(1);
  await expect(connectors).toContainText("careerbrew connect outlook");
  shared = true;
  await expect(connectors.getByText("ready", { exact: true })).toHaveCount(2, { timeout: 12000 });
  await expect(instructions).toHaveCount(1);
  shared = false;
  expired = false;
  await expect(instructions).toHaveCount(0, { timeout: 12000 });
  await expect(connectors.getByText("ready", { exact: true })).toBeVisible();
  const fresh = page.waitForResponse(/\/api\/today$/);
  await page.getByRole("navigation", { name: "Views", exact: true }).getByRole("link", { name: "Today", exact: true }).click();
  await fresh;
  await expect(alerts).toHaveCount(0);
  expect(context.pages()).toHaveLength(1);
});

test("US-81: standalone sign-ins point to their own settings and clear on removal", async ({ page }) => {
  let connected = true;
  await page.route("**/api/changes", async route => {
    const response = await route.fetch();
    await route.fulfill({ response, json: { ...await response.json(), version: connected ? "configured" : "removed" } });
  });
  await page.route("**/api/today", async route => {
    const response = await route.fetch();
    const data = await response.json();
    data.outlook_setup = "calendar";
    data.plan.calendar_errors = ["Reconnect Outlook: run `careerbrew connect outlook` in your terminal"];
    await route.fulfill({ response, json: data });
  });
  await page.route("**/api/setup", async route => {
    const response = await route.fetch();
    await route.fulfill({ response, json: { ...await response.json(), connectors: [], outlook_setup: connected ? "mail" : undefined } });
  });
  const defaultStep = page.getByText(/careerbrew connect outlook/).filter({ visible: true });
  await page.goto("/#/today&token=" + TOKEN);
  await expect(page.getByRole("complementary", { name: "Work reminders" })).toContainText("Outlook calendar");
  await page.locator("summary").filter({ hasText: "Plan for today" }).click();
  await expect(defaultStep).toHaveCount(0);
  await page.goto("/#/setup");
  const connectors = page.getByRole("region", { name: "Connectors" });
  await expect(connectors).toContainText("Outlook mailbox");
  await expect(defaultStep).toHaveCount(0);
  connected = false;
  await expect(connectors).toContainText("None connected.", { timeout: 12000 });
  await expect(connectors).not.toContainText("Outlook mailbox");
});
