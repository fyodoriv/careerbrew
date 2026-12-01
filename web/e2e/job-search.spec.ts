import { expect, test } from "@playwright/test";
import { OUT, TOKEN } from "../playwright.config";

// US-117: the job-search command center. On the shared seed (postings from `jobs scan`, a rating, a strategy, no
// job-search goal yet) every block shows: the openings come from the scan with their source, and the empty target
// asks for a goal first. Reading the page sends no write: it is a read-only view.

test("Command center: every block shows from the seed, the openings with their source, and the first action asks for the target", async ({ page }) => {
  const writes: string[] = [];
  page.on("request", (r) => { if (r.method() !== "GET" && !/\/api\/(session|timing)/.test(r.url())) writes.push(`${r.method()} ${r.url()}`); });
  await page.goto(`/#token=${TOKEN}`);
  await page.getByRole("navigation", { name: "Views" }).getByRole("link", { name: "Command center", exact: true }).click();
  await expect(page.getByRole("heading", { level: 1, name: "Command center" })).toBeVisible();
  for (const name of ["Next 3 actions", "Target and timeline", "Pipeline", "Latest openings", "Target companies", "This week's job news", "Hours"]) {
    await expect(page.getByRole("region", { name, exact: true })).toBeVisible();
  }
  const next = page.getByRole("region", { name: "Next 3 actions", exact: true });
  await expect(next.locator("ol > li")).toHaveCount(3);
  await expect(next.locator("ol > li").first()).toContainText("Set your target");
  await expect(next.getByText('careerbrew goals set "<role>" --kind job-search --date <YYYY-MM-DD>')).toBeVisible();
  const openings = page.getByRole("region", { name: "Latest openings", exact: true });
  await expect(openings.locator("tbody tr").first()).toBeVisible();
  await expect(openings.locator("tbody tr a").first()).toHaveAttribute("target", "_blank");
  await expect(openings.getByText(/From your last scan/)).toBeVisible();
  await expect(page.getByRole("region", { name: "This week's job news", exact: true })).toContainText("careerbrew-job-hunt");
  await page.screenshot({ path: `${OUT}/job-search-center.png`, fullPage: true });
  expect(writes).toEqual([]);
});

test("Command center: a target plans its milestones back from the start day, and a quiet application gets a follow-up", async ({ page }) => {
  await page.route("**/api/jobs/search", async (route) => {
    const res = await route.fetch();
    const d = await res.json();
    const day = (n: number) => new Date(Date.parse(`${d.today}T00:00:00Z`) + n * 86_400_000).toISOString().slice(0, 10);
    d.target = {
      ...d.target, role: "Staff engineer, remote", start: day(70), weeks_left: 10,
      milestones: [
        { id: "apply", label: "Applications out to your target companies", date: day(7), days: 7, state: "next" },
        { id: "offer", label: "Offer signed; give notice", date: day(56), days: 56, state: "later" },
        { id: "start", label: "First day at the new job", date: day(70), days: 70, state: "later" },
      ],
    };
    d.pipeline = { ...d.pipeline, live: [{ company: "Synthetic Co", stage: "applied", at: day(-9), tier: "target", quiet_days: 9, follow_up: true }] };
    d.next = [{ id: "follow-up-synthetic co", do: "Follow up with Synthetic Co", why: "applied with no change for 9 days", command: "careerbrew jobs log 'Synthetic Co' target <stage>", link: null }];
    await route.fulfill({ response: res, json: d });
  });
  await page.goto(`/#/search&token=${TOKEN}`);
  const target = page.getByRole("region", { name: "Target and timeline", exact: true });
  await expect(target).toContainText("Staff engineer, remote");
  await expect(target.locator("li[aria-current=step]")).toContainText("Applications out to your target companies");
  await expect(target.getByText(/in 7 days/)).toBeVisible();
  await expect(target).not.toContainText(/\d{4}-\d{2}-\d{2}/);  // dates read as "Tue Mar 12", never ISO
  await expect(page.getByRole("region", { name: "Pipeline", exact: true })).toContainText("yes, quiet 9 days");
  await expect(page.getByRole("region", { name: "Next 3 actions", exact: true })).toContainText("Follow up with Synthetic Co");
});
