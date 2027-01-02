import { expect, open, shot, test } from "./helpers";

test("US-30: one failed watcher update on Today", async ({ page }) => {
  await page.route("**/api/changes", (route) => route.fulfill({ json: { version: "visual", watch_reload_failed: true } }));
  await open(page, "today");
  const warning = page.getByRole("status").filter({ hasText: "The day watcher could not update" });
  await expect(warning).toContainText("careerbrew day watch status");
  await shot(warning, "watcher-update");
});
