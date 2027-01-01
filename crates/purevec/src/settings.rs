//! Set `settings`: the pure value logic of `src/careerbrew/config.py` over an
//! in-memory settings map. It holds the 13 self-contained validators, the
//! `timezone`, `stt_model` and `pm_send_via` lambdas, `DEFAULTS` in order
//! (with the 8 generated `time_baseline_*` keys), `effective` precedence,
//! `get`, the `set_value` error texts and the `unset` rule for a stored
//! `None`. Ops: `effective`, `get`, `set`, `unset`. The file read and write,
//! the event, and the validators that call workday modules or tzdata
//! (`work_steps`, `work_checkouts`, `work_signin_probe`, `standup_tz`), and
//! `indie_session_model`, which reads config/models.yaml, are not
//! ported: `set` answers `{"refused": "delegated"}` for those keys.
//!
//! The matchers are hand-written and follow Python's `re` on `str`: `\d` is
//! any Unicode decimal digit (category Nd) and `\s` is `str.isspace()`.
use serde_json::{json, Value};

/// A default value.
enum D {
    Str(&'static str),
    Int(i128),
    Bool(bool),
    Ints(&'static [i128]),
    Strs(&'static [&'static str]),
}

/// Saved value shape and the bounds used by config set.
pub enum SettingType {
    Text,
    Number {
        low: i128,
        high: i128,
        example: i128,
    },
    Flag,
    List,
}

pub fn setting_type(key: &str) -> Option<SettingType> {
    if key
        .strip_prefix("time_baseline_")
        .is_some_and(|action| BASELINE_ACTIONS.contains(&action))
    {
        return Some(SettingType::Number {
            low: 0,
            high: 600,
            example: 0,
        });
    }
    let (_, default, parser, _) = DEFAULTS.iter().find(|row| row.0 == key)?;
    Some(match (default, parser) {
        (D::Int(example), P::Int(low, high)) => SettingType::Number {
            low: *low,
            high: *high,
            example: *example,
        },
        (D::Bool(_), _) => SettingType::Flag,
        (D::Ints(_) | D::Strs(_), _) => SettingType::List,
        _ => SettingType::Text,
    })
}

/// Whether the setting takes one value of a fixed list, so its value is an id with words for it.
pub fn has_choices(key: &str) -> bool {
    // The session models are a list in config/models.yaml, checked by the web crate.
    key == "indie_session_model"
        || DEFAULTS
            .iter()
            .any(|row| row.0 == key && matches!(row.2, P::Choice(_) | P::PmSendVia))
}

/// Literal choices declared in the settings table, in help order.
pub fn fixed_choices(key: &str) -> &'static [&'static str] {
    match DEFAULTS.iter().find(|row| row.0 == key) {
        Some((_, _, P::Choice(choices), _)) => choices,
        _ => &[],
    }
}

/// A validator.
enum P {
    Text,
    Hhmm,
    Int(i128, i128),
    Days,
    List,
    Bool,
    Email,
    Priority,
    Stt,
    Quiet,
    ArtifactUrl,
    HttpUrl,
    ToolSources,
    Choice(&'static [&'static str]),
    Same,
    PmSendVia,
    PmDraftAt,
    Delegated,
}

/// `DEFAULTS` before the generated `time_baseline_*` keys: key, default,
/// validator, help, in insertion order.
const DEFAULTS: &[(&str, D, P, &str)] = &[
    ("jobs_weakest_first", D::Strs(&[]), P::Delegated, "drill areas in priority order: coding, system-design, behavioral (comma-separated)"),
    ("jobs_last_funnel", D::Strs(&[]), P::Delegated, "last search counts in order: applied, screen, onsite, offer (comma-separated)"),
    ("ladder", D::Str("generic-swe"), P::Text, "promotion ladder id (a company plugin sets its own)"),
    ("target_level", D::Str("senior"), P::Text, "the level you are working toward, a level of the ladder"),
    ("work_start", D::Str("09:00"), P::Hhmm, "work day start, local time"),
    ("work_end", D::Str("17:30"), P::Hhmm, "work day end, local time"),
    ("work_wrap_minutes", D::Int(30), P::Int(0, 240), "the /work day switches to wrap-up this many minutes before work_end: the loops keep running, tomorrow's handoff is written, and one reminder pops up (with notify_events on); at work_end the day ends by itself"),
    ("work_days", D::Ints(&[0, 1, 2, 3, 4]), P::Days, "workdays, Monday=0"),
    ("timezone", D::Str(""), P::Same, "IANA time zone; empty means the system one"),
    ("backup_targets", D::Strs(&[]), P::List, "local restic repositories, comma-separated (empty: ~/Backups/careerbrew)"),
    ("backup_icloud", D::Bool(false), P::Bool, "also write each encrypted backup to iCloud Drive/careerbrew (opt-in; refused on a corporate machine)"),
    ("serve_port", D::Int(8765), P::Int(1024, 65535), "port of the local web app"),
    ("web_cache_seconds", D::Int(300), P::Int(0, 3600), "web views answer a repeat from memory until a data file, a setting, or the clock changes, at most this long (calendar feeds); 0: off"),
    ("web_token_max_days", D::Int(30), P::Int(1, 365), "the web app's sign-in token lasts this many days across restarts, then the next `careerbrew open` makes a new one (`careerbrew web rotate-token` does it now)"),
    ("web_tab_cache", D::Bool(true), P::Bool, "each browser tab keeps the last data of every view it showed, encrypted with a key only the running app holds, so a reload shows it at once (off: memory only, a reload loads again)"),
    ("web_server", D::Str("native"), P::Choice(&["native"]), "which program serves the web app: native, the only one (a saved `python` value is ignored)"),
    ("start_watch", D::Bool(true), P::Bool, "`careerbrew` with no arguments turns the day watcher on"),
    ("start_web", D::Bool(true), P::Bool, "`careerbrew` with no arguments starts the web app in the background"),
    ("questions_per_day", D::Int(5), P::Int(0, 50), "most open questions careerbrew asks at once"),
    ("inbox_group_min", D::Int(3), P::Int(2, 100), "this many or more alike suggestions (same kind, project, and source) show as one group with Accept all, Review each, and Dismiss all"),
    ("inbox_expire_done", D::Bool(true), P::Bool, "hide a suggestion when data careerbrew already reads shows it done elsewhere (a PR merged, a review you gave, CI green); an unsure match only says maybe done; Bring back undoes it"),
    ("first_run_checklist", D::Bool(true), P::Bool, "show the Getting started checklist on Dashboard until every step is done (false: hide it)"),
    ("run_pages", D::Bool(true), P::Bool, "long runs (scripts/checkup.sh, `careerbrew`, review, work collect, day plan, day render, checkup, machine ready, machine new-user, plugin new) end with an HTML page (done, blockers, next) and print only its path and one summary line (off: their step text)"),
    ("pm_report_title", D::Str("Daily update"), P::Text, "subject and first line of the PM report"),
    ("metrics_share", D::Bool(false), P::Bool, "write a weekly numbers-only metrics file for agentbrew's metrics share (opt-in)"),
    ("telemetry_consent", D::Str("unset"), P::Choice(&["unset", "yes", "no"]), "your answer about anonymous usage counts to PostHog EU: unset (nothing is sent), yes, or no; change it with careerbrew telemetry on | off"),
    ("checkup_artifact_url", D::Str(""), P::ArtifactUrl, "this machine's repo health Dashboard on claude.ai: /work checkup refreshes it from `careerbrew report public` (empty: the next checkup creates one)"),
    ("pro_data_url", D::Str(""), P::HttpUrl, "the Pro data waitlist page: the promotion and interview pages show one static link to it (no network call, no tracking; empty: no link)"),
    ("pm_send_via", D::Str("slack"), P::PmSendVia, "how Send delivers the PM update: slack (posts it) or email (opens a draft)"),
    ("pm_draft_at", D::Str("off"), P::PmDraftAt, "the afternoon PM update: off (default), auto (an hour before work_end) or HH:MM; on a work day the watch pass then asks once, holds the automatic wrap-up until careerbrew day end, and has the agent keep the draft current; nothing is sent"),
    ("pm_slack", D::Str(""), P::Text, "Slack channel or person for the PM update: a channel id, #channel, or a member id (U...)"),
    ("pm_email", D::Str(""), P::Email, "your PM's address when pm_send_via is email: Send opens a draft to it"),
    ("project_priority", D::Strs(&[]), P::Priority, "projects by priority, rank 1 first: name=glob|glob, ... (globs match repos, ticket keys, titles); the PM update, plan, and Next step follow it"),
    ("feed_keep_days", D::Int(30), P::Int(1, 365), "days the work feed keeps each original event (encrypted); its analysis (triage, personal flag) stays"),
    ("feed_tool_sources", D::Strs(&[]), P::ToolSources, "MCP tools whose replies `work feed transcript` stores from an agent session, glob=source, comma-separated (for example mcp__chat__*=chat, mcp__tickets__*=tickets)"),
    ("live_source_max_age_minutes", D::Int(15), P::Int(1, 10080), "maximum acquisition age in minutes for a validated live-source reply; a source max_age_minutes overrides it"),
    ("live_open_links", D::Bool(false), P::Bool, "the live cycle opens the links in kept events to summarize them (off: each link waits for your agent); never private or local addresses, at most 1 MB per page"),
    ("review_status_reactions", D::Str(""), P::Text, "show a review ask's status as your own emoji reactions on the chat message (needs the slack scope reactions:write): on, or seen=eyes,approved=white_check_mark,commented=speech_balloon,changes=x"),
    ("feed_ask_overdue_hours", D::Int(8), P::Int(1, 168), "work hours (work_start to work_end on work_days) an open ask waits before Today and `work feed show` mark it overdue"),
    ("project_memory_sync", D::Bool(true), P::Bool, "a project's memory file edit updates the project (links, trackers, status), and matching work-tool items go into it as dated notes"),
    ("stt_command", D::Str(""), P::Stt, "local speech-to-text command for voice practice; {audio} is the file, stdout is the transcript (empty: whisper-cli with stt_model)"),
    ("stt_model", D::Str(""), P::Same, "path to a whisper.cpp model file (ggml-*.bin) used when stt_command is empty"),
    ("notify_events", D::Bool(false), P::Bool, "notify me about important new events: pages, direct messages, review requests, mentions, high-priority suggestions (opt-in)"),
    ("notify_min_priority", D::Int(4), P::Int(1, 5), "notify only at or above this priority: 5 a page on you, 4 a DM or review request, 3 a mention, important mail, or suggestion (+1 for your rank-1 project)"),
    ("notify_quiet_hours", D::Str("19:00-08:00"), P::Quiet, "no pop-ups between these local times, HH:MM-HH:MM (none: no quiet hours); held ones arrive together after"),
    ("notify_daily_cap", D::Int(6), P::Int(0, 50), "most pop-ups a day; past it, new ones wait in the web app's Notifications view"),
    ("notify_batch_minutes", D::Int(10), P::Int(0, 240), "new events within this many minutes of the last pop-up arrive together in the next one"),
    ("notify_snooze_minutes", D::Int(60), P::Int(5, 1440), "Snooze hides a notification for this many minutes, then it comes back"),
    ("notify_backend", D::Str("auto"), P::Choice(&["auto", "alerter", "terminal-notifier", "osascript"]), "how pop-ups show: auto picks alerter (buttons), then terminal-notifier (click opens), then osascript (plain)"),
    ("standup_days", D::Ints(&[0, 1, 2, 3, 4]), P::Days, "standup weekdays, Monday=0; a Monday report counts from the last standup day of the week before"),
    ("standup_time", D::Str("10:00"), P::Hhmm, "standup start, HH:MM in standup_tz"),
    ("standup_tz", D::Str(""), P::Delegated, "IANA time zone of the standup and of evidence times with no offset (empty: the timezone setting)"),
    ("standup_window", D::Str("previous-day"), P::Choice(&["previous-day", "since-last"]), "where the standup report starts: previous-day (the previous standup day's standup, all day long) or since-last (the last standup that has ended, today's too)"),
    ("standup_minutes", D::Int(15), P::Int(1, 240), "standup length; a report run during the standup still counts from the one before"),
    ("standup_prep_minutes", D::Int(0), P::Int(0, 240), "minutes before the standup of the day that the day watcher builds the standup page; 0 (the default) is off, 30 is usual. The time is today's calendar meeting with a standup title, else standup_time when set"),
    ("standup_proof_minutes", D::Int(60), P::Int(1, 1440), "how old a live proof passed with `work standup --proof` may be at each build; an older one fails its row (issue #271)"),
    ("agent_quiet_minutes", D::Int(60), P::Int(1, 1440), "a background agent's run whose last `work agent event` is running and older than this shows as quiet in Agent activity (issue #272)"),
    ("work_chat_limit", D::Int(150000), P::Int(0, 1000000), "ask the worker to save a note and stop above this many input tokens per call (0 turns the limit off)"),
    ("work_loop_min_seconds", D::Int(600), P::Int(60, 3600), "the shortest time `day loop pass` asks an agent to wait for its next pass (`day loop run` keeps its own measured time)"),
    ("work_session_cap", D::Int(3), P::Int(1, 20), "most project sessions live at once on /work (`work session open`); one per project, reused all day (issue #274)"),
    ("work_session_reopen", D::Bool(false), P::Bool, "day start asks the agent to reopen each pending session of the last work day (off: it only offers them)"),
    ("work_weekly_maintenance", D::Bool(false), P::Bool, "day run starts `dotfiles maintenance work-session` and does not wait; dotfiles runs one pass in seven days (#1167; off, and never on a corporate machine)"),
    ("work_repair", D::Bool(true), P::Bool, "let the running watcher return tasks after a confirmed worker exit"),
    ("work_restart", D::Bool(false), P::Bool, "use AI subscription time to restart or repair returned issues on a personal machine"),
    ("work_daily_budget", D::Int(0), P::Int(0, 100_000), "US dollars per day for all AI chats on this machine at list prices, not the bill of a subscription; 0 is off"),
    ("work_plan_merge", D::Str("worker"), P::Choice(&["worker", "coordinator"]), "who merges a careerbrew change of `/work plan`: worker (after a fresh review and a green local-gate) or coordinator (only the session that runs the plan)"),
    ("proofs_fetch_tickets", D::Bool(false), P::Bool, "`work proofs view monthly --fill` also asks each jira source for the closed tickets of the month (read only; off: it reads only what `work collect` saved)"),
    ("pm_standup_draft", D::Bool(false), P::Bool, "the daily update draft gets one first-person line for each of your standup items of the day (off: the draft comes from recorded work only)"),
    ("coach_page_id", D::Str(""), P::Text, "the published page of your career coach (#199); with coach_source_file, a `career-coach` session is not done while the page is older than your last change; empty: off"),
    ("coach_source_file", D::Str(""), P::Text, "the file that page is built from (holds your top action); `~/` is your home folder, else relative to the data folder"),
    ("coach_published_at", D::Str(""), P::Text, "when that page was last published (RFC3339); the coach sets it after each publish"),
    ("indie_roots", D::Str("~/apps"), P::Same, "folders that hold your own repos, comma-separated; `careerbrew indie scan` looks two levels deep (US-112)"),
    ("indie_repos", D::Str(""), P::Same, "the repos that are your bets, comma-separated folder names (empty: every repo under indie_roots)"),
    ("indie_red_first", D::Bool(false), P::Bool, "prefer an owned GitHub pull request with failing checks over the next indie task"),
    ("indie_agent_time_command", D::Str(""), P::Same, "a command that prints JSON with `toolMs` for one repo; {project} is the bet and {days} the window (empty: hours come from the day's sessions)"),
    ("indie_session_model", D::Str("opus"), P::Delegated, "the model each /work indie bet session starts on: an alias from session_models in config/models.yaml (opus, sonnet, haiku, fable)"),
    ("indie_session_effort", D::Str("low"), P::Choice(&["low", "medium", "high", "xhigh", "max"]), "the reasoning effort each /work indie bet session starts with: low, medium, high, xhigh, or max"),
    ("growth_share_max", D::Int(50), P::Int(10, 100), "the highest share of AI engineering work, in percent, a `grow` goal's target climbs to (US-133)"),
    ("work_claim_minutes", D::Int(30), P::Int(1, 480), "minutes a project session's claim on a shared thread or draft lasts after it was last taken (`work claim take`, issue #274)"),
    ("agent_keep_days", D::Int(7), P::Int(1, 90), "days Agent activity keeps each background agent's events (`work agent event`, issue #272)"),
    ("outlook_client_id", D::Str(""), P::Text, "the app registration (client ID) `careerbrew connect outlook` signs in with: your company's approved app; empty: a company plugin's connector_defaults.outlook.client_id"),
    ("outlook_tenant", D::Str(""), P::Text, "the Microsoft tenant for Outlook sign-in (a tenant ID or domain; empty: the plugin's, else organizations)"),
    ("work_steps", D::Strs(&[]), P::Delegated, "your own `/work` steps before plugin steps: comma-separated names or a JSON list of names and mappings (docs/plugins.md)"),
    ("work_step_timeout", D::Int(30), P::Int(1, 1440), "minutes a `/work` step may run; `careerbrew day check` then retries it once, and marks it failed after the second timeout (a plugin step's `timeout:` overrides it)"),
    ("work_slow_percent", D::Int(200), P::Int(110, 1000), "a finished `/work` step that took more than this percent of its median (its done runs on earlier days) is flagged slow on the day's page (issue #263)"),
    ("work_checkouts", D::Strs(&["careerbrew"]), P::Delegated, "checkouts `careerbrew day start` fast-forwards before the first `/work` step, besides each plugin's folder and each step's source: careerbrew (its own checkout) and full paths, comma-separated"),
    ("day_branch_return", D::Bool(false), P::Bool, "`careerbrew day start` brings a clean and fully pushed branch of its checkouts back to the default branch; a branch with unsaved or unpushed work stays and is named"),
    ("day_recommended_items", D::Strs(&[]), P::List, "programs you want on this computer, comma-separated `program=install command`; `careerbrew day start` names each missing one with its command, and installs nothing while `day_install_recommended` is off"),
    ("day_install_recommended", D::Bool(false), P::Bool, "`careerbrew day start` runs the install command of each missing `day_recommended_items` program, one after the other, each within `work_gate_seconds` (unset: 120) and at most once a day"),
    ("work_signin_probe", D::Str(""), P::Delegated, "a command `careerbrew day start` runs to check the shared browser is signed in (exit 0: signed in); when it fails, the day gets one sign-in question and the sign-in steps run last (empty: no probe)"),
    ("standup_me", D::Strs(&[]), P::List, "names, handles, or emails that mean you in a standup row's owner (owner `me` always does); your rows show when they have an update since the last standup"),
    ("operator_sends_drafts", D::Bool(false), P::Bool, "refuse send-only questions and show saved replies in Drafts waiting for you"),
    ("review_teams", D::Strs(&[]), P::List, "your review teams, as org/team-slug: `work review-ask waiting` leaves out requests for other teams (empty: every team)"),
    ("review_scope", D::Strs(&[]), P::List, "path globs of the code your team reviews: `work review-ask waiting` leaves out a pull request that changes none of them (empty: every path)"),
    ("review_all_prs", D::Strs(&[]), P::List, "repositories (owner/name) where every open pull request waits for your review"),
    ("review_skip_unless_asked", D::Strs(&[]), P::List, "repositories (owner/name) that `work review-ask waiting` leaves out unless a review request names you"),
    ("live_review_queue", D::Bool(false), P::Bool, "the live cycle reads the `work review-ask waiting` list, skips drafts and other teams' requests, and keeps one review session a day instead of one for each ask (off: one session for each ask)"),
    ("jobs_scan_daily", D::Bool(false), P::Bool, "the day watcher runs career-ops's job scan once a day and keeps its counts (needs `careerbrew ops install`); `careerbrew ops status` shows the last run (opt-in)"),
    ("daily_lesson", D::Bool(false), P::Bool, "opt in to one short lesson on Today, in `careerbrew teach next --daily` and as a reminder. Set false to stop the growth lesson at /work"),
    (
        "one_to_one_predict",
        D::Bool(false),
        P::Bool,
        "predict the manager's review before a one-to-one and keep each miss (private data only)",
    ),
    (
        "one_to_one_week_page",
        D::Bool(false),
        P::Bool,
        "put the last sent update on the week page and correct a draft that claims more",
    ),
    (
        "one_to_one_prep",
        D::Bool(false),
        P::Bool,
        "write a one-screen page for the next one-to-one (private data only)",
    ),
];

/// The actions whose `time_baseline_<action>` keys follow `DEFAULTS`.
const BASELINE_ACTIONS: &[&str] = &[
    "pm_update",
    "standup",
    "day_log",
    "day_plan",
    "evidence",
    "promo_doc",
    "job_scan",
    "inbox",
];

/// The first code point of each run of ten Unicode decimal digits (category
/// Nd, Unicode 15.0.0, the version of the oracle's Python 3.12).
const DIGIT_ZEROS: &[u32] = &[
    0x30, 0x660, 0x6f0, 0x7c0, 0x966, 0x9e6, 0xa66, 0xae6, 0xb66, 0xbe6, 0xc66, 0xce6, 0xd66,
    0xde6, 0xe50, 0xed0, 0xf20, 0x1040, 0x1090, 0x17e0, 0x1810, 0x1946, 0x19d0, 0x1a80, 0x1a90,
    0x1b50, 0x1bb0, 0x1c40, 0x1c50, 0xa620, 0xa8d0, 0xa900, 0xa9d0, 0xa9f0, 0xaa50, 0xabf0, 0xff10,
    0x104a0, 0x10d30, 0x11066, 0x110f0, 0x11136, 0x111d0, 0x112f0, 0x11450, 0x114d0, 0x11650,
    0x116c0, 0x11730, 0x118e0, 0x11950, 0x11c50, 0x11d50, 0x11da0, 0x11f50, 0x16a60, 0x16ac0,
    0x16b50, 0x1d7ce, 0x1d7d8, 0x1d7e2, 0x1d7ec, 0x1d7f6, 0x1e140, 0x1e2f0, 0x1e4f0, 0x1e950,
    0x1fbf0,
];

/// Python's `\d`: the digit's value when `c` is a Unicode decimal digit.
fn digit(c: char) -> Option<u32> {
    let code = c as u32;
    DIGIT_ZEROS
        .iter()
        .find(|zero| (**zero..**zero + 10).contains(&code))
        .map(|zero| code - zero)
}

/// Python's `str.isspace()`, which `\s` and `strip()` use.
fn space(c: char) -> bool {
    c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c)
}

fn strip(v: &str) -> &str {
    v.trim_matches(space)
}

/// The runs of code points that Python's `str.isprintable()` rejects
/// (Unicode 15.0.0, the version of the oracle's Python 3.12): categories Cc,
/// Cf, Cs, Co, Cn, Zl, Zp, and Zs other than U+0020.
const NOT_PRINTABLE: &[(u32, u32)] = &[
    (0x0, 0x1f),
    (0x7f, 0xa0),
    (0xad, 0xad),
    (0x378, 0x379),
    (0x380, 0x383),
    (0x38b, 0x38b),
    (0x38d, 0x38d),
    (0x3a2, 0x3a2),
    (0x530, 0x530),
    (0x557, 0x558),
    (0x58b, 0x58c),
    (0x590, 0x590),
    (0x5c8, 0x5cf),
    (0x5eb, 0x5ee),
    (0x5f5, 0x605),
    (0x61c, 0x61c),
    (0x6dd, 0x6dd),
    (0x70e, 0x70f),
    (0x74b, 0x74c),
    (0x7b2, 0x7bf),
    (0x7fb, 0x7fc),
    (0x82e, 0x82f),
    (0x83f, 0x83f),
    (0x85c, 0x85d),
    (0x85f, 0x85f),
    (0x86b, 0x86f),
    (0x88f, 0x897),
    (0x8e2, 0x8e2),
    (0x984, 0x984),
    (0x98d, 0x98e),
    (0x991, 0x992),
    (0x9a9, 0x9a9),
    (0x9b1, 0x9b1),
    (0x9b3, 0x9b5),
    (0x9ba, 0x9bb),
    (0x9c5, 0x9c6),
    (0x9c9, 0x9ca),
    (0x9cf, 0x9d6),
    (0x9d8, 0x9db),
    (0x9de, 0x9de),
    (0x9e4, 0x9e5),
    (0x9ff, 0xa00),
    (0xa04, 0xa04),
    (0xa0b, 0xa0e),
    (0xa11, 0xa12),
    (0xa29, 0xa29),
    (0xa31, 0xa31),
    (0xa34, 0xa34),
    (0xa37, 0xa37),
    (0xa3a, 0xa3b),
    (0xa3d, 0xa3d),
    (0xa43, 0xa46),
    (0xa49, 0xa4a),
    (0xa4e, 0xa50),
    (0xa52, 0xa58),
    (0xa5d, 0xa5d),
    (0xa5f, 0xa65),
    (0xa77, 0xa80),
    (0xa84, 0xa84),
    (0xa8e, 0xa8e),
    (0xa92, 0xa92),
    (0xaa9, 0xaa9),
    (0xab1, 0xab1),
    (0xab4, 0xab4),
    (0xaba, 0xabb),
    (0xac6, 0xac6),
    (0xaca, 0xaca),
    (0xace, 0xacf),
    (0xad1, 0xadf),
    (0xae4, 0xae5),
    (0xaf2, 0xaf8),
    (0xb00, 0xb00),
    (0xb04, 0xb04),
    (0xb0d, 0xb0e),
    (0xb11, 0xb12),
    (0xb29, 0xb29),
    (0xb31, 0xb31),
    (0xb34, 0xb34),
    (0xb3a, 0xb3b),
    (0xb45, 0xb46),
    (0xb49, 0xb4a),
    (0xb4e, 0xb54),
    (0xb58, 0xb5b),
    (0xb5e, 0xb5e),
    (0xb64, 0xb65),
    (0xb78, 0xb81),
    (0xb84, 0xb84),
    (0xb8b, 0xb8d),
    (0xb91, 0xb91),
    (0xb96, 0xb98),
    (0xb9b, 0xb9b),
    (0xb9d, 0xb9d),
    (0xba0, 0xba2),
    (0xba5, 0xba7),
    (0xbab, 0xbad),
    (0xbba, 0xbbd),
    (0xbc3, 0xbc5),
    (0xbc9, 0xbc9),
    (0xbce, 0xbcf),
    (0xbd1, 0xbd6),
    (0xbd8, 0xbe5),
    (0xbfb, 0xbff),
    (0xc0d, 0xc0d),
    (0xc11, 0xc11),
    (0xc29, 0xc29),
    (0xc3a, 0xc3b),
    (0xc45, 0xc45),
    (0xc49, 0xc49),
    (0xc4e, 0xc54),
    (0xc57, 0xc57),
    (0xc5b, 0xc5c),
    (0xc5e, 0xc5f),
    (0xc64, 0xc65),
    (0xc70, 0xc76),
    (0xc8d, 0xc8d),
    (0xc91, 0xc91),
    (0xca9, 0xca9),
    (0xcb4, 0xcb4),
    (0xcba, 0xcbb),
    (0xcc5, 0xcc5),
    (0xcc9, 0xcc9),
    (0xcce, 0xcd4),
    (0xcd7, 0xcdc),
    (0xcdf, 0xcdf),
    (0xce4, 0xce5),
    (0xcf0, 0xcf0),
    (0xcf4, 0xcff),
    (0xd0d, 0xd0d),
    (0xd11, 0xd11),
    (0xd45, 0xd45),
    (0xd49, 0xd49),
    (0xd50, 0xd53),
    (0xd64, 0xd65),
    (0xd80, 0xd80),
    (0xd84, 0xd84),
    (0xd97, 0xd99),
    (0xdb2, 0xdb2),
    (0xdbc, 0xdbc),
    (0xdbe, 0xdbf),
    (0xdc7, 0xdc9),
    (0xdcb, 0xdce),
    (0xdd5, 0xdd5),
    (0xdd7, 0xdd7),
    (0xde0, 0xde5),
    (0xdf0, 0xdf1),
    (0xdf5, 0xe00),
    (0xe3b, 0xe3e),
    (0xe5c, 0xe80),
    (0xe83, 0xe83),
    (0xe85, 0xe85),
    (0xe8b, 0xe8b),
    (0xea4, 0xea4),
    (0xea6, 0xea6),
    (0xebe, 0xebf),
    (0xec5, 0xec5),
    (0xec7, 0xec7),
    (0xecf, 0xecf),
    (0xeda, 0xedb),
    (0xee0, 0xeff),
    (0xf48, 0xf48),
    (0xf6d, 0xf70),
    (0xf98, 0xf98),
    (0xfbd, 0xfbd),
    (0xfcd, 0xfcd),
    (0xfdb, 0xfff),
    (0x10c6, 0x10c6),
    (0x10c8, 0x10cc),
    (0x10ce, 0x10cf),
    (0x1249, 0x1249),
    (0x124e, 0x124f),
    (0x1257, 0x1257),
    (0x1259, 0x1259),
    (0x125e, 0x125f),
    (0x1289, 0x1289),
    (0x128e, 0x128f),
    (0x12b1, 0x12b1),
    (0x12b6, 0x12b7),
    (0x12bf, 0x12bf),
    (0x12c1, 0x12c1),
    (0x12c6, 0x12c7),
    (0x12d7, 0x12d7),
    (0x1311, 0x1311),
    (0x1316, 0x1317),
    (0x135b, 0x135c),
    (0x137d, 0x137f),
    (0x139a, 0x139f),
    (0x13f6, 0x13f7),
    (0x13fe, 0x13ff),
    (0x1680, 0x1680),
    (0x169d, 0x169f),
    (0x16f9, 0x16ff),
    (0x1716, 0x171e),
    (0x1737, 0x173f),
    (0x1754, 0x175f),
    (0x176d, 0x176d),
    (0x1771, 0x1771),
    (0x1774, 0x177f),
    (0x17de, 0x17df),
    (0x17ea, 0x17ef),
    (0x17fa, 0x17ff),
    (0x180e, 0x180e),
    (0x181a, 0x181f),
    (0x1879, 0x187f),
    (0x18ab, 0x18af),
    (0x18f6, 0x18ff),
    (0x191f, 0x191f),
    (0x192c, 0x192f),
    (0x193c, 0x193f),
    (0x1941, 0x1943),
    (0x196e, 0x196f),
    (0x1975, 0x197f),
    (0x19ac, 0x19af),
    (0x19ca, 0x19cf),
    (0x19db, 0x19dd),
    (0x1a1c, 0x1a1d),
    (0x1a5f, 0x1a5f),
    (0x1a7d, 0x1a7e),
    (0x1a8a, 0x1a8f),
    (0x1a9a, 0x1a9f),
    (0x1aae, 0x1aaf),
    (0x1acf, 0x1aff),
    (0x1b4d, 0x1b4f),
    (0x1b7f, 0x1b7f),
    (0x1bf4, 0x1bfb),
    (0x1c38, 0x1c3a),
    (0x1c4a, 0x1c4c),
    (0x1c89, 0x1c8f),
    (0x1cbb, 0x1cbc),
    (0x1cc8, 0x1ccf),
    (0x1cfb, 0x1cff),
    (0x1f16, 0x1f17),
    (0x1f1e, 0x1f1f),
    (0x1f46, 0x1f47),
    (0x1f4e, 0x1f4f),
    (0x1f58, 0x1f58),
    (0x1f5a, 0x1f5a),
    (0x1f5c, 0x1f5c),
    (0x1f5e, 0x1f5e),
    (0x1f7e, 0x1f7f),
    (0x1fb5, 0x1fb5),
    (0x1fc5, 0x1fc5),
    (0x1fd4, 0x1fd5),
    (0x1fdc, 0x1fdc),
    (0x1ff0, 0x1ff1),
    (0x1ff5, 0x1ff5),
    (0x1fff, 0x200f),
    (0x2028, 0x202f),
    (0x205f, 0x206f),
    (0x2072, 0x2073),
    (0x208f, 0x208f),
    (0x209d, 0x209f),
    (0x20c1, 0x20cf),
    (0x20f1, 0x20ff),
    (0x218c, 0x218f),
    (0x2427, 0x243f),
    (0x244b, 0x245f),
    (0x2b74, 0x2b75),
    (0x2b96, 0x2b96),
    (0x2cf4, 0x2cf8),
    (0x2d26, 0x2d26),
    (0x2d28, 0x2d2c),
    (0x2d2e, 0x2d2f),
    (0x2d68, 0x2d6e),
    (0x2d71, 0x2d7e),
    (0x2d97, 0x2d9f),
    (0x2da7, 0x2da7),
    (0x2daf, 0x2daf),
    (0x2db7, 0x2db7),
    (0x2dbf, 0x2dbf),
    (0x2dc7, 0x2dc7),
    (0x2dcf, 0x2dcf),
    (0x2dd7, 0x2dd7),
    (0x2ddf, 0x2ddf),
    (0x2e5e, 0x2e7f),
    (0x2e9a, 0x2e9a),
    (0x2ef4, 0x2eff),
    (0x2fd6, 0x2fef),
    (0x2ffc, 0x3000),
    (0x3040, 0x3040),
    (0x3097, 0x3098),
    (0x3100, 0x3104),
    (0x3130, 0x3130),
    (0x318f, 0x318f),
    (0x31e4, 0x31ef),
    (0x321f, 0x321f),
    (0xa48d, 0xa48f),
    (0xa4c7, 0xa4cf),
    (0xa62c, 0xa63f),
    (0xa6f8, 0xa6ff),
    (0xa7cb, 0xa7cf),
    (0xa7d2, 0xa7d2),
    (0xa7d4, 0xa7d4),
    (0xa7da, 0xa7f1),
    (0xa82d, 0xa82f),
    (0xa83a, 0xa83f),
    (0xa878, 0xa87f),
    (0xa8c6, 0xa8cd),
    (0xa8da, 0xa8df),
    (0xa954, 0xa95e),
    (0xa97d, 0xa97f),
    (0xa9ce, 0xa9ce),
    (0xa9da, 0xa9dd),
    (0xa9ff, 0xa9ff),
    (0xaa37, 0xaa3f),
    (0xaa4e, 0xaa4f),
    (0xaa5a, 0xaa5b),
    (0xaac3, 0xaada),
    (0xaaf7, 0xab00),
    (0xab07, 0xab08),
    (0xab0f, 0xab10),
    (0xab17, 0xab1f),
    (0xab27, 0xab27),
    (0xab2f, 0xab2f),
    (0xab6c, 0xab6f),
    (0xabee, 0xabef),
    (0xabfa, 0xabff),
    (0xd7a4, 0xd7af),
    (0xd7c7, 0xd7ca),
    (0xd7fc, 0xf8ff),
    (0xfa6e, 0xfa6f),
    (0xfada, 0xfaff),
    (0xfb07, 0xfb12),
    (0xfb18, 0xfb1c),
    (0xfb37, 0xfb37),
    (0xfb3d, 0xfb3d),
    (0xfb3f, 0xfb3f),
    (0xfb42, 0xfb42),
    (0xfb45, 0xfb45),
    (0xfbc3, 0xfbd2),
    (0xfd90, 0xfd91),
    (0xfdc8, 0xfdce),
    (0xfdd0, 0xfdef),
    (0xfe1a, 0xfe1f),
    (0xfe53, 0xfe53),
    (0xfe67, 0xfe67),
    (0xfe6c, 0xfe6f),
    (0xfe75, 0xfe75),
    (0xfefd, 0xff00),
    (0xffbf, 0xffc1),
    (0xffc8, 0xffc9),
    (0xffd0, 0xffd1),
    (0xffd8, 0xffd9),
    (0xffdd, 0xffdf),
    (0xffe7, 0xffe7),
    (0xffef, 0xfffb),
    (0xfffe, 0xffff),
    (0x1000c, 0x1000c),
    (0x10027, 0x10027),
    (0x1003b, 0x1003b),
    (0x1003e, 0x1003e),
    (0x1004e, 0x1004f),
    (0x1005e, 0x1007f),
    (0x100fb, 0x100ff),
    (0x10103, 0x10106),
    (0x10134, 0x10136),
    (0x1018f, 0x1018f),
    (0x1019d, 0x1019f),
    (0x101a1, 0x101cf),
    (0x101fe, 0x1027f),
    (0x1029d, 0x1029f),
    (0x102d1, 0x102df),
    (0x102fc, 0x102ff),
    (0x10324, 0x1032c),
    (0x1034b, 0x1034f),
    (0x1037b, 0x1037f),
    (0x1039e, 0x1039e),
    (0x103c4, 0x103c7),
    (0x103d6, 0x103ff),
    (0x1049e, 0x1049f),
    (0x104aa, 0x104af),
    (0x104d4, 0x104d7),
    (0x104fc, 0x104ff),
    (0x10528, 0x1052f),
    (0x10564, 0x1056e),
    (0x1057b, 0x1057b),
    (0x1058b, 0x1058b),
    (0x10593, 0x10593),
    (0x10596, 0x10596),
    (0x105a2, 0x105a2),
    (0x105b2, 0x105b2),
    (0x105ba, 0x105ba),
    (0x105bd, 0x105ff),
    (0x10737, 0x1073f),
    (0x10756, 0x1075f),
    (0x10768, 0x1077f),
    (0x10786, 0x10786),
    (0x107b1, 0x107b1),
    (0x107bb, 0x107ff),
    (0x10806, 0x10807),
    (0x10809, 0x10809),
    (0x10836, 0x10836),
    (0x10839, 0x1083b),
    (0x1083d, 0x1083e),
    (0x10856, 0x10856),
    (0x1089f, 0x108a6),
    (0x108b0, 0x108df),
    (0x108f3, 0x108f3),
    (0x108f6, 0x108fa),
    (0x1091c, 0x1091e),
    (0x1093a, 0x1093e),
    (0x10940, 0x1097f),
    (0x109b8, 0x109bb),
    (0x109d0, 0x109d1),
    (0x10a04, 0x10a04),
    (0x10a07, 0x10a0b),
    (0x10a14, 0x10a14),
    (0x10a18, 0x10a18),
    (0x10a36, 0x10a37),
    (0x10a3b, 0x10a3e),
    (0x10a49, 0x10a4f),
    (0x10a59, 0x10a5f),
    (0x10aa0, 0x10abf),
    (0x10ae7, 0x10aea),
    (0x10af7, 0x10aff),
    (0x10b36, 0x10b38),
    (0x10b56, 0x10b57),
    (0x10b73, 0x10b77),
    (0x10b92, 0x10b98),
    (0x10b9d, 0x10ba8),
    (0x10bb0, 0x10bff),
    (0x10c49, 0x10c7f),
    (0x10cb3, 0x10cbf),
    (0x10cf3, 0x10cf9),
    (0x10d28, 0x10d2f),
    (0x10d3a, 0x10e5f),
    (0x10e7f, 0x10e7f),
    (0x10eaa, 0x10eaa),
    (0x10eae, 0x10eaf),
    (0x10eb2, 0x10efc),
    (0x10f28, 0x10f2f),
    (0x10f5a, 0x10f6f),
    (0x10f8a, 0x10faf),
    (0x10fcc, 0x10fdf),
    (0x10ff7, 0x10fff),
    (0x1104e, 0x11051),
    (0x11076, 0x1107e),
    (0x110bd, 0x110bd),
    (0x110c3, 0x110cf),
    (0x110e9, 0x110ef),
    (0x110fa, 0x110ff),
    (0x11135, 0x11135),
    (0x11148, 0x1114f),
    (0x11177, 0x1117f),
    (0x111e0, 0x111e0),
    (0x111f5, 0x111ff),
    (0x11212, 0x11212),
    (0x11242, 0x1127f),
    (0x11287, 0x11287),
    (0x11289, 0x11289),
    (0x1128e, 0x1128e),
    (0x1129e, 0x1129e),
    (0x112aa, 0x112af),
    (0x112eb, 0x112ef),
    (0x112fa, 0x112ff),
    (0x11304, 0x11304),
    (0x1130d, 0x1130e),
    (0x11311, 0x11312),
    (0x11329, 0x11329),
    (0x11331, 0x11331),
    (0x11334, 0x11334),
    (0x1133a, 0x1133a),
    (0x11345, 0x11346),
    (0x11349, 0x1134a),
    (0x1134e, 0x1134f),
    (0x11351, 0x11356),
    (0x11358, 0x1135c),
    (0x11364, 0x11365),
    (0x1136d, 0x1136f),
    (0x11375, 0x113ff),
    (0x1145c, 0x1145c),
    (0x11462, 0x1147f),
    (0x114c8, 0x114cf),
    (0x114da, 0x1157f),
    (0x115b6, 0x115b7),
    (0x115de, 0x115ff),
    (0x11645, 0x1164f),
    (0x1165a, 0x1165f),
    (0x1166d, 0x1167f),
    (0x116ba, 0x116bf),
    (0x116ca, 0x116ff),
    (0x1171b, 0x1171c),
    (0x1172c, 0x1172f),
    (0x11747, 0x117ff),
    (0x1183c, 0x1189f),
    (0x118f3, 0x118fe),
    (0x11907, 0x11908),
    (0x1190a, 0x1190b),
    (0x11914, 0x11914),
    (0x11917, 0x11917),
    (0x11936, 0x11936),
    (0x11939, 0x1193a),
    (0x11947, 0x1194f),
    (0x1195a, 0x1199f),
    (0x119a8, 0x119a9),
    (0x119d8, 0x119d9),
    (0x119e5, 0x119ff),
    (0x11a48, 0x11a4f),
    (0x11aa3, 0x11aaf),
    (0x11af9, 0x11aff),
    (0x11b0a, 0x11bff),
    (0x11c09, 0x11c09),
    (0x11c37, 0x11c37),
    (0x11c46, 0x11c4f),
    (0x11c6d, 0x11c6f),
    (0x11c90, 0x11c91),
    (0x11ca8, 0x11ca8),
    (0x11cb7, 0x11cff),
    (0x11d07, 0x11d07),
    (0x11d0a, 0x11d0a),
    (0x11d37, 0x11d39),
    (0x11d3b, 0x11d3b),
    (0x11d3e, 0x11d3e),
    (0x11d48, 0x11d4f),
    (0x11d5a, 0x11d5f),
    (0x11d66, 0x11d66),
    (0x11d69, 0x11d69),
    (0x11d8f, 0x11d8f),
    (0x11d92, 0x11d92),
    (0x11d99, 0x11d9f),
    (0x11daa, 0x11edf),
    (0x11ef9, 0x11eff),
    (0x11f11, 0x11f11),
    (0x11f3b, 0x11f3d),
    (0x11f5a, 0x11faf),
    (0x11fb1, 0x11fbf),
    (0x11ff2, 0x11ffe),
    (0x1239a, 0x123ff),
    (0x1246f, 0x1246f),
    (0x12475, 0x1247f),
    (0x12544, 0x12f8f),
    (0x12ff3, 0x12fff),
    (0x13430, 0x1343f),
    (0x13456, 0x143ff),
    (0x14647, 0x167ff),
    (0x16a39, 0x16a3f),
    (0x16a5f, 0x16a5f),
    (0x16a6a, 0x16a6d),
    (0x16abf, 0x16abf),
    (0x16aca, 0x16acf),
    (0x16aee, 0x16aef),
    (0x16af6, 0x16aff),
    (0x16b46, 0x16b4f),
    (0x16b5a, 0x16b5a),
    (0x16b62, 0x16b62),
    (0x16b78, 0x16b7c),
    (0x16b90, 0x16e3f),
    (0x16e9b, 0x16eff),
    (0x16f4b, 0x16f4e),
    (0x16f88, 0x16f8e),
    (0x16fa0, 0x16fdf),
    (0x16fe5, 0x16fef),
    (0x16ff2, 0x16fff),
    (0x187f8, 0x187ff),
    (0x18cd6, 0x18cff),
    (0x18d09, 0x1afef),
    (0x1aff4, 0x1aff4),
    (0x1affc, 0x1affc),
    (0x1afff, 0x1afff),
    (0x1b123, 0x1b131),
    (0x1b133, 0x1b14f),
    (0x1b153, 0x1b154),
    (0x1b156, 0x1b163),
    (0x1b168, 0x1b16f),
    (0x1b2fc, 0x1bbff),
    (0x1bc6b, 0x1bc6f),
    (0x1bc7d, 0x1bc7f),
    (0x1bc89, 0x1bc8f),
    (0x1bc9a, 0x1bc9b),
    (0x1bca0, 0x1ceff),
    (0x1cf2e, 0x1cf2f),
    (0x1cf47, 0x1cf4f),
    (0x1cfc4, 0x1cfff),
    (0x1d0f6, 0x1d0ff),
    (0x1d127, 0x1d128),
    (0x1d173, 0x1d17a),
    (0x1d1eb, 0x1d1ff),
    (0x1d246, 0x1d2bf),
    (0x1d2d4, 0x1d2df),
    (0x1d2f4, 0x1d2ff),
    (0x1d357, 0x1d35f),
    (0x1d379, 0x1d3ff),
    (0x1d455, 0x1d455),
    (0x1d49d, 0x1d49d),
    (0x1d4a0, 0x1d4a1),
    (0x1d4a3, 0x1d4a4),
    (0x1d4a7, 0x1d4a8),
    (0x1d4ad, 0x1d4ad),
    (0x1d4ba, 0x1d4ba),
    (0x1d4bc, 0x1d4bc),
    (0x1d4c4, 0x1d4c4),
    (0x1d506, 0x1d506),
    (0x1d50b, 0x1d50c),
    (0x1d515, 0x1d515),
    (0x1d51d, 0x1d51d),
    (0x1d53a, 0x1d53a),
    (0x1d53f, 0x1d53f),
    (0x1d545, 0x1d545),
    (0x1d547, 0x1d549),
    (0x1d551, 0x1d551),
    (0x1d6a6, 0x1d6a7),
    (0x1d7cc, 0x1d7cd),
    (0x1da8c, 0x1da9a),
    (0x1daa0, 0x1daa0),
    (0x1dab0, 0x1deff),
    (0x1df1f, 0x1df24),
    (0x1df2b, 0x1dfff),
    (0x1e007, 0x1e007),
    (0x1e019, 0x1e01a),
    (0x1e022, 0x1e022),
    (0x1e025, 0x1e025),
    (0x1e02b, 0x1e02f),
    (0x1e06e, 0x1e08e),
    (0x1e090, 0x1e0ff),
    (0x1e12d, 0x1e12f),
    (0x1e13e, 0x1e13f),
    (0x1e14a, 0x1e14d),
    (0x1e150, 0x1e28f),
    (0x1e2af, 0x1e2bf),
    (0x1e2fa, 0x1e2fe),
    (0x1e300, 0x1e4cf),
    (0x1e4fa, 0x1e7df),
    (0x1e7e7, 0x1e7e7),
    (0x1e7ec, 0x1e7ec),
    (0x1e7ef, 0x1e7ef),
    (0x1e7ff, 0x1e7ff),
    (0x1e8c5, 0x1e8c6),
    (0x1e8d7, 0x1e8ff),
    (0x1e94c, 0x1e94f),
    (0x1e95a, 0x1e95d),
    (0x1e960, 0x1ec70),
    (0x1ecb5, 0x1ed00),
    (0x1ed3e, 0x1edff),
    (0x1ee04, 0x1ee04),
    (0x1ee20, 0x1ee20),
    (0x1ee23, 0x1ee23),
    (0x1ee25, 0x1ee26),
    (0x1ee28, 0x1ee28),
    (0x1ee33, 0x1ee33),
    (0x1ee38, 0x1ee38),
    (0x1ee3a, 0x1ee3a),
    (0x1ee3c, 0x1ee41),
    (0x1ee43, 0x1ee46),
    (0x1ee48, 0x1ee48),
    (0x1ee4a, 0x1ee4a),
    (0x1ee4c, 0x1ee4c),
    (0x1ee50, 0x1ee50),
    (0x1ee53, 0x1ee53),
    (0x1ee55, 0x1ee56),
    (0x1ee58, 0x1ee58),
    (0x1ee5a, 0x1ee5a),
    (0x1ee5c, 0x1ee5c),
    (0x1ee5e, 0x1ee5e),
    (0x1ee60, 0x1ee60),
    (0x1ee63, 0x1ee63),
    (0x1ee65, 0x1ee66),
    (0x1ee6b, 0x1ee6b),
    (0x1ee73, 0x1ee73),
    (0x1ee78, 0x1ee78),
    (0x1ee7d, 0x1ee7d),
    (0x1ee7f, 0x1ee7f),
    (0x1ee8a, 0x1ee8a),
    (0x1ee9c, 0x1eea0),
    (0x1eea4, 0x1eea4),
    (0x1eeaa, 0x1eeaa),
    (0x1eebc, 0x1eeef),
    (0x1eef2, 0x1efff),
    (0x1f02c, 0x1f02f),
    (0x1f094, 0x1f09f),
    (0x1f0af, 0x1f0b0),
    (0x1f0c0, 0x1f0c0),
    (0x1f0d0, 0x1f0d0),
    (0x1f0f6, 0x1f0ff),
    (0x1f1ae, 0x1f1e5),
    (0x1f203, 0x1f20f),
    (0x1f23c, 0x1f23f),
    (0x1f249, 0x1f24f),
    (0x1f252, 0x1f25f),
    (0x1f266, 0x1f2ff),
    (0x1f6d8, 0x1f6db),
    (0x1f6ed, 0x1f6ef),
    (0x1f6fd, 0x1f6ff),
    (0x1f777, 0x1f77a),
    (0x1f7da, 0x1f7df),
    (0x1f7ec, 0x1f7ef),
    (0x1f7f1, 0x1f7ff),
    (0x1f80c, 0x1f80f),
    (0x1f848, 0x1f84f),
    (0x1f85a, 0x1f85f),
    (0x1f888, 0x1f88f),
    (0x1f8ae, 0x1f8af),
    (0x1f8b2, 0x1f8ff),
    (0x1fa54, 0x1fa5f),
    (0x1fa6e, 0x1fa6f),
    (0x1fa7d, 0x1fa7f),
    (0x1fa89, 0x1fa8f),
    (0x1fabe, 0x1fabe),
    (0x1fac6, 0x1facd),
    (0x1fadc, 0x1fadf),
    (0x1fae9, 0x1faef),
    (0x1faf9, 0x1faff),
    (0x1fb93, 0x1fb93),
    (0x1fbcb, 0x1fbef),
    (0x1fbfa, 0x1ffff),
    (0x2a6e0, 0x2a6ff),
    (0x2b73a, 0x2b73f),
    (0x2b81e, 0x2b81f),
    (0x2cea2, 0x2ceaf),
    (0x2ebe1, 0x2f7ff),
    (0x2fa1e, 0x2ffff),
    (0x3134b, 0x3134f),
    (0x323b0, 0xe00ff),
    (0xe01f0, 0x10ffff),
];

/// Python's `repr()` of a string.
fn repr(v: &str) -> String {
    let quote = if v.contains('\'') && !v.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut out = String::from(quote);
    for c in v.chars() {
        let code = c as u32;
        match c {
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            _ if c == quote => {
                out.push('\\');
                out.push(c);
            }
            _ if NOT_PRINTABLE
                .binary_search_by(|(lo, hi)| {
                    if *hi < code {
                        std::cmp::Ordering::Less
                    } else if *lo > code {
                        std::cmp::Ordering::Greater
                    } else {
                        std::cmp::Ordering::Equal
                    }
                })
                .is_ok() =>
            {
                if code <= 0xff {
                    out.push_str(&format!("\\x{code:02x}"))
                } else if code <= 0xffff {
                    out.push_str(&format!("\\u{code:04x}"))
                } else {
                    out.push_str(&format!("\\U{code:08x}"))
                }
            }
            _ => out.push(c),
        }
    }
    out.push(quote);
    out
}

/// Python's `int(v)` in base 10: surrounding whitespace, one sign, Unicode
/// digits and single underscores between digits. `Ok(None)` is a valid
/// number too large for `i128`.
fn int(v: &str) -> Result<Option<i128>, String> {
    let bad = || format!("invalid literal for int() with base 10: {}", repr(v));
    // `int` maps Unicode spaces to ASCII and strips those; unlike
    // `str.strip()`, it keeps U+001C to U+001F.
    let text = v.trim_matches(char::is_whitespace);
    let (negative, body) = match text.chars().next() {
        Some('-') => (true, &text[1..]),
        Some('+') => (false, &text[1..]),
        _ => (false, text),
    };
    let mut value: Option<i128> = Some(0);
    let mut last_digit = false;
    for c in body.chars() {
        if c == '_' {
            if !last_digit {
                return Err(bad());
            }
            last_digit = false;
            continue;
        }
        let d = digit(c).ok_or_else(bad)?;
        value = value
            .and_then(|n| n.checked_mul(10))
            .and_then(|n| n.checked_add(i128::from(d)));
        last_digit = true;
    }
    if !last_digit {
        return Err(bad());
    }
    Ok(value.map(|n| if negative { -n } else { n }))
}

/// `([01]\d|2[0-3]):[0-5]\d` on exactly five code points.
fn hhmm(c: &[char]) -> bool {
    c.len() == 5
        && match c[0] {
            '0' | '1' => digit(c[1]).is_some(),
            '2' => ('0'..='3').contains(&c[1]),
            _ => false,
        }
        && c[2] == ':'
        && ('0'..='5').contains(&c[3])
        && digit(c[4]).is_some()
}

fn s(v: &str) -> Value {
    json!({"t": "str", "v": v})
}

fn i(v: i128) -> Value {
    json!({"t": "int", "v": v.to_string()})
}

fn list(items: Vec<Value>) -> Value {
    json!({"t": "list", "v": items})
}

fn int_range(v: &str, lo: i128, hi: i128) -> Result<Value, String> {
    match int(v)? {
        Some(n) if (lo..=hi).contains(&n) => Ok(i(n)),
        _ => Err(format!("use a whole number from {lo} to {hi}")),
    }
}

fn days(v: &str) -> Result<Value, String> {
    let mut found = Vec::new();
    for x in v.replace(' ', "").split(',').filter(|x| !x.is_empty()) {
        found.push(int(x)?);
    }
    let bad = "use weekday numbers 0-6 (Monday=0), comma-separated, for example 0,1,2,3,4";
    let mut days = Vec::new();
    for d in found {
        match d {
            Some(n) if (0..=6).contains(&n) => days.push(n),
            _ => return Err(bad.into()),
        }
    }
    days.sort_unstable();
    days.dedup();
    if days.is_empty() {
        return Err(bad.into());
    }
    Ok(list(days.into_iter().map(i).collect()))
}

fn split_list(v: &str) -> Vec<&str> {
    v.split(',').map(strip).filter(|x| !x.is_empty()).collect()
}

fn email(v: &str) -> Result<Value, String> {
    let ok = || {
        let (local, domain) = v.split_once('@')?;
        let plain = |c: char| c != '@' && !space(c);
        let domain: Vec<char> = domain.chars().collect();
        let dot = (1..domain.len().saturating_sub(1)).any(|at| domain[at] == '.');
        Some(
            !local.is_empty()
                && local.chars().all(plain)
                && domain.iter().all(|c| plain(*c))
                && dot,
        )
    };
    if !v.is_empty() && ok() != Some(true) {
        return Err("use an email address, or empty".into());
    }
    Ok(s(v))
}

fn text(v: &str) -> Result<Value, String> {
    if v.is_empty() || v.chars().count() > 120 || v.contains('\n') {
        return Err("use one line of at most 120 characters".into());
    }
    Ok(s(v))
}

/// `[first][rest]{0,max}` over ASCII classes.
fn name_like(v: &str, max: usize, rest: impl Fn(char) -> bool) -> bool {
    let mut chars = v.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        && v.chars().count() <= max + 1
        && chars.all(rest)
}

fn priority(v: &str) -> Result<Value, String> {
    let mut out: Vec<String> = Vec::new();
    for raw in v.split(',').map(strip) {
        if raw.is_empty() {
            continue;
        }
        let (name, eq, pats) = match raw.split_once('=') {
            Some((name, pats)) => (strip(name), true, strip(pats)),
            None => (strip(raw), false, ""),
        };
        let globs: Vec<&str> = pats
            .split('|')
            .map(strip)
            .filter(|g| !g.is_empty())
            .collect();
        if !name_like(name, 39, |c| {
            c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'
        }) {
            return Err(format!("project {}: use lowercase letters, digits, and dashes (max 40), for example tools=*/repo-a|*/repo-b", repr(name)));
        }
        if out
            .iter()
            .any(|x| x.split_once('=').map_or(x.as_str(), |(n, _)| n) == name)
        {
            return Err(format!(
                "project {name} is listed twice; each project has one rank"
            ));
        }
        if eq && globs.is_empty() {
            return Err(format!(
                "project {name}: no pattern after '=' (fix: {name}=PROJ-* or just {name})"
            ));
        }
        if globs
            .iter()
            .any(|g| g.chars().any(|c| space(c) || c == '=') || g.chars().count() > 80)
        {
            return Err(format!(
                "project {name}: a pattern has no spaces or '=' and at most 80 characters"
            ));
        }
        out.push(if globs.is_empty() {
            name.to_owned()
        } else {
            format!("{name}={}", globs.join("|"))
        });
    }
    if out.len() > 20 {
        return Err("at most 20 projects".into());
    }
    Ok(list(out.iter().map(|x| s(x)).collect()))
}

fn quiet(v: &str) -> Result<Value, String> {
    let v = strip(v);
    if ["", "none", "off"].contains(&v.to_lowercase().as_str()) {
        return Ok(s(""));
    }
    let c: Vec<char> = v.chars().collect();
    if !(c.len() == 11 && hhmm(&c[..5]) && c[5] == '-' && hhmm(&c[6..])) {
        return Err("use HH:MM-HH:MM, for example 19:00-08:00 (or none for no quiet hours)".into());
    }
    if c[..5] == c[6..] {
        return Err("the start and the end are the same time; use two different times, or none for no quiet hours".into());
    }
    Ok(s(v))
}

fn artifact_url(v: &str) -> Result<Value, String> {
    let id = v
        .strip_prefix("https://claude.ai/code/artifact/")
        .or_else(|| v.strip_prefix("https://claude.ai/artifact/"));
    let ok = id.is_some_and(|id| {
        (8..=64).contains(&id.len()) && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
    });
    if !v.is_empty() && !ok {
        return Err("use a claude.ai artifact link, for example https://claude.ai/artifact/AbC123xyz, or empty".into());
    }
    Ok(s(v))
}

fn http_url(v: &str) -> Result<Value, String> {
    let rest = v
        .strip_prefix("https://")
        .or_else(|| v.strip_prefix("http://"));
    let ok = rest.is_some_and(|rest| {
        !rest.is_empty()
            && rest
                .chars()
                .all(|c| c.is_ascii_graphic() && !"\"'<>".contains(c))
    });
    if !v.is_empty() && !ok {
        return Err("use one http(s) link without spaces or quotes, for example https://example.com/pro-data, or empty".into());
    }
    Ok(s(v))
}

fn head40(v: &str) -> String {
    v.chars().take(40).collect()
}

fn tool_sources(v: &str) -> Result<Value, String> {
    let mut out = Vec::new();
    for raw in v.split(',').map(strip) {
        if raw.is_empty() {
            continue;
        }
        let (glob, src) = match raw.split_once('=') {
            Some((glob, src)) if !strip(glob).is_empty() && !strip(src).is_empty() => {
                (strip(glob), strip(src))
            }
            _ => {
                return Err(format!(
                    "{}: use glob=source, for example mcp__chat__*=chat",
                    repr(&head40(raw))
                ))
            }
        };
        if !name_like(src, 39, |c| {
            c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '-')
        }) {
            return Err(format!(
                "source {} must be a short lowercase name such as chat or tickets",
                repr(&head40(src))
            ));
        }
        out.push(s(&format!("{glob}={src}")));
    }
    Ok(list(out))
}

fn parse(parser: &P, v: &str) -> Result<Value, String> {
    match parser {
        P::Text => text(v),
        P::Hhmm => {
            let c: Vec<char> = v.chars().collect();
            if !hhmm(&c) {
                return Err("use HH:MM, for example 09:00".into());
            }
            Ok(s(v))
        }
        P::Int(lo, hi) => int_range(v, *lo, *hi),
        P::Days => days(v),
        P::List => Ok(list(split_list(v).into_iter().map(s).collect())),
        P::Bool => match v.to_lowercase().as_str() {
            "true" | "yes" | "on" | "1" => Ok(json!({"t": "bool", "v": true})),
            "false" | "no" | "off" | "0" => Ok(json!({"t": "bool", "v": false})),
            _ => Err("use true or false".into()),
        },
        P::Email => email(v),
        P::Priority => priority(v),
        P::Stt => {
            if !v.is_empty() && !v.contains("{audio}") {
                return Err("the command needs an {audio} placeholder, for example: whisper-cli -nt -np -m ~/models/ggml-base.en.bin -f {audio}".into());
            }
            Ok(s(v))
        }
        P::Quiet => quiet(v),
        P::ArtifactUrl => artifact_url(v),
        P::HttpUrl => http_url(v),
        P::ToolSources => tool_sources(v),
        P::Choice(options) => {
            if !options.contains(&v) {
                return Err(format!("use one of {}", options.join(", ")));
            }
            Ok(s(v))
        }
        P::Same => Ok(s(v)),
        P::PmSendVia => match v {
            "slack" | "email" => Ok(s(v)),
            _ => Err("use slack or email".into()),
        },
        P::PmDraftAt => {
            let c: Vec<char> = v.chars().collect();
            if v != "off" && v != "auto" && !hhmm(&c) {
                return Err("use off, auto or HH:MM, for example 16:30".into());
            }
            Ok(s(v))
        }
        P::Delegated => unreachable!("delegated keys are refused before parsing"),
    }
}

/// One `DEFAULTS` row, owned so the generated keys fit.
struct Row {
    key: String,
    default: Value,
    parser: &'static P,
    help: String,
}

const BASELINE: P = P::Int(0, 600);

/// Settings newer than the recorded answers: the list and the `known:` text
/// name one only after `config set` stored it. `get`, `set` and `unset` work.
const HIDDEN: &[&str] = &[
    "coach_page_id",
    "coach_published_at",
    "coach_source_file",
    "daily_lesson",
    "day_branch_return",
    "day_install_recommended",
    "day_recommended_items",
    "live_review_queue",
    "one_to_one_predict",
    "one_to_one_prep",
    "one_to_one_week_page",
    "operator_sends_drafts",
    "pm_draft_at",
    "pm_standup_draft",
    "proofs_fetch_tickets",
    "review_all_prs",
    "review_scope",
    "review_skip_unless_asked",
    "review_status_reactions",
    "review_teams",
    "standup_prep_minutes",
    "work_chat_limit",
    "work_daily_budget",
    "work_repair",
    "work_restart",
    "work_loop_min_seconds",
    "work_plan_merge",
    "work_session_reopen",
    "work_weekly_maintenance",
];

fn rows() -> Vec<Row> {
    let encode = |d: &D| match d {
        D::Str(v) => s(v),
        D::Int(v) => i(*v),
        D::Bool(v) => json!({"t": "bool", "v": v}),
        D::Ints(v) => list(v.iter().map(|n| i(*n)).collect()),
        D::Strs(v) => list(v.iter().map(|x| s(x)).collect()),
    };
    let mut rows: Vec<Row> = DEFAULTS
        .iter()
        .map(|(key, default, parser, help)| Row {
            key: (*key).to_owned(),
            default: encode(default),
            parser,
            help: (*help).to_owned(),
        })
        .collect();
    rows.extend(BASELINE_ACTIONS.iter().map(|action| Row {
        key: format!("time_baseline_{action}"),
        default: i(0),
        parser: &BASELINE,
        help: format!(
            "minutes {action} takes you by hand, timed once (0: use the labeled estimate)"
        ),
    }));
    rows
}

/// The stored settings map as `[key, value]` canon pairs.
fn stored(input: &Value) -> Result<Vec<(Value, Value)>, String> {
    let map = match input.get("settings") {
        None => return Ok(Vec::new()),
        Some(map) if map["t"] == "map" => map,
        Some(_) => return Err("settings is not a map".into()),
    };
    map["v"]
        .as_array()
        .ok_or("settings is not a map")?
        .iter()
        .map(|pair| match pair.as_array().map(Vec::as_slice) {
            Some([k, v]) => Ok((k.clone(), v.clone())),
            _ => Err("settings pair is not a pair".to_owned()),
        })
        .collect()
}

fn lookup<'a>(map: &'a [(Value, Value)], key: &str) -> Option<&'a Value> {
    map.iter().find(|(k, _)| *k == s(key)).map(|(_, v)| v)
}

fn as_map(map: &[(Value, Value)]) -> Value {
    json!({"t": "map", "v": map.iter().map(|(k, v)| json!([k, v])).collect::<Vec<_>>()})
}

fn raised(class: &str, message: String) -> Value {
    json!({"raised": class, "message": message})
}

fn row(key: Value, value: Value, source: &str, default: Value, help: &str) -> Value {
    json!({"t": "map", "v": [
        [s("key"), key],
        [s("value"), value],
        [s("source"), s(source)],
        [s("default"), default],
        [s("help"), s(help)],
    ]})
}

/// Python's `config._outside`: a note for a stored whole number outside its
/// setting's range (the reader takes the file as is, `config set` refuses it).
fn outside(key: &str, parser: &P, stored: Option<&Value>) -> String {
    let (P::Int(lo, hi), Some(stored)) = (parser, stored) else {
        return String::new();
    };
    let n = if stored["t"] == "int" {
        stored["v"].as_str().and_then(|v| v.parse::<i128>().ok())
    } else {
        None
    };
    match n {
        Some(n) if !(*lo..=*hi).contains(&n) => format!(
            " (stored value {n} is outside {lo} to {hi}: run `careerbrew config set {key} <n>`)"
        ),
        _ => String::new(),
    }
}

/// Settings that only the Rust program knows. They stay out of `DEFAULTS`,
/// so the listings and the "known:" names recorded from Python do not change:
/// `config show` lists one only when it is saved.
const NATIVE: &[(&str, P, &str)] = &[
    ("work_gate_root", P::Text, "`day start --gate` fast-forwards the clean git checkouts in this folder and reports the others (empty: none)"),
    ("work_gate_sync", P::Text, "the command `day start --gate` runs after the checkouts (empty: none)"),
    ("work_gate_status", P::Text, "the status command `day start --gate` runs; a failure goes to the fixes file (empty: none)"),
    ("work_gate_seconds", P::Int(1, 3600), "seconds each part of `day start --gate`, and each install of `day_install_recommended`, may take (unset: 120)"),
    ("sessions_merge_own_approved", P::Bool, "a project session merges its own pull request when it is approved, green, without open review threads and without conflicts (default: false)"),
    ("work_scope", P::Choice(&["own", "all"]), "whose issues and pull requests work-day sessions act on: own (the ones you wrote or are assigned to, and reviews asked of you) or all (default: own)"),
];

fn native(key: &str) -> Option<&'static (&'static str, P, &'static str)> {
    NATIVE.iter().find(|(name, ..)| *name == key)
}

/// Maps one `settings` vector.
pub fn run(op: &str, input: &Value) -> Result<Value, String> {
    let map = stored(input)?;
    let rows = rows();
    let key = || input["key"].as_str().ok_or("no key");
    let known = |key: &str| rows.iter().find(|row| row.key == key);
    match op {
        "effective" => {
            let mut out: Vec<Value> = rows
                .iter()
                .filter(|r| !HIDDEN.contains(&r.key.as_str()) || lookup(&map, &r.key).is_some())
                .map(|r| {
                    let found = lookup(&map, &r.key);
                    let source = if found.is_some() {
                        "settings.yaml"
                    } else {
                        "default"
                    };
                    let value = found.unwrap_or(&r.default).clone();
                    let help = format!("{}{}", r.help, outside(&r.key, r.parser, found));
                    row(s(&r.key), value, source, r.default.clone(), &help)
                })
                .collect();
            out.extend(
                map.iter()
                    .filter(|(k, _)| {
                        !(k["t"] == "str" && k["v"].as_str().is_some_and(|k| known(k).is_some()))
                    })
                    .map(|(k, v)| {
                        let help = k["v"].as_str().and_then(native).map(|n| n.2);
                        row(
                            k.clone(),
                            v.clone(),
                            "settings.yaml",
                            json!({"t": "null"}),
                            help.unwrap_or("not a known setting (kept as is)"),
                        )
                    }),
            );
            Ok(Value::Array(out))
        }
        "get" => {
            let key = key()?;
            let Some(r) = known(key) else {
                return Ok(raised(
                    "KeyError",
                    format!("unknown setting {key}; see `careerbrew config`"),
                ));
            };
            Ok(json!({"value": lookup(&map, key).unwrap_or(&r.default)}))
        }
        "set" => {
            let key = key()?;
            let raw = input["raw"].as_str().ok_or("no raw value")?;
            let found = known(key)
                .map(|r| r.parser)
                .or_else(|| native(key).map(|n| &n.1));
            let Some(parser) = found else {
                let names: Vec<&str> = rows
                    .iter()
                    .map(|r| r.key.as_str())
                    .filter(|key| !HIDDEN.contains(key))
                    .collect();
                return Ok(raised(
                    "KeyError",
                    format!("unknown setting {key}; known: {}", names.join(", ")),
                ));
            };
            if matches!(parser, P::Delegated) {
                return Ok(json!({"refused": "delegated"}));
            }
            let value = match parse(parser, raw) {
                Ok(value) => value,
                Err(message) => return Ok(raised("ValueError", format!("{key}: {message}"))),
            };
            let mut written = map.clone();
            match written.iter_mut().find(|(k, _)| *k == s(key)) {
                Some(entry) => entry.1 = value.clone(),
                None => written.push((s(key), value.clone())),
            }
            Ok(json!({"value": value, "written": as_map(&written)}))
        }
        "unset" => {
            let key = key()?;
            // `data.pop(key, None) is not None`: a stored None is never removed.
            match lookup(&map, key) {
                Some(v) if v["t"] != "null" => {
                    let rest: Vec<(Value, Value)> =
                        map.iter().filter(|(k, _)| *k != s(key)).cloned().collect();
                    Ok(json!({"written": as_map(&rest)}))
                }
                _ => Ok(json!({"written": null})),
            }
        }
        _ => Err("unknown op".into()),
    }
}
