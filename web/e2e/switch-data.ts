// One synthetic job-switch payload (crates/career/src/center_switch.rs), for the specs that patch /api/jobs/search.
export const company = (name: string, rank: number, score: number, canada: "yes" | "region" | "ask" | "no", extra: Record<string, unknown> = {}) => ({
  company: name, rank, score, canada, fit: { pay: 2, ai: 2, dev: 2, world: 1, remote: score - 7 }, pay_known: true,
  role: "Staff Engineer", fit_note: "", where_remote: "North America", canada_label: "Job post", canada_note: "", evidence: "Remote in Canada",
  when: "Top pick · Mon Apr 26", pay: "US$240k", rounds: "1 Recruiter · 2 Coding · 3 Design", judge: "Product sense", ai: "Not allowed",
  prep: "Two design drills", story: "", next: "Apply the week of Mon Apr 26", stage: "Not started", loop_source_kind: "official page",
  canada_url: `https://jobs.example.com/${rank}`, loop_source: "https://jobs.example.com/loop", post_date: null, ask_by: null, checked: null, ...extra,
});

// One synthetic job-switch payload; `weekDays` places each study week's Monday in days from today.
export type Payload = { today: string; switch?: unknown };
export const day = (today: string, n: number) => new Date(Date.parse(`${today}T00:00:00Z`) + n * 86_400_000).toISOString().slice(0, 10);
export function switchData(today: string, weekDays = [-7, 0, 7, 14, 21, 28]) {
  const at = (n: number) => day(today, n);
  const now = weekDays.findIndex((n) => n <= 0 && n > -7);
  return {
    date: at(-1), days_old: 1, file: `out/reports/job-switch-${at(-1)}.json`, rule: "Goal fit = pay + AI + developer tools + helps the world or creativity + remote-first.",
    ranked: [company("Northwind", 1, 9, "region", { post_date: at(-30), checked: at(-1) }), company("Contoso", 2, 8, "yes", { where_remote: "US + Canada" })],
    ask: [company("Litware", 0, 8, "ask", { post_date: at(-30), ask_by: at(20), canada_note: "Names Remote, no country" })],
    excluded: [company("Proseware", 0, 8, "no", { evidence: "0 of 12 open posts name Canada" })],
    counts: { yes: 1, region: 1, ask: 1, no: 1 },
    weeks: weekDays.map((n, i) => ({ week: i + 1, date: at(n), stage: i < 3 ? "Foundations" : "Staff design", main: `Main task ${i + 1}`, side: `Side task ${i + 1}`, check: i === 2 ? "8 stories ready" : "", hours: 5, now: i === now })),
    this_week: now >= 0 ? now + 1 : null, starts: weekDays.length ? at(weekDays[0]) : null,
    phases: [{ weeks: "1–3", dates: "three weeks", stage: "Foundations", do: "System design basics", check: "8 stories ready" }, { weeks: "4–6", dates: "three weeks", stage: "Staff design", do: "Design drills", check: "Mock 4 of 5" }],
    measures: [{ metric: "Study hours per week", baseline: "0 h", target: "5 h a week", pivot: "Under 3 h two weeks in a row: drop a resource", command: "careerbrew jobs metric hours-week" }],
    before_start: "Block 5 hours a week.", problems: [] as string[], plan_problems: [] as string[], ended: null as string | null,
    open_questions: [{ question: "Does Litware hire remote in Canada?", next: "Ask the recruiter", by: at(20) }],
    resources: [{ gap: "System design", resource: "A design primer", cost: "free", hours: "20 h", link: "https://learn.example.com/design" }],
  };
}
