import type { WorkProjects } from "../src/api";
import { addDays, expect, open, overflowing, patch, region, shot, splitDates, test, TODAY } from "./helpers";

// US-107 (issue #520): the Projects page (`#/work/projects`) with an active, an archived (legacy-inactive), and a
// deactivated project, plus the inline reason prompt. Patched GET answers only: no write reaches the seeded server.
const FIXTURE: WorkProjects = {
  projects: [
    { name: "billing", title: "Billing revamp", group: "q4-cutline", parent: "payments", status: "active", status_reason: "", status_since: addDays(TODAY, -40), last_update: `${addDays(TODAY, -1)}T15:30:00+00:00`, sources: 3, stale: 1 },
    { name: "checkout", title: "Faster checkout", group: "team-goals", parent: "payments", status: "active", status_reason: "", status_since: addDays(TODAY, -20), last_update: null, sources: 2, stale: 0 },
    { name: "checkout-rewrite", title: "Checkout rewrite", group: "team-goals", parent: "payments", status: "inactive", status_reason: "Paused until the payments migration lands", status_since: addDays(TODAY, -3), last_update: `${addDays(TODAY, -3)}T11:00:00+00:00`, sources: 2, stale: 0 },
    { name: "ledger-import", title: "Ledger CSV import", group: "q4-cutline", parent: "", status: "inactive", status_reason: "archived", status_since: addDays(TODAY, -16), last_update: null, sources: 1, stale: 0 },
  ],
};

test("US-107: Projects page groups Active and Inactive with reasons and dates", async ({ page }) => {
  await patch<WorkProjects>(page, "**/api/work/projects", () => FIXTURE);
  await open(page, "work/projects");
  const active = region(page, /^Active \(2\)$/);
  const inactive = region(page, /^Inactive \(2\)$/);
  await expect(active.locator('[data-project="billing"]')).toBeVisible();
  await expect(inactive.locator('[data-project="checkout-rewrite"]')).toContainText("Paused until the payments migration lands");
  expect(await splitDates(page.locator("main"))).toEqual([]);
  expect(await overflowing(page.locator("main"))).toEqual([]);
  await shot(page, "projects");
});

test("US-107: Projects page deactivation asks for a reason", async ({ page }) => {
  await patch<WorkProjects>(page, "**/api/work/projects", () => FIXTURE);
  await open(page, "work/projects");
  const active = region(page, /^Active \(2\)$/);
  await active.getByRole("button", { name: "Deactivate billing" }).click();
  await active.getByLabel("Reason for pausing billing").fill("Waiting on the finance review");
  expect(await overflowing(page.locator("main"))).toEqual([]);
  await shot(active, "projects-deactivate");
});
