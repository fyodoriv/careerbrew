import { addDays, expect, open, patch, shot, test, TODAY } from "./helpers";

// US-117: the job-search command center with every block filled: the next 3 actions, the target and its timeline,
// the pipeline, the latest openings with their sources, the target companies, this week's job news, and hours.
// The seed has no job-search goal or news page, so the whole answer is synthetic (patched in the page).
const ms = (id: string, label: string, n: number, state: string) => ({ id, label, date: addDays(TODAY, n), days: n, state });
const FULL = {
  today: TODAY,
  target: {
    role: "Staff engineer, remote", start: addDays(TODAY, 112), weeks_left: 16, settings: {}, problems: [], plan_end: addDays(TODAY, 90), plan_late_days: 0,
    milestones: [ms("apply", "Applications out to your target companies", 21, "next"), ms("screen", "First screens done", 35, "later"), ms("onsite", "Last onsites done", 63, "later"), ms("offer", "Offer signed; give notice", 98, "later"), ms("start", "First day at the new job", 112, "later")],
  },
  companies: [
    { company: "Northwind", tier: "dream", title: "Staff Engineer", want: 92, ev: 18.4, url: "https://jobs.example.com/northwind", stage: "screen" },
    { company: "Contoso", tier: "target", title: "Senior Staff Engineer", want: 80, ev: 24, url: null, stage: null },
    { company: "Fabrikam", tier: "practice", title: "Principal Engineer", want: 64, ev: 32, url: null, stage: "applied" },
  ],
  companies_chosen: true, picked: 3, phase: "applications and referrals",
  openings: {
    scanned: TODAY, days_old: 0, total: 14, by_source: { "career-ops": 14 },
    rows: [
      { id: "1", company: "Northwind", title: "Staff Engineer, Platform", where: "New York", remote: false, pay: null, want: 92, url: "https://jobs.example.com/1", advertised_comp: "USD 210k–260k/year", source: "career-ops", chosen: "dream", spent: false },
      { id: "2", company: "Tailspin", title: "Staff Backend Engineer", where: "", remote: false, pay: null, want: 84, url: "https://news.example.com/2", advertised_comp: null, source: "career-ops", chosen: null, spent: false },
      { id: "3", company: "Litware", title: "Senior Staff Engineer", where: "Seattle", remote: false, pay: null, want: 71, url: "https://jobs.example.com/3", advertised_comp: "USD 190k/year", source: "career-ops", chosen: null, spent: false },
    ],
  },
  news: {
    date: addDays(TODAY, -1), days_old: 1, title: "Job trends: this week", file: "out/reports/job-trends.html",
    sections: [
      { heading: "Changes this week", items: ["Remote staff roles up 6% on the boards you scan", "Two target companies opened platform teams"] },
      { heading: "Companies to watch", items: ["Tailspin: a new staff role every week"] },
    ],
  },
  pipeline: {
    funnel: { applied: 6, screen: 3, onsite: 1, offer: 0 }, rates: { "applied-to-screen": 0.5, "screen-to-onsite": 0.33, "onsite-to-offer": null }, status: "on-track", lines: [],
    live: [
      { company: "Northwind", stage: "screen", at: addDays(TODAY, -2), tier: "dream", quiet_days: 2, follow_up: false },
      { company: "Fabrikam", stage: "applied", at: addDays(TODAY, -9), tier: "practice", quiet_days: 9, follow_up: true },
    ],
  },
  hours: { week: 3.5, plan: 6, cap: 8, total: 21, target_total: 78, used_pct: 26.9, weeks_elapsed: 4, started: addDays(TODAY, -28), set: true, income_per_hour: { value: null, why: "set your salaries in jobs/preferences-2027.yaml" } },
  next: [
    { id: "follow-up-fabrikam", do: "Follow up with Fabrikam", why: "applied with no change for 9 days", command: "careerbrew jobs log 'Fabrikam' practice <stage>", link: null },
    { id: "plan-step", do: "Send 3 referral asks", why: "week 5 (applications and referrals): 3.5 of 6 planned hours done", command: "careerbrew jobs strategy", link: null },
    { id: "milestone-apply", do: "Applications out to your target companies", why: "due in 21 day(s) on the timeline", command: null, link: null, date: addDays(TODAY, 21) },
  ],
};

test("US-117: the command center with every block filled", async ({ page }) => {
  await patch(page, "**/api/jobs/search", () => FULL);
  await open(page, "search");
  await shot(page, "command-center");
  await shot(page.getByRole("region", { name: "Latest openings", exact: true }), "latest-openings");
});

// With a job-switch file: the ranked companies (Canada gate, where-remote, when to apply), one card per company,
// Ask first, Excluded, the study plan with this week marked, and the measures. Synthetic companies only.
const fit = (pay: number, ai: number, dev: number, world: number, remote: number) => ({ pay, ai, dev, world, remote });
const row = (company: string, rank: number, f: ReturnType<typeof fit>, canada: "yes" | "region" | "ask" | "no", more: Record<string, unknown>) => ({
  company, rank, fit: f, score: f.pay + f.ai + f.dev + f.world + f.remote, canada, pay_known: true, role: "Staff Engineer", fit_note: "", where_remote: "North America",
  canada_label: "Job post", canada_note: "", evidence: "", when: "During application week", pay: "US$220k–260k", rounds: "1 Recruiter · 2 Coding · 3 System design · 4 Values",
  judge: "Design depth and clear writing", ai: "Not allowed in live rounds", prep: "Two timed design drills", story: "", next: "Apply during application week", stage: "Not started",
  loop_source_kind: "official page", canada_url: "https://jobs.example.com/post", loop_source: "https://jobs.example.com/loop", post_date: addDays(TODAY, -30), ask_by: null, checked: addDays(TODAY, -1), ...more,
});
const weeks = Array.from({ length: 8 }, (_, i) => ({ week: i + 1, date: addDays(TODAY, (i - 1) * 7), stage: i < 3 ? "Foundations" : "Staff design", main: ["Design basics", "Key technologies", "First graded drill", "Frontend design", "Technical deep dive on a shipped design", "Mock with a peer", "Write the design doc", "Second mock"][i], side: i % 2 ? "Story bank" : "Read one engineering blog post", check: i === 7 ? "Check for a signed offer" : i === 2 ? "8 stories ready" : "", hours: 5, now: i === 1 }));
const plannedHours = weeks.reduce((total, week) => total + week.hours, 0);
const priorHours = 78;
const offerDay = (Date.parse(weeks[weeks.length - 1].date) - Date.parse(TODAY)) / 86_400_000;
const SWITCH = {
  ...FULL,
  target: {
    ...FULL.target, start: addDays(TODAY, offerDay + 14), weeks_left: offerDay / 7 + 2, plan_end: weeks[weeks.length - 1].date,
    milestones: [ms("apply", "Applications out", 7, "next"), ms("screen", "First screens done", 14, "later"), ms("onsite", "Last onsites done", 28, "later"), ms("offer", "Offer signed; give notice", offerDay, "later"), ms("start", "First day at the new job", offerDay + 14, "later")],
  },
  hours: { ...FULL.hours, plan: weeks[1].hours, target_total: plannedHours, used_pct: 100 * FULL.hours.total / plannedHours },
  next: [
    { id: "study-week", do: `Study week 2: ${weeks[1].main}`, why: `Foundations; ${weeks[1].hours} h planned`, command: null, link: null },
    { id: "milestone-apply", do: "Applications out", why: "due in 7 days", command: null, link: null, date: addDays(TODAY, 7) },
    FULL.next[0],
  ],
  switch: {
    date: addDays(TODAY, -1), days_old: 1, file: "out/reports/job-switch.json", rule: "Goal fit = pay + AI + developer tools + helps the world or creativity + remote-first, 0 to 2 points each. Ties: pay, then AI, then name.",
    ranked: [
      row("Northwind", 1, fit(2, 2, 2, 1, 2), "region", { where_remote: "North America (this post)" }),
      row("Contoso", 2, fit(2, 1, 2, 1, 2), "yes", { where_remote: "US + Canada", when: "During application week" }),
      row("Fabrikam", 3, fit(0, 1, 2, 1, 2), "yes", { where_remote: "Anywhere", when: "During application week", pay_known: false, pay: "Unposted" }),
    ],
    ask: [row("Litware", 0, fit(2, 2, 1, 1, 2), "ask", { ask_by: addDays(TODAY, 7), canada_note: "Names Remote, no country" })],
    excluded: [row("Proseware", 0, fit(2, 2, 1, 0, 1), "no", { evidence: "0 of 31 open posts name Canada", post_date: null })],
    counts: { yes: 2, region: 1, ask: 1, no: 1 },
    weeks, this_week: 2, starts: weeks[0].date,
    phases: [
      { weeks: "1–3", dates: "three weeks", stage: "Foundations", do: "System design basics and an 8-story bank.", check: "8 stories ready" },
      { weeks: "4–8", dates: "five weeks", stage: "Staff design", do: "Staff and frontend design drills.", check: "Mock 4 of 5" },
    ],
    measures: [
      { metric: "Search hours per offer", baseline: `${priorHours} h last search`, target: `${plannedHours} h (${Math.round(100 * (1 - plannedHours / priorHours))}% planned reduction)`, pivot: `Review after ${priorHours / 2} h without an offer`, command: "careerbrew jobs metric hours-per-offer" },
      { metric: "Search hours this week", baseline: `${FULL.hours.week} h so far`, target: "5 h a week", pivot: "Under 3 h two weeks in a row: drop a resource", command: "careerbrew jobs metric hours-week" },
      { metric: "Mean drill score over 14 days", baseline: "0.4 across recent drills", target: "0.8", pivot: "Under 0.6: add 4 weeks", command: "careerbrew jobs metric drill-score" },
    ],
    before_start: "Block 5 hours a week in your calendar.", problems: [], plan_problems: [], ended: null,
    open_questions: [{ question: "Does Litware hire remote in Canada?", next: "Ask the recruiter on the first call", by: addDays(TODAY, 7) }],
    loop_coverage: [{ part: "system_design", name: "System design", weeks: [1, 4, 7] }, { part: "behavioral", name: "Behavioral scope", weeks: [2, 4, 6, 8] }, { part: "deep_dive", name: "Technical deep dive", weeks: [5] }],
    learning_rules: [{ rule: "Revisit each story on spaced practice days.", cite: "Distributed practice review (2006)", source: "https://doi.org/10.1037/0033-2909.132.3.354" }],
    resources: [
      { gap: "System design", resource: "A system design primer", cost: "free", hours: "20 h", link: "https://learn.example.com/design", checked: addDays(TODAY, -3) },
      { gap: "Staff scope and behavioral", resource: "A staff engineer guide", cost: "book, about US$50", hours: "8 h", link: null },
    ],
  },
};

test("US-117: the command center with a job-switch file", async ({ page }) => {
  await patch(page, "**/api/jobs/search", () => SWITCH);
  await open(page, "search");
  const hours = page.getByRole("region", { name: "Hours", exact: true });
  await expect(hours).toContainText("target 40 h (52.5% used)");
  const measure = page.getByRole("row").filter({ hasText: "Search hours per offer" });
  await expect(measure).toContainText("40 h (49% planned reduction)");
  await expect(measure).toContainText("Review after 39 h without an offer");
  const excluded = page.getByRole("listitem").filter({ hasText: "0 of 31" });
  await expect(excluded).toContainText("Post date unavailable");
  await shot(page, "command-center-switch");
});
