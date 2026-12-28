//! The first `day end` of a day (#1401): `workday/end.py`'s `finish` by the owner.
//!
//! It runs inside the day log save: the log's own checks, then this file's,
//! all pass before the first write. A None hands the command to Python, so a
//! refusal leaves the folder and the event log as they were.
use super::{
    business_hidden, lock_beside, out, plan_locks, plan_with, work_day_run, Ctx, Opts, Value,
};
use crate::args::Parsed;
use crate::steps::rust28c::daylog;
use crate::steps::unowned::{canon_int, emit_fields};
use crate::Outcome;
use careerbrew_career::py::Re;
use careerbrew_day::{handoff, meetings::Links, page, pm_checks, pm_report};
use careerbrew_vault::canon::Canon;
use careerbrew_workday::questions::Swept;
use serde_json::{json, Map};
use std::cell::{Cell, RefCell};
use std::path::Path;

const OWNER: &str = "end-of-day";
const DASHBOARD: &str = "careerbrew open --view dashboard";
/// A PR's recheck exits 1 only on a MERGED or CLOSED answer.
const OPEN_PR: &str = r#"s=$(gh pr view "$0" --json state -q .state) || exit 0; case "$s" in MERGED|CLOSED) exit 1 ;; esac"#;
const OPEN_PR_IN: &str = r#"s=$(gh pr view "$0" --repo "$1" --json state -q .state) || exit 0; case "$s" in MERGED|CLOSED) exit 1 ;; esac"#;

/// The files an end of day meets beyond the plan home: the day's work rows,
/// the day log, the shown PM draft and the dated handoffs.
pub(super) fn end_file_ok(rel: &str) -> bool {
    // The plugin lock and the plugins' own files: the plan reads them.
    if matches!(rel, "machine.yaml" | "growth/days.jsonl" | "day/.loop.lock")
        || super::session_file_ok(rel)
        || rel == crate::steps::PLUGIN_LOCK
        || rel.starts_with("plugins/")
    {
        return true;
    }
    let Some(name) = rel.strip_prefix("day/") else {
        return false;
    };
    let dated = |prefix: &str, suffix: &str| {
        name.strip_prefix(prefix)
            .and_then(|rest| rest.strip_suffix(suffix))
            .is_some_and(super::day_form)
    };
    dated("", ".jsonl")
        || dated("work-", ".json")
        || dated(".work-", ".json.lock")
        || dated("log-", ".md")
        || dated("pm-", ".md")
        || dated("pm-shown-", ".json")
        || dated(".pm-shown-", ".json.lock")
        || dated("handoff-", ".json")
        || dated(".handoff-", ".json.lock")
}

/// The planner reads the local calendar and connector lists for the PM draft.
pub(super) fn configured_file(rel: &str) -> bool {
    matches!(
        rel,
        "day/calendars.yaml"
            | "work/sources.yaml"
            | "work/connectors.yaml"
            | "work/outlook-auth.json"
    )
}

/// The watcher owns these files while it finishes the day.
pub(super) fn clock_loop_file(rel: &str) -> bool {
    matches!(
        rel,
        "day/loops.json"
            | "day/.loops.json.lock"
            | "day/.loop.lock"
            | "day/watch.json"
            | "day/watch.lock"
            | "day/watch.state.lock"
    ) || careerbrew_workexec::watch::is_loop_file(rel)
        // A live feed that ran today left its records.
        || rel == "work/live-sources.yaml"
        || rel.starts_with("work/live/")
        || rel.starts_with("work/feed/")
}

fn shell(words: &[&str]) -> String {
    let quoted: Vec<String> = words
        .iter()
        .map(|w| careerbrew_voice::shlex::quote(w))
        .collect();
    quoted.join(" ")
}

/// A PR a row links or a step handled: its repo and number, then the item.
type Pr = ((String, String), String, String, String);

/// The groups of a match of `pattern`, the repo and the number.
fn pr_of(pattern: &str, value: &str) -> Option<(String, String)> {
    let mut groups = Re::new(pattern, false).captures(value)?.into_iter();
    Some((groups.next()??, groups.next()??))
}

/// `_prs(day)`: each PR a row links or a step handled today, once.
fn prs(ctx: &Ctx, day: chrono::NaiveDate) -> Option<Vec<Value>> {
    let root = ctx.root.as_path();
    let mut found: Vec<Pr> = Vec::new();
    for row in careerbrew_workday::status::stored(root, day).ok()?.values() {
        let link = match row.get("link") {
            None | Some(Value::Null) => "",
            Some(value) => value.as_str()?,
        };
        let Some((repo, number)) = pr_of(
            r"^https?://[^/\s]+/([\w.-]+/[\w.-]+)/pull/(\d+)(?:[/?#]\S*)?$",
            link,
        ) else {
            continue;
        };
        let text = format!("PR {repo}#{number} from {}", row.get("step")?.as_str()?);
        let recheck = shell(&["sh", "-c", OPEN_PR, link]);
        careerbrew_workday::questions::trust(root, &recheck);
        let key = (repo.to_lowercase(), number);
        let item = (key.clone(), text, link.to_owned(), recheck);
        // A later row of the same PR takes its place, as a Python dict does.
        match found.iter_mut().find(|pr| pr.0 == key) {
            Some(prior) => *prior = item,
            None => found.push(item),
        }
    }
    // Sorted, as Python reads it: claiming `end` rewrote the file with sorted keys.
    for (name, step) in careerbrew_workday::status::handled(root, day).ok()? {
        let Some((repo, number)) = pr_of(r"^pr:([\w.-]+/[\w.-]+)#(\d+)$", &name) else {
            continue;
        };
        let key = (repo.to_lowercase(), number.clone());
        if found.iter().any(|pr| pr.0 == key) {
            continue;
        }
        let text = format!("PR {repo}#{number} from {step}");
        let recheck = shell(&["sh", "-c", OPEN_PR_IN, &number, &repo]);
        careerbrew_workday::questions::trust(root, &recheck);
        found.push((key, text, String::new(), recheck));
    }
    found
        .into_iter()
        .map(|(_, text, link, recheck)| {
            let extra = [("recheck", json!(recheck)), ("source", json!("careerbrew"))];
            handoff::item("prs", &text, &link, &extra).ok()
        })
        .collect()
}

/// The items `write_handoff` owns: open PRs, then open question records.
fn handoff_items(ctx: &Ctx, day: chrono::NaiveDate) -> Option<Vec<Value>> {
    let root = ctx.root.as_path();
    let mut items = prs(ctx, day)?;
    for q in careerbrew_workday::questions::open_records(root, day).ok()? {
        let part = |key: &str| q.get(key).cloned().unwrap_or_else(|| json!(""));
        let id = q.get("id")?.clone();
        let extra = [
            ("recheck", part("recheck")),
            ("source", part("source")),
            ("id", id.clone()),
            ("question", id),
        ];
        items.push(handoff::item("questions", q.get("text")?.as_str()?, "", &extra).ok()?);
    }
    Some(items)
}

/// Everything a due wrap needs before its first write.
pub(in crate::steps) struct Wrap {
    items: Vec<Value>,
}

impl Wrap {
    pub(in crate::steps) fn prepare(
        ctx: &Ctx,
        at: chrono::DateTime<chrono::FixedOffset>,
    ) -> Option<Self> {
        let root = &ctx.root;
        // Read the reminder settings before the first write.
        let settings = careerbrew_live::notify::settings(root).ok()?;
        settings["enabled"].as_bool()?;
        settings["quiet_hours"].as_str()?;
        careerbrew_live::notify::backend(root).ok()?;
        let day = at.date_naive();
        if !records_readable(root, day, true)? {
            return None;
        }
        let items = handoff_items(ctx, day)?;
        handoff::load(root, day).ok()?;
        careerbrew_sessions::sessions::load(root).ok()?;
        Some(Self { items })
    }

    pub(in crate::steps) fn start(
        self,
        root: &Path,
        schedule: careerbrew_workexec::end::Schedule,
        starts: chrono::DateTime<chrono::FixedOffset>,
    ) -> careerbrew_workexec::Result<Option<Value>> {
        use careerbrew_workexec::end;
        if !end::save_wrap(root, schedule, starts, None)? {
            return Ok(None);
        }
        let at = schedule.at;
        let day = at.date_naive();
        let sessions = careerbrew_sessions::sessions::request_wrap(
            root,
            &careerbrew_workexec::iso_minutes(&starts),
        )?;
        let handoff_error = |error: careerbrew_day::DayError| {
            careerbrew_workexec::error(error.class, error.message)
        };
        handoff::replace_owned(root, OWNER, &self.items, day).map_err(handoff_error)?;
        let count = |section| {
            self.items
                .iter()
                .filter(|item| item["section"] == section)
                .count()
        };
        let prs = count("prs");
        let questions = count("questions");
        let other = handoff::load(root, day)
            .map_err(handoff_error)?
            .iter()
            .filter(|item| item["owner"] != OWNER)
            .count();
        let counts = json!({"prs": prs, "questions": questions, "other": other});
        let (_, ends) = end::times(root, schedule)?;
        let message = format!(
            "The work day ends at {}. Tomorrow's handoff is written. Next: careerbrew day end",
            ends.format("%H:%M")
        );
        // A reminder that fails never stops the wrap-up.
        let reminded = careerbrew_live::notify::remind(root, at, "Work day: wrap-up", &message)
            .unwrap_or("error");
        end::save_wrap(root, schedule, starts, Some((reminded, &counts)))?;
        careerbrew_workexec::emit(
            root,
            "workday.end",
            json!({"status": "wrap-up", "action": "remind", "reminded": reminded == "sent", "prs": prs, "questions": questions}),
        )?;
        let (wrap_at, end_at) = end::times(root, schedule)?;
        Ok(Some(json!({
            "phase": end::phase(root, schedule)?,
            "wrap_at": careerbrew_workexec::iso_minutes(&wrap_at),
            "end_at": careerbrew_workexec::iso_minutes(&end_at),
            "started": true, "reminded": reminded, "ended": false,
            "sessions": sessions, "handoff": counts,
        })))
    }
}

/// False when a saved record cannot be read: the day record, and for a
/// wrap-up the session and handoff records too.
pub(in crate::steps) fn records_readable(
    root: &Path,
    day: chrono::NaiveDate,
    wrap: bool,
) -> Option<bool> {
    let context = careerbrew_vault::transfer::Context::from_env().ok()?;
    let store = context.store();
    let readable = |path: std::path::PathBuf, valid: fn(&Value) -> bool| {
        crate::steps::rust16::existing_record(&store, &path, |text| {
            serde_json::from_str::<Value>(text).is_ok_and(|record| valid(&record))
        })
        .is_ok()
    };
    let day_record = readable(
        root.join(careerbrew_workexec::day_relative(day)),
        |record| record.is_object(),
    );
    if !wrap {
        return Some(day_record);
    }
    Some(
        day_record
            && readable(careerbrew_sessions::sessions::path(root), |record| {
                record.is_object()
            })
            && readable(root.join(handoff::relative(day)), |record| {
                record.is_object()
                    && record.get("items").is_none_or(|items| {
                        items.as_array().is_some_and(|items| {
                            items
                                .iter()
                                .all(|item| item.get("id").is_some_and(Value::is_string))
                        })
                    })
            }),
    )
}

/// `_put`: one key of the day file under its lock; every other key stays.
fn put(root: &Path, day: &str, key: &str, value: Value, only_if_missing: bool) -> Option<bool> {
    let name = format!("work-{day}.json");
    let rel = format!("day/{name}");
    let _lock = lock_beside(root, "day", &name)?;
    let data = careerbrew_workday::read_json(root, &rel, json!({})).ok()?;
    let data = data.as_object().cloned().unwrap_or_default();
    if only_if_missing && careerbrew_day::truthy(data.get(key)) {
        return Some(false);
    }
    let mut merged = data
        .get(key)
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    merged.extend(value.as_object()?.clone());
    // A finished end drops the process id of its claim.
    if merged.get("pid").is_some_and(Value::is_null) {
        merged.remove("pid");
    }
    let mut document = Map::new();
    document.insert("rows".into(), json!([]));
    document.insert("handled".into(), json!({}));
    document.extend(data);
    document.insert("day".into(), json!(day));
    document.insert(key.into(), Value::Object(merged));
    careerbrew_workday::write_json(root, &rel, &Value::Object(document)).ok()?;
    Some(true)
}

/// The process that claimed `end` and has not finished it yet.
fn claim_pid(record: &Value) -> Option<libc::pid_t> {
    let pid = record.get("end")?.get("pid")?.as_u64()?;
    libc::pid_t::try_from(pid).ok().filter(|pid| *pid > 0)
}

fn runs(pid: libc::pid_t) -> bool {
    // SAFETY: signal 0 sends nothing; it only asks whether the process exists.
    let found = unsafe { libc::kill(pid, 0) } == 0;
    found || std::io::Error::last_os_error().raw_os_error() != Some(libc::ESRCH)
}

fn own_pid() -> Option<libc::pid_t> {
    libc::pid_t::try_from(std::process::id()).ok()
}

/// True when an end claimed the day and its process stopped before it
/// finished. The claim then moves to this process, so one run finishes it.
pub(super) fn take_over(root: &Path, day: &str) -> bool {
    let name = format!("work-{day}.json");
    let rel = format!("day/{name}");
    let stopped = |record: &Value| claim_pid(record).is_some_and(|pid| !runs(pid));
    let read = || careerbrew_workday::read_json(root, &rel, json!({})).ok();
    // Look first: a finished day takes no lock.
    if !read().is_some_and(|record| stopped(&record)) {
        return false;
    }
    let Some(_lock) = lock_beside(root, "day", &name) else {
        return false;
    };
    let Some(mut record) = read().filter(|record| stopped(record)) else {
        return false;
    };
    record["end"]["pid"] = json!(std::process::id());
    careerbrew_workday::write_json(root, &rel, &record).is_ok()
}

/// What the checks leave for the rest of the run.
struct Ready {
    pm: pm_report::Drafted,
    counts: [usize; 3],
}

/// Refuse unmodeled team defaults before the day-end path can open a lock.
pub(super) fn team_settings_ok(ctx: &Ctx) -> Option<bool> {
    Some(ctx.team_layers()?.keys().all(|key| {
        matches!(
            key.as_str(),
            "work_days"
                | "work_start"
                | "work_end"
                | "work_wrap_minutes"
                | "pm_report_title"
                | "target_level"
                | "feed_ask_overdue_hours"
                | "ladder"
        )
    }))
}

/// Reject numeric ladder fields that Python would fail to read while planning.
pub(super) fn plugin_ladders_ok() -> bool {
    let numeric = |value: &Value| {
        value
            .as_f64()
            .or_else(|| value.as_str()?.trim().parse().ok())
            .is_some_and(f64::is_finite)
    };
    careerbrew_career::promo::ladders().is_ok_and(|ladders| {
        ladders
            .values()
            .filter(|ladder| {
                ladder["origin"]
                    .as_str()
                    .is_some_and(|origin| origin.starts_with("plugin:"))
            })
            .all(|ladder| {
                ladder.get("window_months").is_none_or(numeric)
                    && ladder["competencies"].as_array().is_some_and(|items| {
                        items.iter().all(|comp| {
                            comp.get("weight").is_some_and(numeric)
                                && comp.get("effort").is_none_or(numeric)
                                && comp["expect"]
                                    .as_object()
                                    .is_some_and(|levels| levels.values().all(numeric))
                        })
                    })
            })
    })
}

/// The PM draft reads one object per nonblank line. Check the whole history
/// before claiming the day, refreshing a calendar or showing the draft.
pub(super) fn pm_edit_stop(root: &Path) -> Option<Option<Outcome>> {
    use careerbrew_day::pm_learn::HISTORY;
    use careerbrew_policy::text::{splitlines, strip};
    use careerbrew_vault::{damaged, json_yaml};

    let vault = careerbrew_vault::transfer::Context::from_env().ok()?;
    let stop = |line: usize, problem: &str| {
        Some(Some(crate::steps::rust28c::damaged_stop(damaged::message(
            HISTORY,
            &format!("line {line}"),
            problem,
            "restore the PM edit history from a backup",
        ))))
    };
    let history = match vault.store().read_text(&root.join(HISTORY), None, false) {
        Ok(Some(text)) => text,
        Ok(None) => return Some(None),
        Err(_) => return stop(1, "cannot read the PM edit history"),
    };
    for (index, line) in splitlines(&history).into_iter().enumerate() {
        if !strip(line).is_empty() && !matches!(json_yaml::json_read(line), Ok(Canon::Map(_))) {
            return stop(index + 1, "a PM edit must be a JSON object");
        }
    }
    Some(None)
}

/// `taken` is set when another run claimed the end after this one looked: the
/// caller then answers as for an ended day.
pub(super) fn first_end(
    args: &Parsed,
    ctx: &Ctx,
    pages: bool,
    taken: &Cell<bool>,
    terms: &[String],
) -> Option<Outcome> {
    let swept = RefCell::default();
    let by = EndBy::Owner(taken, &swept);
    let mut end = run_end(ctx, pages, args.flag("json"), by, Default::default());
    let lines = Swept::lines(&swept.borrow());
    if let Some(end) = end.as_mut() {
        if !lines.is_empty() && !args.flag("json") {
            end.stdout
                .insert_str(0, &super::say_text(lines.trim_end(), terms));
        }
    }
    end
}

/// Who ends the day. `Check` makes every check of an end by clock and writes
/// nothing of the day.
enum EndBy<'a> {
    Owner(&'a Cell<bool>, &'a RefCell<Swept>),
    Check(careerbrew_workexec::end::Schedule),
    Clock(
        careerbrew_workexec::end::Schedule,
        Option<&'a dyn Fn() -> bool>,
    ),
}

/// The end of the day runs each open recheck before the handoff is built,
/// so an answered question is not handed to tomorrow.
fn sweep_at_end(root: &std::path::Path) -> Swept {
    careerbrew_workday::questions::sweep(
        root,
        careerbrew_workday::today(),
        &crate::steps::rust28b::day::rest::StartRechecks,
        &[],
    )
}

/// The pass already owns its receipt. `first` is a wrap-up that is still
/// due. It runs after every check and before the end is claimed.
pub(in crate::steps) fn clock_end(
    ctx: &Ctx,
    pages: bool,
    schedule: careerbrew_workexec::end::Schedule,
    links: Links,
    first: Option<&dyn Fn() -> bool>,
) -> Option<Outcome> {
    run_end(ctx, pages, false, EndBy::Clock(schedule, first), links)
}

/// Whether an end by clock can run natively from the records as they are.
/// None hands over, before any request. A non-zero outcome is final: a request
/// was made, so Python must not run the command again. `links` is shared with
/// the end that follows.
pub(in crate::steps) fn clock_end_ready(
    ctx: &Ctx,
    pages: bool,
    schedule: careerbrew_workexec::end::Schedule,
    links: Links,
) -> Option<Outcome> {
    if let Some(stop) = pm_edit_stop(&ctx.root)? {
        return Some(stop);
    }
    run_end(ctx, pages, false, EndBy::Check(schedule), links)
}

/// True when the end reads `body` as Python does. `unlinked_refs` matches
/// with Python's Unicode tables, so any script, symbol or mark is fine. A
/// control character or a Unicode line break would change the line count.
fn read_as_python(body: &str) -> bool {
    body.chars().all(|c| {
        matches!(c, '\n' | '\t') || !(c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
    })
}

/// The handoff counts of an end: the pull requests, the questions and the
/// items of others that stay.
fn count_items(kept: &[Value], items: &[Value]) -> ([usize; 3], Value) {
    let others = kept
        .iter()
        .filter(|i| i.get("owner").and_then(Value::as_str) != Some(OWNER))
        .filter(|i| items.iter().all(|new| new["id"] != i["id"]))
        .count();
    let of = |section: &str| items.iter().filter(|i| i["section"] == section).count();
    let counts = [of("prs"), of("questions"), others];
    let counted = json!({"prs": counts[0], "questions": counts[1], "other": counts[2]});
    (counts, counted)
}

fn run_end(ctx: &Ctx, pages: bool, json_out: bool, by: EndBy, links: Links) -> Option<Outcome> {
    let by_clock = !matches!(by, EndBy::Owner(..));
    let root = ctx.root.as_path();
    let terms = ctx.say_terms()?;
    let wall = crate::steps::rust28c::report_wall(root)?;
    if !by_clock {
        // `local_now` cannot read the pin `day end` may have set; `wall` can.
        let day = crate::steps::rust28c::wall_day(wall);
        let command = crate::steps::rust28c::DayCommand::End;
        if let Some(stop) = crate::steps::rust28c::day_input_stop(ctx, &day, command)? {
            return Some(stop);
        }
        if let Some(rel) = crate::steps::rust28c::blocked_day_lock(root, &day)? {
            let why =
                format!("cannot open {rel}; make it a file you can read and write, or delete it");
            // Python logs the error class, and `say` redacts the name.
            let class = match std::fs::metadata(root.join(&rel)) {
                Ok(found) if found.is_dir() => "isadirectoryerror",
                _ => "permissionerror",
            };
            let mut stop = crate::steps::rust14::cli_error(ctx, "day.end", class, "");
            stop.stdout = super::say_text(&format!("error: {why} (breaks US-59)"), &terms);
            return Some(stop);
        }
        // `day log` words this refusal itself; the end hands it to Python.
        let log = root.join(format!("day/log-{day}.md"));
        if std::fs::symlink_metadata(&log).is_ok() {
            let vault = careerbrew_vault::transfer::Context::from_env().ok()?;
            vault.store().read_text(&log, None, false).ok()?;
        }
    }
    let vault = careerbrew_vault::transfer::Context::from_env().ok()?;
    let store = vault.store();
    // An edited PM draft becomes the end's output. One the end cannot read
    // goes to Python here, before the first write.
    let draft = root.join(format!(
        "day/pm-{}.md",
        crate::steps::rust28c::wall_day(wall)
    ));
    if std::fs::symlink_metadata(&draft).is_ok()
        && !read_as_python(&store.read_text(&draft, None, false).ok()??)
    {
        return None;
    }
    let saved = careerbrew_workday::read_yaml(root, "settings.yaml", Value::Null).ok()?;
    let layers = if ctx.plugins_present() {
        if !team_settings_ok(ctx)? {
            return None;
        }
        let mut layers = ctx.team_layers()?;
        // Ask aging is calculated in the feed view. The day end never reads it.
        layers.remove("feed_ask_overdue_hours");
        Some(layers)
    } else {
        None
    };
    let cfg = if saved.get("ladder").is_some()
        || saved.get("target_level").is_some()
        || saved.get("selected_team").is_some()
        || layers.as_ref().is_some_and(|layers| !layers.is_empty())
    {
        Some(careerbrew_day::loader::settings_for_end(
            &store, root, layers,
        )?)
    } else {
        None
    };
    let level = cfg
        .as_ref()
        .map_or("senior", |cfg| cfg.level.as_str())
        .to_owned();
    let ladder = cfg
        .as_ref()
        .map_or("generic-swe", |cfg| cfg.ladder.as_str())
        .to_owned();
    let plan = plan_with(
        ctx,
        Opts {
            ended: true,
            pages_off: !pages,
            ending: true,
            team: true,
            clock_end: by_clock,
            // A watch pass has already validated the cycle fields. The end
            // uses the same declared steps to build its final plan.
            all_step_fields: by_clock,
            daily: true,
            stamped: true,
            used: true,
            growth: true,
            kept_plans: true,
            records: !by_clock,
            ..Opts::default()
        },
    )?;
    crate::steps::rust30::counts_readable(ctx)?;
    // Python reads `_now()` once: the day, the stamp and the page come from
    // the one read the day log is built on.
    let now = match (&by, careerbrew_vault::clock::aware()) {
        (EndBy::Clock(schedule, _) | EndBy::Check(schedule), _) => schedule.at,
        (_, Some(at)) => at,
        _ => chrono::DateTime::from_timestamp_micros(wall)?
            .naive_utc()
            .and_local_timezone(careerbrew_tutor::local_zone(root))
            .single()?
            .fixed_offset(),
    };
    let day = now.date_naive();
    let iso = day.to_string();
    let at = now.format("%Y-%m-%dT%H:%M%:z").to_string();
    let rows = careerbrew_workday::status::rows(root, &plan.names, day).ok()?;
    let flags = careerbrew_workexec::timing::flags(root, &rows, day).ok()?;
    let open = careerbrew_workday::questions::open_records(root, day).ok()?;
    let mut run = work_day_run(day, &plan, &rows, &flags, &open)?;
    if pages && !page::writable(root) {
        return None;
    }
    super::ask_sessions(root)?;
    super::read_json(root, "day/loops.json")?;
    careerbrew_workexec::watch::status(root).ok()?;
    careerbrew_workexec::watch::can_end_loops(root).ok()?;
    let outcomes = careerbrew_workexec::end::step_outcomes(&rows);
    let mut items = handoff_items(ctx, day)?;
    let kept = handoff::load(root, day).ok()?;
    let (mut counts, mut counted) = count_items(&kept, &items);
    let sources = super::super::rust28b2_collect::evidence_sources(root, &store, &plan.installed)?;
    let is_kind = |source: &Canon, wanted| matches!(super::get(source, "kind"), Some(Canon::Str(kind)) if kind == wanted);
    let slack_source = sources.iter().any(|(_, source)| is_kind(source, "slack"));
    let mut already_ended = false;
    let mut checked = false;
    let failed = || {
        crate::steps::said(
            crate::steps::rust16::fail("could not finish the end of day", "US-106"),
            &terms,
            crate::steps::Said::One,
        )
    };
    let draft = |saved: &daylog::Saved| {
        let workday = |date| daylog::is_workday(&saved.work_days, date);
        let settings = pm_report::Settings {
            title: &saved.title,
            via: saved.via,
            to: &saved.to,
            slack_source,
            ladder: (&ladder, &level),
        };
        let pm = pm_report::draft(root, &saved.day, &settings, &saved.ranked, &workday).ok()?;
        read_as_python(pm.answer["body"].as_str()?).then_some(pm)
    };
    let file_ok = |rel: &str| {
        end_file_ok(rel)
            || configured_file(rel)
            || (by_clock && (clock_loop_file(rel) || rel == "day/work-history.json"))
            || (!by_clock
                && (crate::steps::rust15::other_record(root, rel)
                    || crate::steps::rust15::used_day_file(rel)))
    };
    // Every hand-over comes first, from the same save with no request. After
    // it, a failure is reported in native words.
    let mut passes = false;
    daylog::save_for_end(
        ctx,
        wall,
        cfg.clone(),
        true,
        links.clone(),
        &file_ok,
        |saved| {
            passes = draft(saved).is_some();
            None::<()>
        },
    );
    if !passes {
        return None;
    }
    // The owner's end claims the day before it loads the calendar, as Python
    // does: a run that loses asks no calendar and refreshes no sign-in.
    if let EndBy::Owner(taken, _) = by {
        let claim = json!({"at": at, "by": "owner", "pid": std::process::id()});
        match put(root, &iso, "end", claim, true) {
            Some(true) => {}
            // `take_over` moved a stopped end's claim to this run.
            Some(false)
                if careerbrew_workday::read_json(
                    root,
                    &format!("day/work-{iso}.json"),
                    json!({}),
                )
                .is_ok_and(|record| claim_pid(&record) == own_pid()) => {}
            Some(false) => {
                taken.set(true);
                return None;
            }
            None => return failed(),
        }
    }
    // Every hand-over is behind: the rechecks may run and close questions.
    if !matches!(by, EndBy::Check(_)) {
        let swept = sweep_at_end(root);
        if !swept.closed.is_empty() {
            let (Some(open), Some(left)) = (
                careerbrew_workday::questions::open_records(root, day).ok(),
                handoff_items(ctx, day),
            ) else {
                return failed();
            };
            let Some(next) = work_day_run(day, &plan, &rows, &flags, &open) else {
                return failed();
            };
            (run, items) = (next, left);
            (counts, counted) = count_items(&kept, &items);
        }
        if let EndBy::Owner(_, shown) = by {
            shown.replace(swept);
        }
    }
    let check = |saved: &daylog::Saved| {
        let pm = draft(saved)?;
        match by {
            EndBy::Check(_) => {
                checked = true;
                return None;
            }
            // The wrap-up is the first write of the run.
            EndBy::Clock(_, Some(first)) if !first() => return None,
            _ => {}
        }
        // A second pass finds `end` and leaves it.
        if let EndBy::Clock(schedule, _) = by {
            match careerbrew_workexec::end::claim_clock_end(root, schedule) {
                Ok(true) => {
                    let claim = json!({"pid": std::process::id()});
                    put(root, &iso, "end", claim, false)?;
                }
                Err(_) => return None,
                Ok(false) => {
                    // A hold or a moved wrap can also reject the claim.
                    already_ended =
                        matches!(careerbrew_workexec::end::phase(root, schedule), Ok("ended"));
                    return None;
                }
            }
        }
        crate::steps::rust30::keep_counts(ctx);
        // No refusal from here: a failed write is reported, never replayed.
        let done = handoff::replace_owned(root, OWNER, &items, day).is_ok()
            && put(
                root,
                &iso,
                "wrapup",
                json!({"at": at, "reminded": "not needed", "handoff": counted}),
                true,
            )
            .is_some();
        Some(done.then_some(Ready { pm, counts }))
    };
    let saved = daylog::save_for_end(ctx, wall, cfg, false, links, &file_ok, check);
    if matches!(by, EndBy::Check(_)) {
        return if checked {
            Some(out(String::new(), 0))
        } else {
            failed()
        };
    }
    if already_ended {
        return Some(out(String::new(), 0));
    }
    let Some(Some((_, Some(ready)))) = saved else {
        return failed();
    };
    finish(
        ctx, ready, run, &plan, &outcomes, &iso, now, pages, json_out, by_clock, &terms,
    )
    .map_or_else(failed, Some)
}

/// Everything after the log is saved: the PM draft kept, the loops stopped,
/// the page, the `end` record, the event and the text.
#[allow(clippy::too_many_arguments)]
fn finish(
    ctx: &Ctx,
    ready: Ready,
    run: page::Run,
    plan: &super::Plan,
    outcomes: &Value,
    iso: &str,
    now: chrono::DateTime<chrono::FixedOffset>,
    pages: bool,
    json_out: bool,
    by_clock: bool,
    terms: &[String],
) -> Option<Outcome> {
    let root = ctx.root.as_path();
    let at = now.format("%Y-%m-%dT%H:%M%:z").to_string();
    let at = at.as_str();
    let pm = ready.pm;
    pm.remember(root).ok()?;
    let updated = pm.updated_at(root).unwrap_or_default();
    let edited = pm.answer["edited"].as_bool()?;
    let body = pm.answer["body"].as_str()?;
    let subject = pm.answer["subject"].as_str()?;
    let checks = pm.answer["checks"].as_array()?.len();
    let lines = body.lines().filter(|l| !l.trim().is_empty()).count();
    let unlinked = pm_checks::unlinked_refs(body);
    if let Some(coverage) = pm.answer["ladder"]["coverage"].as_array() {
        let count = |want: &str| coverage.iter().filter(|r| r["coverage"] == want).count();
        let total = pm.answer["ladder"]["lines"].as_array()?.len();
        emit_fields(
            root,
            "work.ladder_grade",
            &[
                ("lines", canon_int(total)),
                ("none", canon_int(count("none"))),
                ("status", Canon::Str("ok".into())),
                ("strong", canon_int(count("strong"))),
            ],
        );
    }
    careerbrew_sessions::sessions::request_wrap(root, "").ok()?;
    let loops = careerbrew_workexec::watch::end_loops(root).ok()?;
    let stopped = loops["stopped"].as_array()?;
    let running = loops["running"].as_array()?;
    let status = i32::from(!running.is_empty());
    plan_locks(root, plan)?;
    let redact = |text: &str| careerbrew_policy::outputs::redact(text, terms);
    let mut shown_page = String::new();
    if pages {
        let written = page::write(root, &run, now, crate::events::version(), &redact)?;
        emit_fields(
            root,
            "report.write",
            &[
                ("command", Canon::Str(run.run.into())),
                ("status", Canon::Str(written.status.into())),
                ("done", canon_int(run.done.len())),
                ("blockers", canon_int(run.blockers.len())),
                ("next", canon_int(run.next.len())),
            ],
        );
        shown_page = written.page.display().to_string();
    }
    let [prs, questions, other] = ready.counts;
    let rec = json!({
        "at": at,
        "by": if by_clock { "clock" } else { "owner" },
        "pm": {"edited": edited, "lines": lines, "checks": checks, "unlinked": unlinked, "updated_at": updated},
        "handoff": {"prs": prs, "questions": questions, "other": other},
        "loops": {"stopped": stopped.len(), "running": running.len()},
        "page": shown_page,
        "pid": null,
    });
    put(root, iso, "end", rec, false)?;
    let count = |key: &str| Canon::Int(outcomes[key].as_u64().unwrap_or(0).into());
    emit_fields(
        root,
        "workday.end",
        &[
            ("status", Canon::Str("ended".into())),
            ("action", Canon::Str("end".into())),
            ("by_clock", Canon::Bool(by_clock)),
            ("prs", canon_int(prs)),
            ("questions", canon_int(questions)),
            ("loops_left", canon_int(running.len())),
            ("pm_edited", Canon::Bool(edited)),
            ("steps_waiting", count("steps_waiting")),
            ("steps_running", count("steps_running")),
            ("steps_done", count("steps_done")),
            ("steps_blocked", count("steps_blocked")),
            ("steps_failed", count("steps_failed")),
            ("needs_you", count("needs_you")),
        ],
    );
    if by_clock {
        return Some(out(String::new(), 0));
    }
    if json_out {
        let quoted = |value: &str| {
            let mut out = String::new();
            crate::render::py_string(value, &mut out);
            out
        };
        let loops = super::super::rust28b::day::run::end_loops_json(
            stopped,
            running,
            business_hidden(ctx),
            &plan.steps,
        )?;
        let mut missing = String::new();
        let unsaved = careerbrew_sessions::sessions::unsaved(root).unwrap_or_default();
        if !unsaved.is_empty() {
            let ids: Vec<String> = unsaved.iter().map(|id| quoted(id)).collect();
            missing = format!(", \"handoff_missing\": [{}]", ids.join(", "));
        }
        let text = format!(
            "{{\"at\": {}, \"by\": \"owner\", \"handoff\": {{\"prs\": {prs}, \"questions\": {questions}, \"other\": {other}}}, \"page\": {}, \"dashboard\": {}, \"pm\": {{\"edited\": {edited}, \"lines\": {lines}, \"checks\": {checks}, \"unlinked\": {unlinked}, \"updated_at\": {}}}, \"loops\": {loops}{missing}}}\n",
            quoted(at),
            quoted(&shown_page),
            quoted(DASHBOARD),
            quoted(&updated),
        );
        return Some(out(text, status));
    }
    let hidden = business_hidden(ctx);
    let unsaved = careerbrew_sessions::sessions::unsaved(root).unwrap_or_default();
    let report = EndText {
        unsaved: &unsaved,
        edited,
        lines,
        checks,
        unlinked,
        counts: ready.counts,
        page: &shown_page,
        content: (!hidden).then_some((subject, body)),
    };
    end_text(
        Vec::new(),
        report,
        stopped,
        running,
        hidden,
        &plan.steps,
        terms,
    )
}

struct EndText<'a> {
    /// Ids of sessions archived in the app without a handoff (#60).
    unsaved: &'a [String],
    edited: bool,
    lines: usize,
    checks: usize,
    unlinked: usize,
    counts: [usize; 3],
    page: &'a str,
    content: Option<(&'a str, &'a str)>,
}

pub(super) fn ended_text(
    root: &std::path::Path,
    end: &Canon,
    running: &[Value],
    hidden: bool,
    steps: &[Value],
    terms: &[String],
) -> Option<Outcome> {
    let count = |record, key| usize::try_from(super::int(super::get(record, key))?).ok();
    let pm = super::get(end, "pm")?;
    let edited = match super::get(pm, "edited")? {
        Canon::Bool(edited) => *edited,
        _ => return None,
    };
    let counts = if let Some(handoff) = super::get(end, "handoff") {
        [
            count(handoff, "prs")?,
            count(handoff, "questions")?,
            count(handoff, "other")?,
        ]
    } else {
        [0; 3]
    };
    let unsaved = careerbrew_sessions::sessions::unsaved(root).unwrap_or_default();
    let report = EndText {
        unsaved: &unsaved,
        edited,
        lines: count(pm, "lines")?,
        checks: count(pm, "checks")?,
        unlinked: count(pm, "unlinked")?,
        counts,
        page: super::string(end, "page")?,
        content: (!hidden).then_some(("", "")),
    };
    let at = super::string(end, "at")?;
    let said = vec![waiting_text(at, running.len())];
    end_text(said, report, &[], running, hidden, steps, terms)
}

pub(super) fn waiting_text(at: &str, running: usize) -> String {
    format!("end of day: already requested at {at}; waiting for {running} loop(s) or project reports before they can stop.")
}

fn end_text(
    mut said: Vec<String>,
    report: EndText<'_>,
    stopped: &[Value],
    running: &[Value],
    hidden: bool,
    steps: &[Value],
    terms: &[String],
) -> Option<Outcome> {
    let EndText {
        unsaved,
        edited,
        lines,
        checks,
        unlinked,
        counts: [prs, questions, other],
        page: shown_page,
        content,
    } = report;
    let state = if edited { "your edit" } else { "generated" };
    said.push(format!(
        "  PM draft ({state}, {lines} line(s), not sent): edit or send it on the Dashboard: {DASHBOARD}"
    ));
    if unlinked > 0 || checks > 0 {
        said.push(format!(
            "    fix first: {unlinked} line(s) name a PR or ticket with no link, {checks} content check(s)"
        ));
    }
    if let Some((subject, body)) = content {
        said.push(format!("\n{subject}\n{body}\n"));
    }
    said.push(format!(
        "  handoff for tomorrow: {prs} open PR(s), {questions} open question(s), {other} other item(s), each rechecked by tomorrow's careerbrew day start: careerbrew day handoff show --today"
    ));
    for id in unsaved {
        said.push(format!(
            "  {}",
            careerbrew_sessions::sessions::rebuild_line(id)
        ));
    }
    let names = super::super::rust28b::day::run::end_loop_labels(running, hidden, steps);
    for lp in stopped {
        said.push(format!(
            "  stopped {}",
            loop_line(lp, lp["step"].as_str()?)?
        ));
    }
    for lp in running {
        let step = lp["step"].as_str()?;
        let label = names.get(step).and_then(Value::as_str).unwrap_or(step);
        let id = lp["id"].as_str()?;
        let loop_line = loop_line(lp, label)?;
        let next = if lp["kind"] == "session" {
            format!("send the graceful note once: Finish the current step, save work, update drafts, write the project handoff, then report. Do not start a new step. Keep the session running until the main session reads your report. Then careerbrew work session end {id} after its fresh report.")
        } else {
            format!("stop it with its own tool, then careerbrew day loop stop --id {id}")
        };
        said.push(format!("  still running {loop_line}: {next}"));
    }
    if !shown_page.is_empty() {
        said.push(format!("page: {shown_page}"));
    }
    let total = prs.checked_add(questions)?.checked_add(other)?;
    said.push(format!(
        "end of day: PM draft ready (not sent), {total} handoff item(s), {} loop(s) stopped, {} running",
        stopped.len(),
        running.len()
    ));
    Some(out(
        said.iter()
            .map(|line| super::say_text(line, terms))
            .collect(),
        i32::from(!running.is_empty()),
    ))
}

fn loop_line(row: &Value, step: &str) -> Option<String> {
    let target = if step.is_empty() {
        String::new()
    } else {
        format!(" for {step}")
    };
    let started: String = row["started"].as_str()?.chars().skip(11).take(5).collect();
    Some(format!(
        "{} {}{target} (since {started} on {})",
        row["kind"].as_str()?,
        row["id"].as_str()?,
        row["day"].as_str()?
    ))
}
