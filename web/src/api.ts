// Typed client for the local careerbrew API (`careerbrew serve`, 127.0.0.1 only).
// The token arrives once in the URL fragment (#token=...), moves to sessionStorage,
// and is sent as a header; the fragment never reaches the server. It lasts across
// restarts (issue #141). New tabs need both a cookie and proof from this origin.

import { inPanel } from "./desktop/panel";
import { slackCopy } from "./pm-copy";

export type Status = "KEEP" | "WATCH" | "PIVOT" | "no-data";

export interface Meeting { start: string; end: string; title: string }
// Issue #143: a task's links and its own why travel with every task row.
export interface TaskLink { label: string; url: string }
export interface TaskContext { links?: TaskLink[]; task_why?: string }
export interface ScheduleItem extends TaskContext { task: string; title: string; start: string; end: string; carry_over: boolean; reason: string; reason_label?: string; project?: string | null }
export interface Plan { day: string; meetings: Meeting[]; free_minutes: number; focus_minutes: number; calibration: number; schedule: ScheduleItem[]; unplaced: string[]; unplaced_titles?: string[]; calendar_errors: string[]; calendar_connected?: boolean }
export interface NextStep extends TaskContext { kind: string; text: string; plain?: string; task?: string; title?: string; reason?: string; reason_label?: string }
export interface ResultRow { kind_label?: string; source_label?: string; id: string; at: string; kind: string; title: string; source: string; feed_source?: string }
export type SourceHealthStatus = "healthy" | "missing" | "stopped" | "stale" | "error" | "unknown";
export interface SourceHealth { health_label?: string; name: string; required: boolean; health: SourceHealthStatus; acquired_at: string | null; checked_at: string | null; age_seconds: number | null; max_age_minutes: number; note?: string }
export interface FeedHealth {
  version: 1; as_of: string; status: SourceHealthStatus;
  reason: "current" | "no-sources" | "direct-gap" | "adapters-stopped" | "required-gap" | "optional-gap" | "connector-gap" | "invalid-config";
  running: boolean; mode: "direct" | "adapter" | "none"; required: number; healthy: number;
  sources: SourceHealth[]; next_expiry: string | null; commands: string[];
  row_review: { status: "current" | "due" | "unknown"; checked_at: string | null; age_seconds: number | null; max_age_minutes: 60 };
}
// `lesson` is here only when the `daily_lesson` setting is on and something is due (issue #279).
export type BudgetWarning = "near" | "projected" | "reached";
interface OutlookReminder { outlook_reconnect?: boolean; outlook_setup?: "feed" | "mail" | "calendar" | "connections" }
export interface Today extends OutlookReminder {
  connection_setup?: { tool: string; missing: "email" | "base_url" | "user" | "token" };
  review_notice?: "pivot" | "unreadable";
  budget_warning?: BudgetWarning; plan: Plan; next: NextStep; results: ResultRow[]; summary: Record<string, number>; lesson_error?: string; lesson?: { kind: string; title: string; why: string };
}
export interface FeedAsk { kind_label?: string; source_label?: string; id: string; source: string; kind: string; at: string; title: string; url: string; waiting_minutes: number; work_minutes: number; overdue: boolean }
// `limit`: the most asks one answer may hold (server.ASKS_LIMIT); past it, the rest are only in the terminal (issue #275).
export interface FeedAsks { asks: FeedAsk[]; total: number; limit: number; events: number; overdue_hours: number; closed_today?: number }
// The last day of a week plan says what was left: `unplaced` (no room in the days) and `too_big` (more than the focus time of any whole day).
export interface TooBig { task: string; title?: string; minutes: number }
export interface WeekDay { day: string; weekday: string; workday: boolean; meetings: Meeting[]; schedule: ScheduleItem[]; free_minutes: number | null; free_minutes_at_most?: boolean; work_hours?: string; unplaced: string[]; unplaced_titles?: string[]; too_big?: TooBig[]; day_focus_minutes?: number; calendar_connected?: boolean }
export interface Week { days: WeekDay[]; calendar_errors?: string[] }
export interface TierRow { tier_label?: string; company: string; title: string; want: number; p_offer: number; ev: number; url: string; posting_id?: string; chosen?: boolean; expired?: boolean }
export interface Strategy { phase?: string; readiness?: number; steps?: string[]; tiers?: Record<"dream" | "target" | "practice", TierRow[]>; skill_gaps?: [string, number][]; used_this_season?: string[] }
export interface BoardJob { stage_label?: string; id: string; company: string; role: string; stage: string | null; want: number | null; salary: number | null; location: string[] | null; remote: string | null; url: string | null; reason_no: string | null; last_their_contact: string | null; created: string | null }
export interface Jobs { strategy: Strategy & { suggested?: Record<"dream" | "target" | "practice", TierRow[]>; suggested_labels?: Record<string, string> }; board: BoardJob[]; unread_reports?: string[] }
// US-117: the job-search command center (`/api/jobs/search`, careerbrew.jobs.center). Dates are "YYYY-MM-DD".
export interface SearchAction { id: string; do: string; why: string; command: string | null; link: string | null; date?: string; skill?: string }
export interface SearchMilestone { id: string; label: string; date: string; days: number; state: "done" | "next" | "later" }
export interface SearchCompany { stage_label?: string; tier_label?: string; company: string; tier: "dream" | "target" | "practice"; title: string | null; want: number | null; ev: number | null; url: string | null; stage: string | null; expired?: boolean }
export interface SearchOpening { chosen_label?: string; source_label?: string; advertised_comp?: string | null; id: string; company: string; title: string; where: string; remote: boolean; pay: [number | null, number | null] | null; want: number; url: string; source: string; chosen: string | null; spent: boolean; expired?: boolean }
export interface SearchLive { stage_label?: string; company: string; stage: string; at: string | null; tier: string | null; quiet_days: number | null; follow_up: boolean }
// The job-switch block (careerbrew.jobs.center.switch): the newest out/reports/job-switch-<date>.json, ranked in code.
export type CanadaWord = "yes" | "region" | "ask" | "no";
export interface SwitchCompany {
  company: string; rank?: number; fit: { pay: number; ai: number; dev: number; world: number; remote: number }; score: number; canada: CanadaWord; pay_known: boolean;
  role: string; fit_note: string; where_remote: string; canada_label: string; canada_note: string; evidence: string; when: string; pay: string;
  rounds: string; judge: string; ai: string; prep: string; story: string; next: string; stage: string; loop_source_kind: string;
  canada_url: string | null; loop_source: string | null; post_date: string | null; ask_by: string | null; checked: string | null;
  // The table cells keep about 15 words; the card shows the whole text. Older payloads lack them.
  where_remote_cell?: string; when_cell?: string;
  // Ask-first rows: the ask-by date has passed (issue 831). Older payloads lack it.
  overdue?: boolean;
}
export interface SwitchWeek { stage_label?: string; week: number; date: string; stage: string; main: string; side: string; check: string; hours: number | null; now: boolean }
export interface JobSwitch {
  // date is null when the only file's name holds no real day: then only its problem shows.
  date: string | null; days_old: number | null; file: string; rule: string;
  ranked: SwitchCompany[]; ask: SwitchCompany[]; excluded: SwitchCompany[]; counts: Record<CanadaWord, number>;
  weeks: SwitchWeek[]; this_week: number | null; starts: string | null;
  phases: { stage_label?: string; weeks: string; dates: string; stage: string; do: string; check: string }[];
  measures: { metric: string; baseline: string; target: string; pivot: string; command: string }[];
  before_start: string; problems: string[];
  // The plan's own checks (bad rows, a week over the weekly hour limit) and its extra lists; older payloads lack them.
  plan_problems?: string[]; ended?: string | null;
  open_questions?: { question: string; next: string; by: string | null; overdue?: boolean }[];
  resources?: { gap: string; resource: string; cost: string; hours: string; link: string | null; checked?: string | null }[];
  loop_coverage?: { part: string; name: string; weeks: number[] }[];
  learning_rules?: { rule: string; cite: string; source: string | null }[];
}
export interface JobSearch {
  today: string;
  target: { role: string | null; start: string | null; weeks_left: number | null; settings: Record<string, number>; problems: string[]; milestones: SearchMilestone[]; plan_end: string | null; plan_late_days: number };
  companies: SearchCompany[];
  companies_chosen: boolean;
  picked: number;
  phase: string | null;
  openings: { scanned: string | null; days_old: number | null; total: number; by_source: Record<string, number>; by_source_labels?: Record<string, string>; rows: SearchOpening[]; unread?: string[] };
  news: { date: string; days_old: number | null; title: string; sections: { heading: string; items: string[] }[]; file: string; error?: string } | null;
  switch?: JobSwitch | null;
  pipeline: { funnel: Record<string, number>; rates: Record<string, number | null>; status: string; lines: { id: string; rule: string }[]; live: SearchLive[] };
  hours: { week: number; plan: number; cap: number; total: number; target_total: number; used_pct: number | null; weeks_elapsed: number; started: string | null; set: boolean; income_per_hour: { value: number | null; why: string | null } };
  next: SearchAction[];
}
export interface Flashcard { topic_label?: string; id: string; question: string; answer: string; explanation?: string; explanation_id?: string; topic: string; tags: string[]; deck: string; mode: "review" | "new" }
export interface CardStats { total: number; new: number; due_now: number; due_today: number; reviewed_today: number; retention_30d: number | null; suspended: string[]; streak_days: number; new_per_day: number; by_topic_labels?: Record<string, string>; by_topic: Record<string, { total: number; due: number; new: number; retention: number | null }> }
export interface Cards { queue: Flashcard[]; stats: CardStats }
export interface Study { next_topic_label?: string; open_question: { id: string; topic: string; topic_label?: string; question: string } | null; due_now: number; reviews_week: number; reviews_total: number; next_topic: string | null; weeks: { from: string; reviews: number }[]; minutes_per_study_day: number | null }
export type Rating = "again" | "hard" | "good" | "easy";
export interface LibraryEntry { status_label?: string; id: string; title: string; section: string; path?: string | null; updated?: string | null; status?: string | null; truncated?: boolean | null; file: string }
export interface Library { pages: LibraryEntry[] }
export interface LibraryPage extends LibraryEntry { markdown: string }
export interface CompanyRow { id: string; name: string; steps: string[]; ai: string; checked: string | null; prep_score: number | null }
export interface Patterns { companies: number; step_share: Record<string, number>; step_share_labels?: Record<string, string>; ai_policy_labels?: Record<string, string>; typical_order: string[]; transitions: [string, string, number][]; ai_policy: Record<string, number>; ai_shared_patterns: { text: string }[] }
export interface Interviews { companies: CompanyRow[]; patterns: Patterns }
export interface LoopStep { id_label?: string; id: string; name?: string; description?: string; typical_minutes?: string; evaluated?: string[]; tips?: { text: string; sources?: string[] }[]; traps?: { text: string; sources?: string[] }[]; company_notes: string }
export interface InterviewDetail { company: string; known: boolean; loop: LoopStep[]; uncovered?: string[]; company_tips: { text: string }[]; values: string[]; ai_policy?: { allowed: string; allowed_label?: string; summary: string; checked: string }; ai_shared?: { text: string }[]; stale?: { reason: string; at: string } | null; source_list: Record<string, { title: string; url: string; checked?: string }> }
export interface Competency { id: string; name: string; coverage: number; need: number; credit: number; priority: number; how_to_close: string }
export interface Task { id: string; title: string; impact: number; urgency: number; estimate_h: number; competencies: string[]; due?: string | null; score: number; promo_bonus: number; project?: string | null }
export interface ProjectRow { name: string; title: string; group: string; parent: string; links: string[]; children: number; depth: number; sources: number; stale: number; archived: boolean; rank?: number | null; focus?: "focus" | "background" }
export interface WatchedSource { kind_label?: string; status_label?: string; kind: string; ref: string; checked_at: string | null; stale: boolean; reference: boolean; reader: string; status?: string }
// A prep project's readiness gate (issue #276): tool, links, questions, quiz; the quiz result is counts only.
export interface PrepGate { gate: string; text: string; done: boolean; at: string | null; note: string; fix: string }
export interface Prep { event_on: string; done: number; total: number; ready: boolean; gates: PrepGate[]; quiz: { at: string; asked: number; missed: number; score: number } | null; quizzes: number }
export interface WatchedProject { name: string; title?: string; group: string; parent: string; archived: boolean; stale_after_days: number; stale: number; last_checked_at: string | null; latest_update: { at: string; kind: string; kind_label?: string; text?: string } | null; sources: WatchedSource[]; prep?: Prep; focus?: "focus" | "background" }
// Active now (issue #198): one ranked project, the same numbers as `careerbrew work priority show`.
// Agent activity on Work (issue #272): each background agent's run, its state from its last event.
export type AgentStatus = "running" | "quiet" | "done" | "failed";
export interface AgentRun { status_label?: string; agent: string; run: string; project: string; status: AgentStatus; title: string; url: string; at: string; started_at: string; events: number }
export interface Agents { counts: Record<AgentStatus, number>; quiet_minutes: number; groups: { project: string; running: number; last_at: string; runs: AgentRun[] }[] }
export interface PriorityRow { name: string; rank: number; match: string[]; open_tasks: number; today: number }
export interface Work { promo: { ladder?: string; level?: string; level_label?: string; overall?: number; competencies: Competency[]; error?: string }; gaps: Competency[]; tasks: Task[]; projects?: ProjectRow[]; watched?: WatchedProject[]; evidence: { id: string; kind: string; kind_label?: string; title: string; at: string; tags: string[] }[] }
// Issue #520: the Projects page (`#/work/projects`, `/api/work/projects`): every project once, grouped by status.
export interface WorkProject { name: string; title: string; group: string; parent: string; status: "active" | "inactive"; status_reason: string; status_since: string; last_update: string | null; sources: number; stale: number; prep?: Prep }
export interface WorkProjects { projects: WorkProject[] }
export interface FocusItem extends TaskContext { title: string; why: string; ref?: string | null; project?: string | null }
export interface Horizon { calendar_errors?: string[]; id: string; label: string; items: FocusItem[]; empty: string }
export interface StaleSource { kind_label?: string; project: string; kind: string; ref: string; age_days: number | null; limit: number }
export interface TomorrowItem extends TaskContext { title: string; project?: string | null; start: string; end: string; ref: string }
export interface Tomorrow { day: string; items: TomorrowItem[]; empty: string }
export interface Focus { at: string; ladder?: string; company_ladder?: boolean; stale?: StaleSource[]; horizons: Horizon[]; tomorrow?: Tomorrow }
// One Dashboard block (`/api/focus/<id>`, issue #142): a horizon, Tomorrow, or the stale sources; the ladder blocks name the ladder.
export interface FocusBlock { id: string; at: string; horizon?: Horizon; ladder?: string; company_ladder?: boolean; tomorrow?: Tomorrow; stale?: StaleSource[] }
// Issue #147: a proposal says where it came from (added_by), its http(s) links, the view Accept lands it in, its
// project and that project's rank in project_priority (priority), its group of alike rows, and "maybe done".
export interface Signal { what: string; url: string; at: string }
export interface InboxItem {
  kind_label?: string;
  id: string; type: "proposal" | "question"; kind: string; text: string; status: string; created_at?: string;
  what?: string; why?: string; accept?: string; dismiss?: string;
  added_by?: string; links?: TaskLink[]; lands?: { label: string; url: string } | null; project?: string; priority?: number | null;
  group?: string; maybe_done?: Signal; expired?: Signal;
}
export interface InboxGroup {
  kind_label?: string;
  id: string; kind: string; count: number; label: string; why: string; accept: string; dismiss: string; added_by: string;
  links: TaskLink[]; lands: { label: string; url: string } | null; project: string; priority: number | null; created_at: string; ids: string[];
}
export interface InboxView { inbox: InboxItem[]; groups?: InboxGroup[]; expired?: InboxItem[] }
export interface InboxGroupResult { decided: number; failed: { id: string; id_label?: string; error: string }[]; left: number }
// Issue #268: a promise you made in a sent message, tracked as a project until done (`work promise list`).
export interface PromiseRow { name: string; title: string; to: string; due: string; overdue: boolean; made_at: string; url: string; parent: string; next: "research" | "draft" | "status"; steps: Record<string, string>; closed: string; ask?: boolean }
// US-119: every personal project on one page (`careerbrew indie dashboard`). Each fact names its source, or says why
// it is unknown. Money and user numbers reach only this owner page, never telemetry or an agent.
export interface IndieFact<V = unknown> { value_label?: string; source_label?: string; value: V | null; source: string; why: string }
type Change = { change_pct?: number | null };
export interface IndieProject { id_label?: string;
  id: string; path_exists: boolean; read_at: string; cached: boolean;
  users: IndieFact<number> & Change & { at?: string };
  mrr: IndieFact<number> & Change & { at?: string };
  revenue: IndieFact<number> & Change & { month?: string };
  open_source: IndieFact<boolean> & { visibility?: string };
  license: IndieFact<string>;
  ci: IndieFact<string> & { status?: string; status_label?: string; workflows?: number; branch?: string };
  rust: IndieFact<boolean> & { share_pct?: number | null };
  stars: IndieFact<number>; open_prs: IndieFact<number>; outside_authors: IndieFact<number>;
  release: IndieFact<string> & { at?: string };
  tasks: IndieFact<string> & { open: IndieFact<number> };
  bet: IndieFact<string> & { kind: string; kind_label?: string; reading_label?: string; hypothesis: string; metric: string; success: number | null; pivot: number | null; lacks: string[]; held: boolean; reading: string; reading_at: string; reading_change_pct: number | null; deadline: string; days_left: number | null };
  goal: IndieFact<string>;
  next: { kind: string; do: string };
  last_commit: IndieFact<string> & { days?: number | null };
  outcomes: IndieFact<number> & { days?: number };
  agent_hours: IndieFact<number> & { days?: number; per_outcome?: number | null };
  attention: { level: "now" | "soon" | "ok"; label: string; reasons: string[] };
}
export interface IndieBoard {
  generated_at: string; cache_hours: number;
  projects: IndieProject[];
  totals: { projects: number; users: number | null; mrr: number | null; revenue: number | null; open_source: number; ci_green: number; rust: number; open_tasks: number; outcomes: number; agent_hours: number | null; needs_you: number };
}

// Issues #1 and #2: the work day that `day update` writes. `sections` is the page order.
export interface WorkDayStep { step: string; status: string; status_label?: string; summary: string; needs_you: string; link: string; started: string; ended: string; next: string; seconds: number | null }
export interface WorkDay { day: string; version: number | null; updated_at: string; stale_after_minutes: number; refresh_in_seconds: number | null; sections: { id: string; title: string; warning?: string }[]; needs_you: { step: string; text: string; link: string; age: string; draft?: boolean }[]; goal_of: Record<string, string>; goal_lines: Record<string, string>; steps: WorkDayStep[] }
export interface Promises { promises: PromiseRow[]; steps: Record<string, string> }
export interface ChecklistStep { id: string; title: string; why: string; view: string; command: string; done: boolean }
export interface Checklist { steps: ChecklistStep[]; done: number; total: number; hidden: boolean; show: boolean }
// today_holds: work tasks the rest of today's plan still holds, so they are not planned for tomorrow too.
export interface DayLog { day: string; tomorrow: string; done: Record<string, string[]>; planned: string[]; today_holds?: number; blockers: string[]; risks?: string[]; housekeeping?: string[]; questions: string[]; advice: string[]; details?: { done: Record<string, RowDetail[]>; planned: RowDetail[] } }
export interface RowDetail { title: string; task?: string; kind?: string; url: string; project: string; why: string; related: string[]; history: { at: string; event: string }[] }
// Issue #214: one owner-only note per PM update line (who benefits, what it should change, a checked result); never sent.
export interface PmWhy { label: string; note: string }
export interface PmCheck { rule: string; line: string; fix: string }  // issue #226: a content rule a line breaks, for the owner only
export interface PmCutCandidate {
  label: string;
  aliases: { spelling: string; norm: string }[];
  recorded_at: string | null;
  report_day: string | null;
  date_basis: "saved" | "report-day" | "unavailable";
}
export interface DayLogView extends InboxView { log: DayLog; markdown: string; pm: { subject: string; body: string; draft?: string; edited?: boolean; updated_at?: string; to: string; via: "slack" | "email"; slack_configured?: boolean; left_out?: string[]; cut_context?: { schema: 1; candidates: PmCutCandidate[] }; why?: PmWhy[]; checks?: PmCheck[] }; history: string[] }
export interface Setting { key_label?: string; source_label?: string; value_label?: string; key: string; value: unknown; source: string; default: unknown; help: string }
// Issue #110: what you did on each row you report on since the last standup.
// Issue #229: `extra` marks an action an agent passed (Slack, meetings, mail); `agent_written` a talking point an agent wrote.
export interface StandupAction { title: string; at: string; when: string; kinds: string[]; nouns: string[]; repo: string; url: string; keys: string[]; via: string; extra?: boolean }
// Issue #271: `proofs` are the live checks a row passed (only with `--proof`); a row that failed never reaches the view.
export interface StandupProof { source_label?: string; source: string; url: string; checked_at: string; quote: string; when: string }
export interface StandupRow { title: string; status: string; owner: string; mine: boolean; keys: string[]; url: string; talking_point: string; talking_points?: string[]; agent_written?: boolean; actions: StandupAction[]; proofs?: StandupProof[] }
export interface StandupGroup { label: string; never_rows: boolean; talking_point: string; talking_points?: string[]; actions: StandupAction[] }
export interface Standup {
  window: { since: string; until: string; tz: string; start: string; end: string; days: number[]; time: string; minutes: number; mode: "previous-day" | "since-last"; compares: string };
  rows: StandupRow[]; groups: StandupGroup[]; hidden: number; has_rows: boolean; cleared?: boolean; saved_at: string; updated?: string; page: string;
  counts: { actions: number; rows: number; shown: number; yours: number; matched: number; hidden: number; on_rows: number; by_group: [string, number][]; talked?: number; extra?: number; gated?: boolean; passed?: number; failed?: number };
}
// Time saved (US-86): minutes saved per local ISO week and action; `time` says which time a cell used (web: your time up
// to copy, send, or accept; cli: run time). `start` is the week's Monday.
export interface TimeSavedCell { runs: number; runs_web: number; runs_cli: number; opened: number; minutes_saved: number; minutes_spent: number; time: "web" | "cli" | "web+cli" | "none" }
export interface TimeSavedWeek { week: string; start: string; runs: number; minutes_saved: number; actions: Record<string, TimeSavedCell> }
export interface TimeSaved { computed: string; this_week: string; measured_baselines: number; baselines: Record<string, { minutes: number; kind: string }>; weeks: TimeSavedWeek[]; minutes_saved_total: number; runs_total: number }
export type NotificationAction = "read" | "accept" | "dismiss" | "snooze";
export interface NotificationItem { id: string; kind: string; source: string; headline: string; title: string; why: string; next: string; priority: number; priority_why: string; count: number; at: string; status: "new" | "snoozed" | "read" | "done" | "dismissed"; snooze_until: string; resolved: string; url: string; link_label: string; accept_label: string; actions: NotificationAction[]; popup: string }
export interface NotificationStatus { enabled: boolean; min_priority: number; quiet_hours: string; daily_cap: number; batch_minutes: number; snooze_minutes: number; backend_kind: string; backend_note: string; quiet_now: boolean; sent_today: number; open: number; unread: number }
export interface Notifications { items: NotificationItem[]; status: NotificationStatus }
export interface ActionArg { name_label?: string; choices_labels?: Record<string, string>; name: string; flag: string | null; kind: "flag" | "choice" | "int" | "number" | "text"; choices: string[] | null; required: boolean; many: boolean; help: string; default: unknown }
export interface Action { name_label?: string; name: string; command: string; help: string; args: ActionArg[]; ui: boolean; terminal_only: string | null; confirm: string | null }
export interface ActionResult { action: string; argv: string[]; exit: number; output: string }
export interface Metric { metric_label?: string; status_label?: string; metric: string; value: number | null; status: Status; success: number; pivot: number; question: string; action: string; higher_is_better: boolean }
export interface Review { metrics: Metric[] }
export interface Handovers { incomplete?: boolean; calls: number; handed: number; share: number | null; commands: { command: string; count: number }[] }
// A run page's content-free summary (`careerbrew report latest --json`); the page itself comes from /api/reports/<id>.
export interface RunItem { id: string; label: string; evidence?: string; why?: string; command: string }
export interface RunSummary { status_label?: string; id: string; run: string; title: string; at: string; status: "ok" | "blocked"; personal: boolean; counts: Record<string, number>; commands: string[]; done: RunItem[]; blockers: RunItem[]; next: RunItem[] }
export interface ConnectorStatus { kind_label?: string; origin_label?: string; kind: string; origin: string; secret: string | null; secret_ok: boolean | null; missing: string[]; ready: boolean; steps: string[] }
export interface Setup extends OutlookReminder { budget_warning?: BudgetWarning; role_label?: string; role: string; plugins: { name: string; version: string; extends: string | null; exec: boolean; provides: string[] }[]; policy: Record<string, unknown>; connectors: ConnectorStatus[] }
export interface Overview { role: string; plugins: { name: string }[]; watcher: { state: string; state_label?: string; running: boolean; reloads: number; today: Record<string, number> } }

export interface Exercise { id: string; order: number; pattern: string; difficulty: string; title: string; statement: string; signature: string; lesson: string; starter: string; hints: string[]; tests: { args: unknown; expected: unknown; note: string }[]; worked_example?: { title: string; statement: string; solution: string }; watch_out?: string[] }
export interface Approval { id: string; title: string; detail: string; by: string; at: string; status: string; note: string }
export interface Mistake { kind_label?: string; at: string; source: string; pattern: string; kind: string; detail: string; tip: string; repeat: boolean }
export interface TeachSummary { steps: number; minutes: number; by_kind: Record<string, number>; mistake_repeat_rate: number | null }
export interface Step { kind_label?: string;
  kind: "approve" | "mistake" | "card" | "lesson" | "exercise" | "drill" | "validate" | "resume" | "done" | "goal";
  title: string; why: string; started: string; setup?: string;
  approval?: Approval; mistake?: Mistake; card?: Flashcard; pattern?: string; lesson?: string; guides?: { title: string; url: string }[]; prompt?: string; example?: { title: string; statement: string; solution: string };
  exercise?: Exercise; attempts?: number;
  drill?: { id: string; topic: string; teach: string; prompt: string; minutes: number; criteria: { id: string; text: string }[] }; job?: TierRow & { posting_id: string; skills?: string[] }; tier?: "dream" | "target" | "practice"; checklist?: string[]; summary?: TeachSummary;
}
export interface Grade { passed: number; total: number; correct: boolean; complexity: { expected: string; ratio: number | null; ok: boolean } | null; style: string[]; style_checked?: boolean; score: number }
export interface SubmitResult { grade: Grade; error: string | null; failing: { i: number; args: unknown; expected: unknown; got?: string; error?: string; line?: number }[]; mistakes: Mistake[]; solution: string | null }
export interface TeachReply { message: string; next: Step; result?: SubmitResult }
export interface Teach { step: Step; summary: TeachSummary; rules_version: string }
export interface Goal { kind_label?: string; id?: string; kind: string; title: string; date?: string | null; company?: string | null; topics?: string[]; minutes_per_day?: number }
export interface Goals { today?: string; queue: Goal[]; long_term: { id?: string; text: string; by?: string | null }[]; upcoming: Goal | null; history: Goal[]; focus: { why: string; activities: string[] }; days_left: number | null; kinds: string[]; plan?: Plan }
export interface GrowthReport {
  error?: string;
  goal: { title: string; minutes_per_day?: number } | null;
  share?: { now: number | null; now_why: string | null; open: number | null; open_why: string | null; target: number };
  tasks?: { id: string; id_label?: string; title?: string; area: string; area_label?: string }[];
  areas?: { id: string; title: string; lesson: boolean; solved: number; exercises: number; done_tasks: number }[];
  moves?: { area: string; area_label?: string; move: string; benefit: string; first_step: string }[];
  push?: { bonus: number; why: string };
}
export interface Improvement { signal: string; ref: string; proposal: string; auto?: string }

const TOKEN_KEY = "careerbrew-token";
// Module scope for this browser page. A fresh link can reuse the same token.
let signInRevision = 0;

function rememberToken(token: string): void {
  sessionStorage.setItem(TOKEN_KEY, token);
  signInRevision++;
}

export function captureToken(hash: string = window.location.hash): string | null {
  const m = hash.match(/token=([A-Za-z0-9_-]+)/);
  if (m) {
    const rest = hash.replace(/[#&]?token=[A-Za-z0-9_-]+/, "");
    window.history.replaceState(null, "", window.location.pathname + window.location.search + (rest.startsWith("#") ? rest : rest ? `#${rest}` : "#/today"));
    rememberToken(m[1]);
  }
  return sessionStorage.getItem(TOKEN_KEY);
}

// Sent when the server answers 401 (a rotated or expired token, or a tab that never had one): the app signs in again or shows the sign-in page.
export const SIGNED_OUT_EVENT = "careerbrew:signed-out";
export type SignIn = "ok" | "signed-out" | "offline" | { error: string; status?: number };

// Browser-profile scope, isolated by scheme, host and port. Rotation and
// expiry invalidate both halves. A storage refusal leaves this tab usable.
const PROOF_KEY = "careerbrew-proof";
const PROOF_HEADER = "X-Careerbrew-Proof";
// An empty store is normal. Only a failed read or write warrants a warning.
export function storageWarning(): string | null {
  const probe = "careerbrew-storage-check";
  try {
    if (localStorage.getItem(probe) === null) {
      localStorage.setItem(probe, "1");
      localStorage.removeItem(probe);
    }
    return null;
  } catch {
    return "Site storage is unavailable. A new tab cannot restore your sign-in. Allow site storage for this address or continue in the signed-in tab.";
  }
}

function rememberProof(res: Response): void {
  const proof = res.headers.get(PROOF_HEADER);
  if (proof) {
    try { localStorage.setItem(PROOF_KEY, proof); } catch { /* storage disabled */ }
  }
}
// Browser-page scope (this module). The browser stores a cookie when its response
// arrives, so requests that can set the sign-in cookie run one at a time, in call order.
let cookieTurn: Promise<unknown> = Promise.resolve();
function inCookieTurn<T>(run: () => Promise<T>): Promise<T> {
  const next = cookieTurn.then(run);
  cookieTurn = next.catch(() => undefined);
  return next;
}

export function keepSignIn(): Promise<void> {
  return inCookieTurn(saveSignIn);
}

async function saveSignIn(): Promise<void> {
  const token = sessionStorage.getItem(TOKEN_KEY);
  if (!token) return;
  const revision = signInRevision;
  const { res } = await request("/api/session", { method: "POST", mode: "same-origin", redirect: "error", headers: { "X-Careerbrew-Token": token, "Content-Type": "application/json" }, body: "{}" });
  if (revision !== signInRevision || sessionStorage.getItem(TOKEN_KEY) !== token) return;
  if (res.ok) rememberProof(res);
  if (res.status === 401 || res.status === 403) window.dispatchEvent(new Event(SIGNED_OUT_EVENT));
}

// Only exact, actionable repairs can cross the server boundary as text.
const knownRepairs = new Set([
  "server error: web_token_max_days is infinity, so set it to a number of days",
  "bad request: web_token_max_days is infinity, so set it to a number of days",
  "server error: the sign-in token cannot be read or saved, so check the data folder",
  "server error: machine.yaml cannot be read, so check it with careerbrew data edit machine.yaml.",
  "Invalid settings. Run careerbrew config show.",
]);
function knownRepair(body: unknown): string | undefined {
  const message = (body as { error?: unknown } | null)?.error;
  return typeof message === "string" && knownRepairs.has(message) ? message : undefined;
}

// Restore from both halves, or upgrade a pre-#3064 cookie on first use.
export async function signIn(refusedToken = sessionStorage.getItem(TOKEN_KEY)): Promise<SignIn> {
  let proof: string | null = null;
  let answer;
  try {
    // A restore can replace an older cookie, so it takes its turn too.
    answer = await inCookieTurn(() => {
      try { proof = localStorage.getItem(PROOF_KEY); } catch { /* storage disabled */ }
      return request("/api/session", {
        mode: "same-origin", redirect: "error", headers: proof ? { [PROOF_HEADER]: proof } : {},
      });
    });
  } catch (error) {
    if (error instanceof ApiError) return { error: error.message, status: error.status };
    return "offline";  // the web app does not run (or restarts): `careerbrew open` starts it
  }
  // A newer link or pairing in this tab takes precedence over the cookie response.
  const current = sessionStorage.getItem(TOKEN_KEY);
  if (current && current !== refusedToken) return "ok";
  const { res } = answer;
  if (!res.ok && res.status !== 401) {
    const repair = knownRepair(answer.body);
    if (repair) return { error: repair };
    return { error: res.status >= 500
      ? "Sign-in failed. Check the data folder and retry."
      : inPanel() ? "Sign-in was refused. Run /work in this chat and retry."
      : "Sign-in was refused. Run `careerbrew open` and retry." };
  }
  const body = res.ok ? ((answer.body ?? {}) as { token?: string }) : {};
  if (!body.token) {
    // A second tab may already have saved a fresh proof during this request.
    if (res.status === 401 && proof) {
      try {
        if (localStorage.getItem(PROOF_KEY) === proof) localStorage.removeItem(PROOF_KEY);
      } catch { /* storage disabled */ }
    }
    // A new link can replace the token while a request is in flight.
    if (refusedToken && sessionStorage.getItem(TOKEN_KEY) === refusedToken) sessionStorage.removeItem(TOKEN_KEY);
    return "signed-out";
  }
  rememberProof(res);
  rememberToken(body.token);
  return "ok";
}

// A new desktop panel tab has no sign-in. It shows a code, and the owner approves
// that code in a terminal; the token then arrives once, over the usual two halves.
export async function pairDesktop(tab: string): Promise<{ code: string } | "ready" | "unavailable"> {
  const revision = signInRevision;
  const initial = sessionStorage.getItem(TOKEN_KEY);
  // The browser must only save a cookie after this page accepts the reply.
  const { res, body } = await request("/api/desktop/pair", {
    method: "POST", mode: "same-origin", redirect: "error", credentials: "omit",
    headers: { "X-Careerbrew-Tab": tab, "Content-Type": "application/json" }, body: "{}",
  });
  const current = sessionStorage.getItem(TOKEN_KEY);
  if (revision !== signInRevision || current !== initial) return current ? "ready" : "unavailable";
  const reply = (body ?? {}) as { token?: string; code?: string };
  if (res.ok && reply.token) {
    rememberToken(reply.token);
    void keepSignIn().catch(() => undefined);
    return "ready";
  }
  return res.ok && typeof reply.code === "string" ? { code: reply.code } : "unavailable";
}

// The live work sessions the desktop daemon lists. Keys are opaque and short-lived.
export interface DesktopRow { key: string; parent?: string; label: string; host?: "claude" | "codex" | "orca"; attention: "now" | "soon" | "working" | "done" }

function exerciseRecovery(offline: boolean): string {
  if (inPanel()) return "Run /work in this chat, sign in here and reload the exercise.";
  return offline ? "The web app does not answer. Run careerbrew open." : "Sign in with careerbrew open and reload this page.";
}
export class ExerciseStorageError extends Error {
  constructor() {
    super(inPanel() ? "Allow site storage in this app and run /work again in this chat."
      : "Site storage is unavailable. Allow site storage for this address, or run careerbrew open and open the exercises in the tab it opens.");
  }
}

// A form navigation cannot attach a header. Use the tab first and restore at most once.
export async function exercisePage(): Promise<string> {
  const initial = sessionStorage.getItem(TOKEN_KEY);
  let token = initial;
  let restored = false;
  for (;;) {
    if (!token) {
      const state = await signIn(initial);
      restored = true;
      if (typeof state === "object") throw new ApiError(state.status ?? 0, state.error);
      if (state === "offline") throw new ApiError(0, exerciseRecovery(true));
      if (state === "signed-out" && storageWarning()) throw new ExerciseStorageError();
      token = sessionStorage.getItem(TOKEN_KEY);
      if (!token || state === "signed-out") throw new ApiError(401, exerciseRecovery(false));
    }
    let answer;
    try {
      answer = await request("/exercises" + window.location.search, {
        mode: "same-origin", redirect: "error", headers: { "X-Careerbrew-Token": token },
      });
    } catch (error) {
      if (error instanceof ApiError) throw error;
      throw new ApiError(0, exerciseRecovery(true));
    }
    const { res, body } = answer;
    if (res.ok && typeof body === "string") return body;
    if (res.status === 401 && !restored) {
      token = null;
      continue;
    }
    if ((body as { error?: unknown } | null)?.error === "Cannot check exercise text.") {
      throw new ApiError(res.status, "Cannot check exercise text. Check the exercise files and retry.");
    }
    const repair = knownRepair(body);
    if (repair) throw new ApiError(res.status, repair);
    if (res.status === 401) throw new ApiError(401, exerciseRecovery(false));
    if (res.status === 403) throw new ApiError(403, "Exercises unavailable. Check your access and retry.");
    throw new ApiError(res.status, "Could not load exercises. Check the data folder and retry.");
  }
}

// The sign-in page's button: the server opens a signed-in tab in the default browser, as `careerbrew open` does. Null when it did.
export async function openSignedInTab(view: string): Promise<string | null> {
  try {
    const { res } = await request("/api/session/open", { method: "POST", mode: "same-origin", redirect: "error", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ view }) });
    if (res.ok) return null;
    return "Could not open a signed-in tab. Run `careerbrew open` in a terminal.";
  } catch (error) {
    if (error instanceof ApiError) return error.message;
    return "the web app does not answer; run `careerbrew open` in a terminal";
  }
}

export class ApiError extends Error {
  status: number;
  constructor(status: number, message: string) {
    super(message);
    this.status = status;
  }
}

// Actions all use POST. Choose the deadline and the advice by the work being done.
// Collection, external tools and the voice bridge can use the full 600 s relay window.
const longReads = new Set([
  "jobs.levels", "jobs.market", "mail.scan", "exercises.check", "backup.verify",
  "indie.dashboard", "plugin.verify", "privacy.scan", "machine.ready",
]);
const longWrites = new Set([
  "checkup", "import.notion", "drill.speak", "jobs.profession",
  "indie.scan", "indie.run", "indie.measure", "work.collect", "work.feed.pull",
  "work.feed.cycle", "work.live.cycle", "plugin.add", "plugin.update", "plugin.refresh",
  "backup.create", "backup.restore", "day.start", "day.run",
]);
const readActions = new Set([
  "actions", "checklist", "signals", "settings.team", "metrics.time-saved",
  "metrics.field", "telemetry.users", "cards.stats", "cards.public-check", "cards.explain-queue",
  "approvals.guidance", "teach.improvements", "work.project.rules",
  "work.feed.pending", "work.feed.links", "work.feed.rules", "work.promise.outcomes",
  "work.promise.stats", "work.gaps", "work.proofs.view", "ladder.levels", "report.latest",
  "changes", "day.log", "day.inbox", "day.suggestions", "day.results", "day.active",
  "day.history", "ops.coverage", "indie.bets", "career.gains",
]);

function requestPolicy(path: string, init: RequestInit | undefined, readOnly: boolean) {
  const action = path.startsWith("/api/actions/") ? path.slice("/api/actions/".length) : "";
  const post = !!init?.method && init.method !== "GET";
  const voice = path === "/api/drill/voice";
  // Only the fetch variant refreshes source pages and saves the result.
  const fetchChanges = action === "changes" && JSON.parse(String(init?.body)).values.fetch === true;
  const resetSignals = action === "signals" && JSON.parse(String(init?.body)).values.action === "reset";
  const selectTeam = action === "settings.team" && !!JSON.parse(String(init?.body)).values.name;
  const read = !fetchChanges && !resetSignals && !selectTeam && (!post || readOnly || longReads.has(action) || readActions.has(action) || /\.(show|list|status)$/.test(action));
  // rust19ops gives four Git steps and npm one day each, and web scripts 900 s.
  const long = fetchChanges || longReads.has(action) || longWrites.has(action) || voice || path === "/api/indie"
    || (post && path === "/api/jobs/profession");
  const limit = action === "ops.install" ? 5 * 86_400_000 + 60_000
    : action === "ops.run" ? 960_000 : long ? 660_000 : read ? 30_000 : 120_000;
  return { limit, read, resetSignals };
}

// One timer per request, including body reads. A caller can still cancel a live poll.
async function request(path: string, init?: RequestInit, readOnly = false) {
  const { limit, read, resetSignals } = requestPolicy(path, init, readOnly);
  const controller = new AbortController();
  const cancel = () => controller.abort();
  if (init?.signal?.aborted) cancel();
  else init?.signal?.addEventListener("abort", cancel);
  let expired = false;
  const timer = setTimeout(() => {
    expired = true;
    cancel();
  }, limit);
  try {
    const res = await fetch(path, { ...init, signal: controller.signal });
    // The exercise form is HTML on success. Errors still use the JSON envelope.
    const html = res.ok && (path === "/exercises" || path.startsWith("/exercises?"));
    const body: unknown = html ? await res.text() : await res.json().catch(() => undefined);
    controller.signal.throwIfAborted();
    return { res, body };
  } catch (error) {
    if (!expired) throw error;
    if (resetSignals) throw new ApiError(408, "We have no answer. Run `careerbrew signals` to check whether the reset was saved before you try again.");
    throw new ApiError(408, !read ? "We have no answer. Check whether the change was saved before you try again." : "This takes too long. Retry.");
  } finally {
    clearTimeout(timer);
    init?.signal?.removeEventListener("abort", cancel);
  }
}

async function call<T>(path: string, init?: RequestInit, readOnly = false): Promise<T> {
  const token = sessionStorage.getItem(TOKEN_KEY) ?? "";
  const { res, body } = await request(path, { ...init, headers: { "X-Careerbrew-Token": token, "Content-Type": "application/json", "X-Careerbrew-Labels": "1", ...(init?.headers ?? {}) } }, readOnly);
  if (res.status === 401) window.dispatchEvent(new Event(SIGNED_OUT_EVENT));
  if (!res.ok) throw new ApiError(res.status, (body as { error?: string } | undefined)?.error ?? res.statusText);
  if (body === undefined) throw new ApiError(res.status, "the server sent a response that is not valid JSON");
  return body as T;
}

// Python's HTTP server names itself in the `Server` header of every answer; the Rust server does not send that name.
async function servedByPython(): Promise<boolean> {
  const answer = await request("/api/ping", { headers: { "X-Careerbrew-Token": sessionStorage.getItem(TOKEN_KEY) ?? "" } })
    .catch(() => undefined);
  return /\bPython\//.test(answer?.res.headers.get("Server") ?? "");
}

// A GET view whose path keys the page's cache of the last answer (issue #142).
function view<T>(path: string): (() => Promise<T>) & { key: string } {
  return Object.assign(() => call<T>(path), { key: path });
}

// POST /api/actions/<name> answers 200 with `exit !== 0` when the command fails (issue #856).
// A control that reloads only on success runs this inside `useAct().run`, so the failure shows in its alert.
// Mirror actions_run::hide_locations for older servers. Consume whole web
// links before checking for a path at a word boundary.
function hideLocations(text: string): string {
  const location = /(https?:\/\/[^\s"'<>\x60]+)|([\w.+%-]+@[\w.-]+\.\w+)|(^|[\s"'([=:,;\x60])(?:~[\w.-]*[/\\]|[/\\]|[a-z]:[/\\]|(?:\.\/)?(?:private|data)[/\\])[^\s"'(),;<>\]\x60]*/gi;
  return text.replace(location, (match, link, email, edge) => link ? match : email ? "[email]" : edge + "[path]");
}

function stopped(name: string, exit: number): string {
  return `${name.split(".").join(" ")} stopped with exit ${exit}`;
}

export function actionFailure(name: string, { output, exit }: ActionResult): string {
  if (output.trim()) return hideLocations(output);
  return `${stopped(name, exit)}. Check what changed before trying again.`;
}

async function runActionOrThrow(name: string, values: Record<string, unknown>, confirm = false): Promise<ActionResult> {
  const out = await api.runAction(name, values, confirm);
  if (out.exit !== 0) throw new Error(hideLocations(out.output).trim().replace(/^error: /, "") || stopped(name, out.exit));
  return out;
}

export interface DrillView { item: { id: string; topic: string; topic_label?: string; prompt: string; mode: string } | null; criteria: { id: string; text: string }[]; stt: boolean }
// A voice answer's keyword grade is only a proposal (#770): nothing is recorded until the confirm call.
export interface DrillVoiceReply { transcript: string; source: "audio" | "typed"; item: string; met: string[]; missed: string[]; recorded: false; feedback: string[] }
export interface DrillVoiceRecorded { row: { met: string[]; missed: string[]; score: number; rating: string }; feedback: string[] }

// US-131: the profession-switch report (`/api/jobs/profession`, careerbrew.jobs.profession.view). A link cell is [text, url].
export type ProfessionCell = string | [string, string];
export interface ProfessionSample { rule: string; status: string; right: number; labelled: number; rows: { id: string; company: string; title: string; url: string; label: string; claim: string }[] }
export interface ProfessionSwitch {
  report: {
    id: string; at: string; question: { from: string; to: string; country: string; place: string; meanings: string[] };
    verdicts: { name: string; text: string; first_step: string; stop_after: number | null; state: string; estimate: string | null }[];
    tables: { title: string; headers: string[]; rows: ProfessionCell[][]; empty: string }[];
    samples: ProfessionSample[];
  } | null;
  me: Record<string, string | number>; countries: [string, string][]; places: string[]; levels: string[];
}

// The goals form posts the lists it read, so the labels the server added stay out of what it sends.
const dropLabels = (key: string, value: unknown) => (key.endsWith("_label") ? undefined : value);

// A legacy server returns the full catalog for this query. Keep only
// the two link fields before the result reaches the mounted Today view.
async function changedInterviews() {
  const data = await call<{ changed?: unknown; companies?: unknown; incomplete?: unknown }>("/api/interviews?changed=1");
  if (data.changed === undefined && Array.isArray(data.companies)) return { links: [], incomplete: false };
  if (!Array.isArray(data.changed)) throw new Error("Invalid interview changes");
  const links = data.changed.map((row: unknown) => {
    if (!row || typeof row !== "object"
      || !("name" in row) || typeof row.name !== "string" || !row.name.trim()
      || !("target" in row) || typeof row.target !== "string" || !row.target.trim() || row.target === "." || row.target === "..") {
      throw new Error("Invalid interview link");
    }
    return { name: row.name, target: row.target };
  });
  return { links, incomplete: data.incomplete === true };
}

export const api = {
  overview: () => call<Overview>("/api/overview"),
  changes: (signal?: AbortSignal) => call<{ version: string; watch_reload_failed?: boolean | null; budget_warning?: BudgetWarning | null }>("/api/changes", { signal, headers: { "X-Careerbrew-Watcher": "1", "X-Careerbrew-Budget": "1" } }),
  tabKey: () => call<{ key: string | null }>("/api/tab-key"),
  today: view<Today>("/api/today"),
  feedAsks: view<FeedAsks>("/api/feed/asks"),
  feedHealth: () => call<FeedHealth>("/api/feed/health"),
  // null: the server's default (the 50 newest); a number asks for that many (issue #275).
  feedAsksUpTo: (limit: number | null) => call<FeedAsks>(`/api/feed/asks${limit ? `?limit=${limit}` : ""}`),
  week: (days = 7) => call<Week>(`/api/week?days=${days}`),
  jobs: view<Jobs>("/api/jobs"),
  jobSearch: view<JobSearch>("/api/jobs/search"),
  professionSwitch: view<ProfessionSwitch>("/api/jobs/profession"),
  askProfession: (body: Record<string, unknown>) => call<ProfessionSwitch>("/api/jobs/profession", { method: "POST", body: JSON.stringify(body) }),
  changedInterviews,
  interviews: view<Interviews>("/api/interviews"),
  interview: (company: string) => call<InterviewDetail>(`/api/interviews/${encodeURIComponent(company)}`),
  work: view<Work>("/api/work"),
  workProjects: view<WorkProjects>("/api/work/projects"),
  priority: view<{ projects: PriorityRow[] }>("/api/priority"),
  agents: view<Agents>("/api/agents"),
  focus: view<Focus>("/api/focus"),
  focusBlock: (id: string) => call<FocusBlock>(`/api/focus/${encodeURIComponent(id)}`),
  daylog: view<DayLogView>("/api/daylog"),
  inboxItems: view<InboxView>("/api/inbox"),
  checklist: view<Checklist>("/api/checklist"),
  daylogFor: (day: string) => call<{ day: string; markdown: string }>(`/api/daylog/${encodeURIComponent(day)}`),
  standup: view<Standup>("/api/standup"),
  inbox: (id: string, action: "accept" | "dismiss" | "answer" | "reopen", text = "") => call<DayLogView>(`/api/inbox/${encodeURIComponent(id)}/${action}`, { method: "POST", body: JSON.stringify({ text }) }),
  // Accept all or Dismiss all of one group (issue #147): the page asks first, then sends yes and the ids it showed, so
  // rows that joined the group since stay open (`left`).
  inboxGroup: (id: string, action: "accept" | "dismiss", ids: string[]) => call<DayLogView & { result: InboxGroupResult }>(`/api/inbox-group/${encodeURIComponent(id)}/${action}`, { method: "POST", body: JSON.stringify({ yes: true, ids }) }),
  timeSaved: view<TimeSaved>("/api/time-saved"),
  promises: view<Promises>("/api/promises"),
  indie: view<IndieBoard>("/api/indie"),
  closePromise: (name: string, how: "done" | "dropped") => call<Promises>(`/api/promises/${encodeURIComponent(name)}/${how}`, { method: "POST", body: "{}" }),
  timing: (saves: string, step: string, seconds: number) => call<{ logged: boolean }>("/api/timing", { method: "POST", body: JSON.stringify({ saves, step, seconds }) }),
  savePmDraft: (day: string, text: string) => call<{ saved: boolean; edited: boolean }>("/api/pm/draft", { method: "POST", body: JSON.stringify({ day, text }) }),
  sendPm: (text: string, to: string, again: boolean) => call<{ sent: { via: string; to: string; ts: string; warning?: string } }>("/api/pm/send", { method: "POST", body: JSON.stringify({ text, to, again }) }),
  actions: view<{ actions: Action[] }>("/api/actions"),
  runAction: (name: string, values: Record<string, unknown>, confirm = false) => call<ActionResult>(`/api/actions/${encodeURIComponent(name)}`, { method: "POST", body: JSON.stringify({ values, confirm }) }, values.dry_run === true || values.check === true),
  runActionOrThrow,
  desktopSessions: () => call<{ rows: DesktopRow[] }>("/api/desktop/sessions", { method: "POST", body: "{}" }, true),
  desktopFocus: (key: string) => call<{ message: string }>("/api/desktop/focus", { method: "POST", body: JSON.stringify({ key }) }),
  // `expected`: the lesson exercise on screen. The desktop opens nothing if it is no longer current.
  desktopVim: (window: string, expected?: string) => call<{ message: string; command?: string }>("/api/desktop/vim", { method: "POST", body: JSON.stringify({ window, expected }) }),
  notifications: view<Notifications>("/api/notifications"),
  notificationAct: (id: string, action: NotificationAction) => call<Notifications>(`/api/notifications/${encodeURIComponent(id)}/${action}`, { method: "POST", body: "{}" }),
  config: view<{ settings: Setting[] }>("/api/config"),
  setConfig: (key: string, value: string) => call<{ settings: Setting[] }>("/api/config", { method: "POST", body: JSON.stringify({ key, value }) }),
  review: view<Review>("/api/review"),
  // Skip the route when the ping identifies Python. If the ping fails, try the summary directly.
  handovers: Object.assign(
    async (): Promise<Handovers | null> => (await servedByPython() ? null : call<Handovers>("/api/handovers")),
    { key: "/api/handovers" },
  ),
  reports: view<{ reports: RunSummary[]; unread?: number }>("/api/reports"),
  report: (id: string) => call<{ summary: RunSummary; html: string }>(`/api/reports/${encodeURIComponent(id)}`),
  setup: view<Setup>("/api/setup"),
  workday: view<WorkDay>("/api/workday"),
  cards: view<Cards>("/api/cards"),
  study: view<Study>("/api/study"),
  reviewCard: (id: string, rating: Rating, seconds?: number) => call<{ review: { due: string; leech: boolean } }>(`/api/cards/${encodeURIComponent(id)}/review`, { method: "POST", body: JSON.stringify({ rating, seconds, queue_only: true }) }),
  library: view<Library>("/api/library"),
  libraryPage: (id: string) => call<LibraryPage>(`/api/library/${encodeURIComponent(id)}`),
  addTask: (t: { title: string; hours: number; impact?: number; urgency?: number; competencies?: string[]; due?: string }) => call<{ task: Task }>("/api/tasks", { method: "POST", body: JSON.stringify(t) }),
  doneTask: (id: string, hours: number) => call<{ task: Task }>(`/api/tasks/${id}/done`, { method: "POST", body: JSON.stringify({ hours }) }),
  teach: view<Teach>("/api/teach"),
  drill: view<DrillView>("/api/drill"),
  drillVoice: (body: { item: string; text?: string; audio?: string; mime?: string }) => call<DrillVoiceReply>("/api/drill/voice", { method: "POST", body: JSON.stringify(body) }, true),
  drillVoiceConfirm: (body: { item: string; met: string[]; source: "audio" | "typed" }) => call<DrillVoiceRecorded>("/api/drill/voice", { method: "POST", body: JSON.stringify({ ...body, confirm: true }) }),
  teachComplete: (step: Step, result: Record<string, unknown>) => call<TeachReply>("/api/teach/complete", { method: "POST", body: JSON.stringify({ step, result }) }),
  teachDraft: (id: string, code: string) => call<{ saved: boolean }>("/api/teach/draft", { method: "POST", body: JSON.stringify({ id, code }) }),
  teachFeedback: (text: string, step: string) => call<unknown>("/api/teach/feedback", { method: "POST", body: JSON.stringify({ text, step }) }),
  improvements: view<{ improvements: Improvement[] }>("/api/teach/improvements"),
  goals: view<Goals>("/api/goals"),
  growth: view<GrowthReport>("/api/growth"),
  // `seen` is the list the save was built on: the server refuses a save on an old one.
  saveGoals: (body: { upcoming?: Goal | null; queue?: Goal[]; long_term?: Goals["long_term"]; seen?: { queue?: Goal[]; long_term?: Goals["long_term"] } }) => call<Goals>("/api/goals", { method: "POST", body: JSON.stringify(body, dropLabels) }),
  chooseJob: (posting_id: string, tier: string) => call<{ chosen: Record<string, string>; warning?: string }>("/api/jobs/choose", { method: "POST", body: JSON.stringify({ posting_id, tier }) }),
  unchooseJob: (posting_id: string) => call<{ chosen: Record<string, string>; warning?: string }>("/api/jobs/unchoose", { method: "POST", body: JSON.stringify({ posting_id }) }),
  flagExplanation: (id: string, note: string) => call<{ flag: { note: string; at: string } }>(`/api/explanations/${encodeURIComponent(id)}/flag`, { method: "POST", body: JSON.stringify({ note }) }),
  watch: (action: "on" | "off" | "pause" | "resume" | "reload") => call<{ watcher: { state: string; state_label?: string; running: boolean } }>(`/api/watch/${action}`, { method: "POST", body: "{}" }),
};

// The address to link to when `raw` is a full http(s) URL with a host; null for javascript:, data:, file:, or a bare path.
export function webUrl(raw: string): string | null {
  try {
    const u = new URL(raw.trim());
    return (u.protocol === "http:" || u.protocol === "https:") && u.hostname ? u.href : null;
  } catch {
    return null;
  }
}

const MD_LINK = /\[([^\]\n]*)\]\((https?:\/\/[^\s)]+)\)/g;
const AUTOLINK = /<(https?:\/\/[^\s>|]+)>/g;

// Slack gets the draft with rich links and a plain fallback. Email keeps its plain subject and body.
export function pmCopyPayload(pm: Pick<DayLogView["pm"], "subject" | "via">, body: string): { text: string; html?: string } {
  if (pm.via === "slack") return slackCopy(body);
  const text = body
    .replace(MD_LINK, (_m: string, label: string, url: string) => (label.trim() && label.trim() !== url ? `${label} (${url})` : url))
    .replace(AUTOLINK, "$1")
    .replace(/\s+$/, "");
  return { text: `${pm.subject}\n\n${text}` };
}

export function pmCopyText(pm: Pick<DayLogView["pm"], "subject" | "via">, body: string): string {
  return pmCopyPayload(pm, body).text;
}

export function hhmm(iso: string): string {
  return iso.length >= 16 ? iso.slice(11, 16) : iso;
}

// "YYYY-MM-DD HH:MM" in this browser's time zone (US-75). A stamp with an offset ("Z", "+00:00") is converted, so an
// approval or a task added in UTC shows the local time; a stamp without one is careerbrew's local time, shown as written.
export function localStamp(iso: string): string {
  const asWritten = iso.slice(0, 16).replace("T", " ");
  if (!/(?:[zZ]|[+-]\d{2}:?\d{2})$/.test(iso)) return asWritten;
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return asWritten;
  const two = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${two(d.getMonth() + 1)}-${two(d.getDate())} ${two(d.getHours())}:${two(d.getMinutes())}`;
}

export function localDate(iso: string): string {
  return localStamp(iso).slice(0, 10);
}

export function pct(x: number | null | undefined): string {
  return x === null || x === undefined ? "—" : `${Math.round(x * 100)}%`;
}

export function duration(minutes: number): string {
  const m = Math.max(0, Math.round(minutes));
  if (m < 60) return `${m}m`;
  return m % 60 ? `${Math.floor(m / 60)}h ${m % 60}m` : `${m / 60}h`;
}
