import { expect, test } from "@playwright/test";
import type { Page } from "@playwright/test";
import { NOW, OUT, TOKEN } from "../playwright.config";
import { company, day, switchData, type Payload } from "./switch-data";
import { openView } from "./open-view";

// US-117: the job-search command center. On the shared seed (career-ops reports, a strategy, no
// job-search goal yet) every block shows: the openings come from the scan with their source, and the empty target
// asks for a goal first. Reading the page sends no write: it is a read-only view.

test("Command center: every block shows from the seed, the openings with their source, and the first action asks for the target", async ({ page }) => {
  const writes: string[] = [];
  page.on("request", (r) => { if (r.method() !== "GET" && !/\/api\/(session|timing)/.test(r.url())) writes.push(`${r.method()} ${r.url()}`); });
  await page.goto(`/#/jobs&token=${TOKEN}`);
  await expect(page.getByRole("region", { name: "Pipeline", exact: true })).toBeVisible();
  const next = page.getByRole("region", { name: "Next 3 actions", exact: true });
  await expect(next.locator("ol > li")).toHaveCount(3);
  await expect(next.locator("ol > li").first()).toContainText("Set your target");
  await expect(next.getByText('careerbrew goals set "<role>" --kind job-search --date <YYYY-MM-DD>')).toBeVisible();
  await page.getByRole("link", { name: "Target, openings, news and hours" }).click();
  await expect(page.getByRole("heading", { level: 1, name: "Command center" })).toBeVisible();
  for (const name of ["Target and timeline", "Latest openings", "Target companies", "Study plan", "Measures", "This week's job news", "Hours"]) {
    await expect(page.getByRole("region", { name, exact: true })).toBeVisible();
  }
  await expect(page.getByRole("region", { name: /^(Pipeline|Next 3 actions)$/ })).toHaveCount(0);
  const openings = page.getByRole("region", { name: "Latest openings", exact: true });
  await expect(openings.getByRole("columnheader")).toHaveText(["Report", "Score / 100", "Company", "Role", "Source"]);
  await expect(openings.locator("tbody tr").first()).toBeVisible();
  await expect(openings.locator("tbody tr a").first()).toHaveAttribute("target", "_blank");
  await expect(openings.getByText(/From your career-ops reports/)).toBeVisible();
  await expect(page.getByRole("region", { name: "This week's job news", exact: true })).toContainText("careerbrew-job-hunt");
  await expect(page.getByRole("region", { name: "Study plan", exact: true })).toContainText("careerbrew-switch-strategy");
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
  await openView(page, "Job hunt");
  await expect(page.getByRole("region", { name: "Pipeline", exact: true })).toContainText("yes, quiet 9 days");
  await expect(page.getByRole("region", { name: "Next 3 actions", exact: true })).toContainText("Follow up with Synthetic Co");
});

// The job-switch file (crates/career/src/center_switch.rs) replaces Target companies with the ranked shortlist, and fills
// Study plan and Measures. Synthetic companies; the ranking itself is computed and tested in port_jobs_center.rs.
test("Command center: a job-switch file shows the ranked companies, Ask first, Excluded, this week of the study plan, and the measures", async ({ page }) => {
  await page.route("**/api/jobs/search", async (route) => {
    const res = await route.fetch();
    const d = (await res.json()) as Payload;
    d.switch = switchData(d.today);
    await route.fulfill({ response: res, json: d });
  });
  await page.goto(`/#/search&token=${TOKEN}`);
  // The shortlist and the plan lead this detail page: they answer "which company, and what this week".
  await expect(page.locator("section[data-block]").nth(0)).toHaveAttribute("data-block", "search-companies");
  await expect(page.locator("section[data-block]").nth(1)).toHaveAttribute("data-block", "search-study");
  const companies = page.getByRole("region", { name: "Companies to apply to", exact: true });
  await expect(companies.locator("thead th")).toHaveText(["#", "Company", "Goal fit", "Where you can work remotely", "Remote in Canada", "When to apply"]);
  await expect(companies.locator("tbody tr")).toHaveCount(2);
  await expect(companies.locator("tbody tr").first()).toContainText("Northwind");
  await expect(companies.locator("tbody tr").first()).toContainText("9/10");
  await expect(companies.locator("tbody tr").first()).toContainText("Region");
  await expect(companies.getByRole("link", { name: "Job post" }).first()).toHaveAttribute("href", "https://jobs.example.com/1");
  await expect(companies.getByRole("link", { name: "Job post" }).first()).toHaveAttribute("target", "_blank");
  await expect(companies.locator("tbody tr").first()).toContainText("posted ");
  await expect(companies).toContainText("2 companies can hire you remote in Canada (1 name Canada, 1 name a region that holds it). 1 to ask first, 1 excluded.");
  await expect(companies.getByText("Goal fit = pay + AI")).toBeHidden();
  await companies.getByText("How goal fit is scored").click();
  await expect(companies.getByText("Goal fit = pay + AI")).toBeVisible();
  await expect(companies.locator("tbody tr").first()).toContainText("Dev tools 2 · Good for the world 1 · Remote-first 2");
  // Comfort: table text at body size, links at least 44 px tall, and a short fade on summaries that Reduce motion stops.
  await expect(companies.locator("tbody td").first()).toHaveCSS("font-size", "16px");
  await expect(companies.locator("tbody td .small").first()).toHaveCSS("font-size", "16px");
  expect((await companies.getByRole("link", { name: "Job post" }).first().boundingBox())?.height ?? 0).toBeGreaterThanOrEqual(44);
  await expect(companies.locator("summary").first()).toHaveCSS("transition-duration", /0\.15s/);
  const card = companies.locator("details").filter({ hasText: "#1 Northwind" });
  await expect(card.getByText("Two design drills")).toBeHidden();
  await card.locator("summary").click();
  await expect(card.getByText("Two design drills")).toBeVisible();
  await expect(card).toContainText("1 Recruiter · 2 Coding · 3 Design");
  const rankedDate = await companies.locator("tbody tr").first().getByText(/^posted /).innerText();
  await expect(card).toContainText(rankedDate);
  await expect(companies.locator("tbody tr").nth(1)).toContainText("Post date unavailable");
  await expect(companies.locator("li").filter({ hasText: "Their post:" })).toContainText(rankedDate);
  await expect(companies.locator("li").filter({ hasText: "0 of 12" })).toContainText("Post date unavailable");
  await expect(companies).toContainText("Litware: ask by");
  await expect(companies).toContainText("Proseware: 0 of 12 open posts name Canada");
  await expect(page.getByRole("region", { name: "Target companies", exact: true })).toHaveCount(0);

  const plan = page.getByRole("region", { name: "Study plan", exact: true });
  await expect(plan).toContainText("This is week 2 of 6.");
  await expect(plan.locator("tr[aria-current=step]").first()).toContainText("Main task 2");
  await expect(plan.locator("tr[aria-current=step]").first()).toContainText("this week");
  await expect(plan.locator("li[aria-current=step]")).toContainText("Foundations");
  await expect(plan.locator("table").first().locator("tbody tr")).toHaveCount(4);
  await plan.getByText("Show all 6 weeks").click();
  await expect(plan.getByText("Main task 6")).toBeVisible();
  await expect(plan.locator("ul.rows li").first()).toContainText("Does Litware hire remote in Canada?");
  await expect(plan.getByRole("link", { name: "A design primer" })).toHaveAttribute("href", "https://learn.example.com/design");
  await expect(page.getByRole("region", { name: "Measures", exact: true })).toContainText("careerbrew jobs metric hours-week");
  for (const name of ["Companies to apply to", "Study plan"]) await expect(page.getByRole("region", { name, exact: true })).not.toContainText(/\d{4}-\d{2}-\d{2}/);
  await page.emulateMedia({ reducedMotion: "reduce" });
  await expect(companies.locator("summary").first()).toHaveCSS("transition-duration", "0s");
});

test("Command center: an ended plan shows its last weeks, a file's problems say which skill fixes them, and empty lists hide", async ({ page }) => {
  await page.route("**/api/jobs/search", async (route) => {
    const res = await route.fetch();
    const d = (await res.json()) as Payload;
    const s = switchData(d.today, [-56, -49, -42, -35, -28, -21]);
    d.switch = {
      ...s, ask: [], excluded: [], open_questions: [], resources: [], ended: day(d.today, -14),
      problems: ["companies[3]: fit is missing or wrong"], plan_problems: ["week 2: 12 h is over your limit of 8 h a week"],
    };
    await route.fulfill({ response: res, json: d });
  });
  await page.goto(`/#/search&token=${TOKEN}`);
  const companies = page.getByRole("region", { name: "Companies to apply to", exact: true });
  await expect(companies.locator(".callout-warn")).toContainText("companies[3]: fit is missing or wrong");
  await expect(companies.locator(".callout-warn")).toContainText("careerbrew-company-shortlist");
  await expect(companies.getByRole("heading", { name: "Ask first" })).toHaveCount(0);
  await expect(companies.getByRole("heading", { name: /Excluded/ })).toHaveCount(0);
  const plan = page.getByRole("region", { name: "Study plan", exact: true });
  await expect(plan).toContainText("The plan ended");
  await expect(plan.locator(".callout-warn")).toContainText("week 2: 12 h is over your limit of 8 h a week");
  await expect(plan.locator(".callout-warn")).toContainText("careerbrew-switch-strategy");
  await expect(plan.getByRole("heading", { name: "Last weeks" })).toBeVisible();
  await expect(plan.getByRole("heading", { name: "First weeks" })).toHaveCount(0);
  await expect(plan.locator("table").first().locator("tbody tr").last()).toContainText("Main task 6");
  await expect(plan.locator("tr[aria-current=step]")).toHaveCount(0);
  await expect(plan.getByRole("heading", { name: "Open questions" })).toHaveCount(0);
});

test("Command center: open questions and what to study show before the plan has weeks", async ({ page }) => {
  await page.route("**/api/jobs/search", async (route) => {
    const res = await route.fetch();
    const d = (await res.json()) as Payload;
    d.switch = { ...switchData(d.today, []), this_week: null, phases: [] };
    await route.fulfill({ response: res, json: d });
  });
  await page.goto(`/#/search&token=${TOKEN}`);
  const plan = page.getByRole("region", { name: "Study plan", exact: true });
  await expect(plan).toContainText("Does Litware hire remote in Canada?");
  await expect(plan.getByRole("link", { name: "A design primer" })).toBeVisible();
  await expect(plan).not.toContainText("0 weeks");
});

test("Command center: a passed ask-by or open-question date says to re-check, a date ahead does not", async ({ page }) => {
  await page.route("**/api/jobs/search", async (route) => {
    const res = await route.fetch();
    const d = (await res.json()) as Payload;
    const s = switchData(d.today);
    d.switch = {
      ...s,
      ask: [company("Litware", 0, 8, "ask", { ask_by: day(d.today, -3), overdue: true })],
      open_questions: [{ question: "Does Litware hire remote in Canada?", next: "Ask the recruiter", by: day(d.today, -3), overdue: true }, { question: "What is the pay band?", next: "Ask", by: day(d.today, 9), overdue: false }],
    };
    await route.fulfill({ response: res, json: d });
  });
  await page.goto(`/#/search&token=${TOKEN}`);
  const companies = page.getByRole("region", { name: "Companies to apply to", exact: true });
  await expect(companies.locator("li", { hasText: "Litware" })).toContainText("(passed: re-check)");
  const plan = page.getByRole("region", { name: "Study plan", exact: true });
  await expect(plan.locator("li", { hasText: "Does Litware hire remote" })).toContainText("(passed: re-check)");
  await expect(plan.locator("li", { hasText: "What is the pay band?" })).not.toContainText("passed");
});

// A file name with month 13, day 45: never a real day, whatever year the suite runs in.
const badName = (today: string) => `job-switch-${today.slice(0, 4)}-13-45.json`;

test("Command center: a broken job-switch file shows only its problem, and unknown pay reads Pay 0?", async ({ page }) => {
  let broken = true;
  await page.route("**/api/jobs/search", async (route) => {
    const res = await route.fetch();
    const d = (await res.json()) as Payload;
    const s = switchData(d.today);
    d.switch = broken
      ? { ...s, date: null, days_old: null, file: "out/reports", rule: "", ranked: [], ask: [], excluded: [], counts: { yes: 0, region: 0, ask: 0, no: 0 }, weeks: [], this_week: null, starts: null, phases: [], measures: [], before_start: "", open_questions: [], resources: [], problems: [`${badName(d.today)}: the date in its name is not a real day, so it is not read`] }
      : { ...s, problems: [`${badName(d.today)}: the date in its name is not a real day, so it is not read`], ranked: [company("Northwind", 1, 7, "yes", { fit: { pay: 0, ai: 2, dev: 2, world: 1, remote: 2 }, pay_known: false })] };
    await route.fulfill({ response: res, json: d });
  });
  await page.goto(`/#/search&token=${TOKEN}`);
  const companies = page.getByRole("region", { name: "Companies to apply to", exact: true });
  await expect(companies.locator(".callout-warn")).toContainText("the date in its name is not a real day");
  await expect(companies.locator(".callout-warn")).toContainText("-13-45.json");
  await expect(companies.locator(".callout-warn")).toContainText("Rename or delete that file.");
  await expect(companies.locator("table")).toHaveCount(0);
  await expect(companies.getByText("How goal fit is scored")).toHaveCount(0);
  await expect(page.getByRole("region", { name: "Study plan", exact: true })).toContainText("No study plan yet");
  await expect(page.getByRole("region", { name: "Measures", exact: true })).toContainText("No measures yet");
  broken = false;
  await page.reload();
  await expect(companies.locator("tbody tr").first()).toContainText("Pay 0? · AI 2");
  await expect(companies.locator("tbody tr").first()).toContainText("7/10");
  // Beside a good file, the bad name is shown under its own path only.
  await expect(companies.locator(".callout-warn")).toHaveText(/^out\/reports\/job-switch-\d{4}-13-45\.json: .*Rename or delete that file\.$/);
});

test("Command center: long remote text keeps a short table cell, and Study plan shows loop coverage and cited learning rules", async ({ page }) => {
  const long = "Remote in the United States and Canada, with travel to an office twice a year for planning; contractors elsewhere in the Americas";
  await page.route("**/api/jobs/search", async (route) => {
    const res = await route.fetch();
    const d = (await res.json()) as Payload;
    const s = switchData(d.today);
    d.switch = {
      ...s,
      ranked: [company("Northwind", 1, 9, "region", { where_remote: long, where_remote_cell: "Remote in the United States and Canada, with travel to an office twice a year …", when_cell: "Top pick · Mon Apr 26" })],
      loop_coverage: [{ part: "system_design", name: "system design", weeks: [4, 5] }, { part: "behavioral", name: "behavioral (scope and influence)", weeks: [2] }, { part: "deep_dive", name: "technical deep dive", weeks: [] }],
      learning_rules: [{ rule: "Space each topic over several weeks", cite: "Cepeda et al. 2006", source: "https://rules.example.com/spacing" }, { rule: "Test yourself instead of rereading", cite: "Dunlosky et al. 2013", source: null }],
    };
    await route.fulfill({ response: res, json: d });
  });
  await page.goto(`/#/search&token=${TOKEN}`);
  const companies = page.getByRole("region", { name: "Companies to apply to", exact: true });
  await expect(companies.locator("tbody tr").first()).toContainText("twice a year …");
  await expect(companies.locator("tbody tr").first()).not.toContainText("contractors elsewhere");
  const card = companies.locator("details").filter({ hasText: "#1 Northwind" });
  await card.locator("summary").click();
  await expect(card).toContainText("contractors elsewhere in the Americas");
  const plan = page.getByRole("region", { name: "Study plan", exact: true });
  await expect(plan.getByRole("heading", { name: "Interview loop coverage" })).toBeVisible();
  await expect(plan).toContainText("system design: weeks 4, 5");
  await expect(plan).toContainText("behavioral (scope and influence): week 2");
  await expect(plan).toContainText("technical deep dive: no week yet");
  await expect(plan.getByRole("heading", { name: "Why the plan works this way" })).toBeVisible();
  await expect(plan.getByRole("link", { name: "Cepeda et al. 2006" })).toHaveAttribute("href", "https://rules.example.com/spacing");
  await expect(plan).toContainText("Dunlosky et al. 2013");
  await expect(plan.getByRole("link", { name: "Dunlosky et al. 2013" })).toHaveCount(0);
});

// Issue #650: the daily scan line. The setting and `ops status` are answered here; the browser's clock is the pinned
// one, because the line takes its own "today" from it. `asked` counts the `ops.status` requests the page sent.
async function scanStub(page: Page) {
  const s = { on: false, run: null as Record<string, unknown> | null, asked: 0, hold: null as Promise<void> | null };
  await page.clock.install({ time: new Date(NOW) });
  await page.route("**/api/config", async (route) => {
    await s.hold;
    const res = await route.fetch();
    const d = (await res.json()) as { settings: { key: string; value: unknown }[] };
    await route.fulfill({ response: res, json: { settings: d.settings.map((x) => (x.key === "jobs_scan_daily" ? { ...x, value: s.on } : x)) } });
  });
  await page.route("**/api/actions/ops.status", async (route) => {
    s.asked += 1;
    const daily_scan = { on: true, last: s.run, ok_days: 5, failed_days: 1 };
    await route.fulfill({ json: { action: "ops.status", argv: [], exit: 1, output: `${JSON.stringify({ daily_scan })}\n` } });
  });
  return s;
}
const scanDay = (ago: number) => new Date(Date.parse(`${NOW.slice(0, 10)}T00:00:00Z`) - ago * 86_400_000).toISOString().slice(0, 10);
const scanRun = (ago: number, result: string, more: Record<string, unknown>) => ({ day: scanDay(ago), at: `${scanDay(ago)}T08:05:00`, result, ...more });

test("Command center: the daily scan line shows while it is on, warns when late or failed, and hides off", async ({ page }) => {
  const scan = await scanStub(page);
  const setting = page.waitForResponse("**/api/config");
  await page.goto(`/#/search&token=${TOKEN}`);
  const openings = page.getByRole("region", { name: "Latest openings", exact: true });
  await expect(openings.locator("tbody tr").first()).toBeVisible();
  await setting;
  await page.waitForTimeout(500);  // time for a wrong `ops.status` request to go out
  await expect(openings).not.toContainText("Daily scan");
  expect(scan.asked).toBe(0);

  scan.on = true;
  scan.run = scanRun(0, "ok", { added: 3 });
  await page.reload();
  await expect(openings).toContainText("3 new postings passed your filters. Last 7 days: 5 ok, 1 failed.");
  await expect(openings.locator(".callout-warn")).toHaveCount(0);

  scan.run = scanRun(4, "ok", { added: 1 });
  await page.reload();
  await expect(openings.locator(".callout-warn")).toContainText("1 new posting passed your filters. No run for 4 days");

  scan.run = scanRun(0, "failed", { error: "not-installed" });
  await page.reload();
  await expect(openings.locator(".callout-warn")).toContainText("career-ops is not installed");
  await expect(openings.locator(".callout-warn")).toContainText("careerbrew ops status");

  scan.run = null;
  await page.reload();
  await expect(openings.locator(".callout-warn")).toContainText("has not run yet");
});

test("Command center: a page left open loads the daily scan again and ages it", async ({ page }) => {
  const scan = await scanStub(page);
  scan.on = true;
  scan.run = scanRun(0, "ok", { added: 3 });
  await page.goto(`/#/search&token=${TOKEN}`);
  const openings = page.getByRole("region", { name: "Latest openings", exact: true });
  await expect(openings).toContainText("3 new postings");

  scan.run = scanRun(0, "failed", { error: "timeout" });
  await page.evaluate(() => window.dispatchEvent(new Event("careerbrew:changed")));
  await expect(openings.locator(".callout-warn")).toContainText("it took over 20 minutes");

  // No new data is reported (the watcher stopped): the line still loads again and counts the days.
  scan.run = scanRun(0, "ok", { added: 3 });
  await page.clock.fastForward(96 * 3_600_000);
  await expect(openings.locator(".callout-warn")).toContainText("No run for 4 days");
});

test("Command center: a cached setting does not run ops status after the scan is turned off", async ({ page }) => {
  const scan = await scanStub(page);
  scan.on = true;
  scan.run = scanRun(0, "ok", { added: 3 });
  await page.goto(`/#/search&token=${TOKEN}`);
  const openings = page.getByRole("region", { name: "Latest openings", exact: true });
  await expect(openings).toContainText("3 new postings");

  await openView(page, "Today");
  await expect(page.getByRole("heading", { level: 1, name: "Today" })).toBeVisible();
  scan.on = false;
  let release = () => {};
  scan.hold = new Promise<void>((r) => (release = r));  // the fresh setting is slow: only the cached one is there
  const before = scan.asked;
  await page.evaluate(() => { window.location.hash = "#/search"; });
  await expect(openings.locator("tbody tr").first()).toBeVisible();
  await page.waitForTimeout(500);
  expect(scan.asked).toBe(before);
  const setting = page.waitForResponse("**/api/config");
  release();
  await setting;
  await page.waitForTimeout(500);
  await expect(openings).not.toContainText("Daily scan");
  expect(scan.asked).toBe(before);
});
