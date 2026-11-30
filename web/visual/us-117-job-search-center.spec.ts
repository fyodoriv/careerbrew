import { addDays, open, patch, shot, test, TODAY } from "./helpers";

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
    scanned: TODAY, days_old: 0, total: 14, by_source: { Greenhouse: 8, "Hacker News": 4, Lever: 2 },
    rows: [
      { id: "gh:n:1", company: "Northwind", title: "Staff Engineer, Platform", where: "global", remote: true, pay: [210000, 260000], want: 92, url: "https://jobs.example.com/1", source: "Greenhouse", chosen: "dream", spent: false },
      { id: "hn:2", company: "Tailspin", title: "Staff Backend Engineer", where: "americas", remote: true, pay: null, want: 84, url: "https://news.example.com/2", source: "Hacker News", chosen: null, spent: false },
      { id: "lv:3", company: "Litware", title: "Senior Staff Engineer", where: "global", remote: true, pay: [190000, null], want: 71, url: "https://jobs.example.com/3", source: "Lever", chosen: null, spent: false },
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
    { id: "plan-step", do: "Send 3 referral asks", why: "week 5 (applications and referrals): 3.5 of 6 planned hours done", command: "careerbrew jobs list", link: null },
    { id: "milestone-apply", do: "Applications out to your target companies", why: "due in 21 day(s) on the timeline", command: null, link: null, date: addDays(TODAY, 21) },
  ],
};

test("US-117: the command center with every block filled", async ({ page }) => {
  await patch(page, "**/api/jobs/search", () => FULL);
  await open(page, "search");
  await shot(page, "command-center");
});
