import { answer, expect, open, region, shot, test } from "./helpers";

test.use({ storageState: { cookies: [], origins: [] } });

test("US-124: first desktop visit with a nested worker waiting", async ({ page }) => {
  await answer(page, "**/api/desktop/sessions", { rows: [
    { key: "a".repeat(32), label: "Prepare release", attention: "working" },
    { key: "b".repeat(32), parent: "a".repeat(32), label: "Review notes", attention: "now", host: "orca" },
  ] });
  await open(page, "today?panel=" + "c".repeat(32));
  const sessions = region(page, "Work sessions");
  await expect(sessions.getByRole("button", { name: "Review notes" })).toBeVisible();
  await expect(page.locator('details[data-section="plan"]')).toHaveJSProperty("open", false);
  await shot(page, "work-panel");
  await shot(sessions, "work-sessions");
});
