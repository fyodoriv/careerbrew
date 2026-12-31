import { expect, test } from "@playwright/test";
import { TOKEN } from "../playwright.config";

// A new panel has no disclosure preferences. Use the real signed-in app and
// replace only the native window operations with a synthetic desktop.
test.use({ viewport: { width: 360, height: 780 }, storageState: { cookies: [], origins: [] } });
const windowKey = "a".repeat(32);
const project = "b".repeat(32);
const worker = "c".repeat(32);

for (const role of ["personal", "corporate"]) {
  test(`US-124: one narrow ${role} panel keeps the worker and exercise in their app`, async ({ page, context }) => {
    const requests: string[] = [];
    const actions: unknown[] = [];
    page.on("request", req => { requests.push(new URL(req.url()).pathname); });
    await page.route("**/api/overview", async route => {
      const response = await route.fetch();
      await route.fulfill({ response, json: { ...await response.json(), role } });
    });
    await page.route("**/api/desktop/sessions", route => route.fulfill({ json: { rows: [
      { key: project, label: "Plan release", attention: "working" },
      { key: worker, parent: project, label: "Check release", attention: "now", host: "orca" },
    ] } }));
    await page.route(/\/api\/desktop\/(focus|vim)$/, async route => {
      actions.push(route.request().postDataJSON());
      await route.fulfill({ json: { message: "Requested in this app." } });
    });
    await page.goto(`/?panel=${windowKey}#/today&token=${TOKEN}`);
    const nav = page.getByRole("navigation", { name: "Views", exact: true });
    await expect(nav.getByRole("link")).toHaveText(role === "personal" ? ["Today", "Jobs", "Practice"] : ["Today", "Practice"]);
    await expect(page.locator('details[data-section="plan"]')).toHaveJSProperty("open", false);
    const sessions = page.getByRole("region", { name: "Work sessions" });
    await expect(sessions.getByRole("listitem")).toHaveText([/Plan release/, /Check release.*Needs you/]);
    await sessions.getByRole("button", { name: "Check release" }).click();
    await expect(sessions.getByRole("status")).toHaveText("Requested in this app.");
    await nav.getByRole("link", { name: "Practice" }).click();
    await expect(page.getByRole("region", { name: "Interview Vim" })).toBeVisible();
    await page.reload();
    const vim = page.getByRole("region", { name: "Interview Vim" });
    await vim.getByRole("button", { name: /Interview Vim/ }).click();
    await expect(vim.getByRole("status")).toHaveText("Requested in this app.");
    expect(actions).toEqual([{ key: worker }, { window: windowKey }]);
    expect(context.pages()).toHaveLength(1);
    if (role === "corporate") {
      expect(requests.filter(p => /^\/api\/(jobs|interviews|cards|library|drill|exercises)(\/|$)/.test(p))).toEqual([]);
    }
  });
}
