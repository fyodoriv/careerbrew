import { expect, hold, open, settle, shot, test } from "./helpers";

// US-64: a view opened before shows its last data at once, marked "Updated hh:mm · refreshing…", while it reloads.
test("US-64: Today again, from the page's cache", async ({ page }) => {
  await open(page, "today");
  await page.evaluate(() => (window.location.hash = "#/week"));
  await expect(page.getByRole("heading", { level: 1, name: "Week" })).toBeVisible();
  await settle(page);
  for (const read of ["**/api/today", "**/api/feed/asks", "**/api/inbox"]) await hold(page, read);
  let release!: () => void;
  const pending = new Promise<void>((resolve) => { release = resolve; });
  await page.route("**/api/daylog", async (route) => {
    await pending;
    await route.fallback();
  });
  await page.evaluate(() => (window.location.hash = "#/today"));
  await expect(page.locator(".updated").first()).toHaveText(/^Updated \d{2}:\d{2} · refreshing…$/);
  const pm = page.locator("[data-block=pm-update]");
  await expect(pm.locator(".updated")).toBeVisible();
  await shot(page, "today-from-cache");
  const box = pm.locator("textarea");
  const copy = page.getByRole("button", { name: "Copy update", exact: true });
  const positions = async () => Promise.all([box.boundingBox(), copy.boundingBox()]);
  await expect(box).toBeVisible();
  await expect(copy).toBeVisible();
  const cached = await positions();
  release();
  await expect(pm).toHaveAttribute("data-daylog-fresh", "true");
  await expect(pm.locator(".updated")).toBeHidden();
  expect(await positions()).toEqual(cached);
});
