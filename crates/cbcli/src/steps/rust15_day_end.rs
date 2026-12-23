//! The first `day end` of a day (#1401): `workday/end.py`'s `finish` by the owner.
//!
//! It runs inside the day log save: the log's own checks, then this file's,
//! all pass before the first write. A None hands the command to Python, so a
//! refusal leaves the folder and the event log as they were.
use super::{
    business_hidden, lock_beside, out, plan_locks, plan_with, work_day_run, Ctx, Opts, Value,
};
use crate::args::Parsed;
use crate::steps::rust28c::{daylog, wall_now};
use crate::steps::unowned::{canon_int, emit_fields};
use crate::Outcome;
use careerbrew_career::py::Re;
use careerbrew_day::{handoff, page, pm_checks, pm_report};
use careerbrew_vault::canon::Canon;
use serde_json::{json, Map};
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
        || dated("pm-shown-", ".json")
        || dated(".pm-shown-", ".json.lock")
        || dated("handoff-", ".json")
        || dated(".handoff-", ".json.lock")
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

/// `_put`: one key of the day file under its lock; every other key stays.
fn put(root: &Path, day: &str, key: &str, value: Value, only_if_missing: bool) -> Option<bool> {
    let name = format!("work-{day}.json");
    let rel = format!("day/{name}");
    let _lock = lock_beside(root, "day", &name)?;
    let data = careerbrew_workday::read_json(root, &rel, json!({})).ok()?;
    let data = data.as_object()?;
    if only_if_missing && careerbrew_day::truthy(data.get(key)) {
        return Some(false);
    }
    let mut merged = data
        .get(key)
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    merged.extend(value.as_object()?.clone());
    let mut document = Map::new();
    document.insert("rows".into(), json!([]));
    document.insert("handled".into(), json!({}));
    document.extend(data.clone());
    document.insert("day".into(), json!(day));
    document.insert(key.into(), Value::Object(merged));
    careerbrew_workday::write_json(root, &rel, &Value::Object(document)).ok()?;
    Some(true)
}

/// What the checks leave for the rest of the run.
struct Ready {
    pm: pm_report::Drafted,
    counts: [usize; 3],
}

pub(super) fn first_end(args: &Parsed, ctx: &Ctx, pages: bool) -> Option<Outcome> {
    let json_out = args.flag("json");
    let root = ctx.root.as_path();
    let terms = ctx.say_terms()?;
    let wall = wall_now(ctx)?;
    let plan = plan_with(
        ctx,
        Opts {
            ended: true,
            pages_off: !pages,
            ending: true,
            daily: true,
            stamped: true,
            used: true,
            ..Opts::default()
        },
    )?;
    // Python reads `_now()` once: the day, the stamp and the page come from
    // the one read the day log is built on.
    let now = chrono::DateTime::from_timestamp_micros(wall)?
        .naive_utc()
        .and_local_timezone(careerbrew_tutor::local_zone(root))
        .single()?
        .fixed_offset();
    let day = now.date_naive();
    let iso = day.to_string();
    let at = now.format("%Y-%m-%dT%H:%M%:z").to_string();
    let rows = careerbrew_workday::status::rows(root, &plan.names, day).ok()?;
    let flags = careerbrew_workexec::timing::flags(root, &rows, day).ok()?;
    let open = careerbrew_workday::questions::open_records(root, day).ok()?;
    let run = work_day_run(day, &plan, &rows, &flags, &open)?;
    if pages && !page::writable(root) {
        return None;
    }
    super::ask_sessions(root)?;
    super::read_json(root, "day/loops.json")?;
    careerbrew_workexec::watch::status(root).ok()?;
    let outcomes = careerbrew_workexec::end::step_outcomes(&rows);
    let items = handoff_items(ctx, day)?;
    let kept = handoff::load(root, day).ok()?;
    let others = kept
        .iter()
        .filter(|i| i.get("owner").and_then(Value::as_str) != Some(OWNER))
        .filter(|i| items.iter().all(|new| new["id"] != i["id"]))
        .count();
    let of = |section: &str| items.iter().filter(|i| i["section"] == section).count();
    let counts = [of("prs"), of("questions"), others];
    let counted = json!({"prs": counts[0], "questions": counts[1], "other": counts[2]});

    let check = |saved: &daylog::Saved| {
        let workday = |date| daylog::is_workday(&saved.work_days, date);
        let settings = pm_report::Settings {
            title: &saved.title,
            via: saved.via,
            to: &saved.to,
            // `planner` accepts no Slack source: the source lists are empty.
            slack_source: false,
            // `settings` accepts these values only.
            ladder: ("generic-swe", "senior"),
        };
        let pm = pm_report::draft(root, &saved.day, &settings, &[], &workday).ok()?;
        // `unlinked_refs` reads plain text as Python does.
        if !pm_checks::plain_text(pm.answer["body"].as_str()?) {
            return None;
        }
        // The first write of the run. A second caller finds `end` and leaves it.
        if !put(root, &iso, "end", json!({"at": at, "by": "owner"}), true)? {
            return None;
        }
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
    let failed = || {
        crate::steps::said(
            crate::steps::rust16::fail("could not finish the end of day", "US-106"),
            &terms,
            crate::steps::Said::One,
        )
    };
    let Some((_, Some(ready))) = daylog::save_today(ctx, wall, false, false, &end_file_ok, check)?
    else {
        return failed();
    };
    finish(
        ctx, ready, run, &plan, &outcomes, &iso, now, pages, json_out, &terms,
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
        "by": "owner",
        "pm": {"edited": edited, "lines": lines, "checks": checks, "unlinked": unlinked, "updated_at": updated},
        "handoff": {"prs": prs, "questions": questions, "other": other},
        "loops": {"stopped": stopped.len(), "running": running.len()},
        "page": shown_page,
    });
    put(root, iso, "end", rec, false)?;
    let _ = crate::steps::rust30::record_day(ctx); // never stops the day end
    let count = |key: &str| Canon::Int(outcomes[key].as_u64().unwrap_or(0).into());
    emit_fields(
        root,
        "workday.end",
        &[
            ("status", Canon::Str("ended".into())),
            ("action", Canon::Str("end".into())),
            ("by_clock", Canon::Bool(false)),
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
        let text = format!(
            "{{\"at\": {}, \"by\": \"owner\", \"handoff\": {{\"prs\": {prs}, \"questions\": {questions}, \"other\": {other}}}, \"page\": {}, \"dashboard\": {}, \"pm\": {{\"edited\": {edited}, \"lines\": {lines}, \"checks\": {checks}, \"unlinked\": {unlinked}, \"updated_at\": {}}}, \"loops\": {loops}}}\n",
            quoted(at),
            quoted(&shown_page),
            quoted(DASHBOARD),
            quoted(&updated),
        );
        return Some(out(text, status));
    }
    let hidden = business_hidden(ctx);
    let report = EndText {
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
    edited: bool,
    lines: usize,
    checks: usize,
    unlinked: usize,
    counts: [usize; 3],
    page: &'a str,
    content: Option<(&'a str, &'a str)>,
}

pub(super) fn ended_text(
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
    let report = EndText {
        edited,
        lines: count(pm, "lines")?,
        checks: count(pm, "checks")?,
        unlinked: count(pm, "unlinked")?,
        counts,
        page: super::string(end, "page")?,
        content: (!hidden).then_some(("", "")),
    };
    let at = super::string(end, "at")?;
    let said = vec![format!(
        "end of day: already requested at {at}; waiting for {} loop(s) or project reports before they can stop.",
        running.len()
    )];
    end_text(said, report, &[], running, hidden, steps, terms)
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
