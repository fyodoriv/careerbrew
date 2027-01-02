import { open, patch, shot, test } from "./helpers";

test("US-139: a monthly budget warning and the private check in Setup", async ({ page }) => {
  await patch(page, "**/api/today", data => ({ ...data, budget_warning: "near" }));
  await patch(page, "**/api/setup", data => ({ ...data, budget_warning: "near" }));
  await open(page, "today");
  await shot(page.getByRole("complementary", { name: "Work reminders" }), "usage");
  await open(page, "setup");
  await shot(page.getByRole("complementary", { name: "Monthly AI budget" }), "usage-detail");
});
