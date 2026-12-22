import { profession } from "../e2e/profession-fixture";
import { expect, open, patch, shot, test } from "./helpers";

// US-131: "Is another profession realistic?" at the end of Job hunt: before any question, with samples to mark (no
// estimate shows), and with every sample checked. Synthetic data only.
const TITLE = { name: "Is another profession realistic?", exact: true } as const;

test("US-131: the profession question before it is asked", async ({ page }) => {
  await patch(page, "**/api/jobs/profession", () => ({ ...profession(false), report: null, me: {} }));
  await open(page, "jobs");
  await shot(page.getByRole("region", TITLE), "first-question");
});

test("US-131: samples to mark, and no estimate yet", async ({ page }) => {
  await patch(page, "**/api/jobs/profession", () => ({ ...profession(false) }));
  await open(page, "jobs");
  const block = page.getByRole("region", TITLE);
  await block.getByText("Openings for product ai engineer: 0 of 2 rows marked").click();
  await expect(block).toContainText("No estimate yet");
  await shot(block, "samples-to-mark");
});

test("US-131: every sample is checked, so the estimate shows", async ({ page }) => {
  await patch(page, "**/api/jobs/profession", () => ({ ...profession(true) }));
  await open(page, "jobs");
  const block = page.getByRole("region", TITLE);
  await block.getByText("Posted yearly pay against yours").click();
  await expect(block).toContainText("Estimate: 4% to 31%");
  await shot(block, "estimate");
});
