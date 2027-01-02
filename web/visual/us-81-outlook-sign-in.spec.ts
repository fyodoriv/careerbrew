import { open, patch, shot, test } from "./helpers";

test("US-81: one Outlook sign-in step on Today", async ({ page }) => {
  await patch(page, "**/api/today", data => ({ ...data, outlook_reconnect: true }));
  await open(page, "today");
  await shot(page.getByRole("complementary", { name: "Work reminders" }), "reconnect");
});
