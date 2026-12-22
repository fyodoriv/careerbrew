import { expect, test } from "@playwright/test";
import type { Page } from "@playwright/test";
import { TOKEN } from "../playwright.config";
import { profession } from "./profession-fixture";

// US-131: one question in, one report out, on the Job hunt page. The public reads are never made here: the page's
// POST answers are synthetic, except the refused question, which the real server answers before it reads anything.

const block = (page: Page) => page.getByRole("region", { name: "Is another profession realistic?", exact: true });

// Serves `now()` for each read and records what the page posts.
async function serve(page: Page, now: () => unknown, posts: Record<string, unknown>[], onPost: () => void) {
  await page.route("**/api/jobs/profession", async (route) => {
    if (route.request().method() === "POST") {
      posts.push(route.request().postDataJSON() as Record<string, unknown>);
      onPost();
    }
    await route.fulfill({ json: now() });
  });
}

test("Job hunt: ask about a profession, and the question, your side and the meanings reach the server", async ({ page }) => {
  const posts: Record<string, unknown>[] = [];
  let asked = false;
  await serve(page, () => (asked ? profession(false) : { ...profession(false), report: null, me: {} }), posts, () => { asked = true; });
  await page.goto(`/#/jobs&token=${TOKEN}`);
  const b = block(page);
  const go = b.getByRole("button", { name: "Check this switch" });
  await expect(go).toBeDisabled();  // both professions are needed
  await b.getByLabel("Your job now").fill("Software developer");
  await b.getByLabel("The job you want").fill("AI engineer");
  await b.getByLabel("Country").selectOption("US");
  await b.getByLabel("Where you work").selectOption("hybrid");
  await b.getByText(/^Your side/).click();
  await b.getByLabel("Education").selectOption("bachelor");
  await b.getByLabel("Lowest pay").fill("150000");
  await b.getByLabel("Pay now").fill("160000");
  await b.getByLabel("Currency", { exact: true }).fill("CAD");
  await b.getByText("What the job can mean (optional)").click();
  await b.getByLabel("Meanings").fill("Product AI engineer=ai engineer, applied ai engineer\n\nResearch=research scientist");
  await go.click();
  await expect(b).toContainText("Software developer to AI engineer");
  expect(posts).toEqual([{
    action: "check", from: "Software developer", to: "AI engineer", country: "US", place: "hybrid",
    meanings: ["Product AI engineer=ai engineer, applied ai engineer", "Research=research scientist"],
    me: { education: "bachelor", pay_floor: "150000", current_base: "160000", currency: "CAD" },
  }]);
});

test("Job hunt: mark a sample, save it, and the estimate appears", async ({ page }) => {
  const posts: Record<string, unknown>[] = [];
  let saved = false;
  await serve(page, () => profession(saved), posts, () => { saved = true; });
  await page.goto(`/#/jobs&token=${TOKEN}`);
  const b = block(page);
  await expect(b).toContainText("No estimate yet");
  await expect(b).not.toContainText(/\d+% to \d+%/);  // no likelihood before its sample is complete
  await b.getByText("Openings for product ai engineer: 0 of 2 rows marked").click();
  const name = "Openings for product ai engineer";
  await b.getByRole("button", { name: `${name} row 1: right` }).click();
  await b.getByRole("button", { name: `${name} row 2: wrong` }).click();
  await b.getByRole("button", { name: `${name} row 2: right` }).click();  // changes the mark
  await expect(b.getByRole("button", { name: `${name} row 2: wrong` })).toHaveAttribute("aria-pressed", "false");
  await b.getByRole("button", { name: `Save marks: ${name}` }).click();
  await expect(b).toContainText("Estimate: 4% to 31%");
  expect(posts).toEqual([{ action: "label", id: "synthetic-0a1b2c3d", rule: "openings:product-ai-engineer", labels: "rr" }]);
  await b.getByText("Posted yearly pay against yours").click();
  await expect(b.getByRole("cell", { name: "+6.3%" })).toBeVisible();
});

test("error case: a refused question names the fix and keeps what you typed", async ({ page }) => {
  await page.goto(`/#/jobs&token=${TOKEN}`);
  const b = block(page);
  await b.getByLabel("Your job now").fill("Software developer");
  await b.getByLabel("The job you want").fill("AI engineer");
  await b.getByText("What the job can mean (optional)").click();
  await b.getByLabel("Meanings").fill(["a", "b", "c", "d", "e", "f"].join("\n"));  // six meanings: one too many
  await b.getByText(/^Your side/).click();
  await b.getByLabel("Lowest pay").fill("0");
  await b.locator("form").evaluate((f: HTMLFormElement) => { f.noValidate = true; });
  await b.getByRole("button", { name: "Check this switch" }).click();
  await expect(b.getByRole("alert")).toContainText("pay_floor must be above 0");
  await expect(b.getByLabel("The job you want")).toHaveValue("AI engineer");
});
