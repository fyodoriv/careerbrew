//! CLI adapters shared by the synthetic workload and guarded native handlers.

use crate::live::canon_field;
use crate::{field, listen, live, notify, read_plain, review, text, truthy, Result};
use careerbrew_feed::cli::invocation;
use careerbrew_vault::canon::Canon;
use serde_json::{json, Value};
use std::path::Path;

pub fn live_start(root: &Path, sources: &Path) -> Value {
    match read_plain(sources).and_then(|text| live::start(root, &text)) {
        Ok(result) => invocation(0, start_text(&result)),
        Err(error) => invocation(2, format!("error: {}\n", error.message)),
    }
}

/// Render a restricted start receipt without exposing pull targets.
pub fn start_text(result: &Value) -> String {
    start_text_with_view(result, false).expect("restricted start omits the pull hints")
}

pub fn start_text_with_view(result: &Value, show: bool) -> Result<String> {
    let sources = result["sources"].as_array().cloned().unwrap_or_default();
    let mut out = format!(
        "live feed running: {} source(s), {} required; each cycle: careerbrew work live cycle\n",
        sources.len(),
        sources
            .iter()
            .filter(|source| truthy(field(source, "required")))
            .count()
    );
    for source in &sources {
        let where_ = if text(field(source, "adapter")) == "file" {
            format!("inbox {}", text(field(source, "inbox")))
        } else {
            format!("connector {}", text(field(source, "connector")))
        };
        let mut pull = String::new();
        if show {
            if let Some(value) = field(source, "pull").filter(|value| truthy(Some(value))) {
                pull = format!("; pull {}", crate::compact(value)?);
            }
        }
        out.push_str(&format!(
            "  {:<10} {:<8} {}  {}; since {}{pull}  ({})\n",
            text(field(source, "name")),
            text(field(source, "kind")),
            if truthy(field(source, "required")) {
                "required"
            } else {
                "optional"
            },
            where_,
            text(field(source, "since")).pipe_empty("the start"),
            text(field(source, "origin"))
        ));
    }
    if !show
        && sources.iter().any(|source| {
            !field(source, "pull")
                .and_then(Value::as_object)
                .is_none_or(serde_json::Map::is_empty)
        })
    {
        out.push_str("pull hosts and channels hidden: stdout is not a terminal and no plugin policy allows agents to read business data\n");
    }
    Ok(out)
}

pub fn live_cycle(root: &Path) -> Value {
    match live::cycle(root, false) {
        Ok(rec) => match live::sources(root) {
            Ok(sources) => {
                let (exit, out) = cycle_output(&rec, &sources);
                invocation(exit, out)
            }
            Err(error) => invocation(2, format!("error: {}\n", error.message)),
        },
        Err(error) => invocation(2, format!("error: {}\n", error.message)),
    }
}

pub fn cycle_output(rec: &Value, sources: &[Value]) -> (i32, String) {
    cycle_output_with_view(rec, sources, false, &[])
}

pub fn cycle_output_with_view(
    rec: &Value,
    sources: &[Value],
    show: bool,
    feed_rows: &[Value],
) -> (i32, String) {
    let stored = rec["sources"]
        .as_object()
        .into_iter()
        .flat_map(|rows| rows.values())
        .map(|row| {
            row["new"].as_i64().unwrap_or_default() + row["updated"].as_i64().unwrap_or_default()
        })
        .sum::<i64>();
    let counts = &rec["counts"];
    let verdicts = live::VERDICTS
        .iter()
        .filter(|verdict| counts[**verdict].as_i64().unwrap_or_default() > 0)
        .map(|verdict| {
            format!(
                "{verdict}={}",
                counts[*verdict].as_i64().unwrap_or_default()
            )
        })
        .collect::<Vec<_>>()
        .join(", ");
    let mut out = format!(
        "cycle {} {}: {stored} event(s) stored; verdicts: {}\n",
        rec["n"].as_i64().unwrap_or_default(),
        text(field(rec, "status")),
        if verdicts.is_empty() {
            "none".into()
        } else {
            verdicts
        }
    );
    for source in sources {
        let name = text(field(source, "name"));
        let row = &rec["sources"][&name];
        let error_kind = text(field(row, "error_kind"));
        let error = if show || matches!(error_kind.as_str(), "LiveError" | "FeedError") {
            text(field(row, "error"))
        } else {
            format!("{error_kind} (details hidden: stdout is not a terminal)")
        };
        let state = if !text(field(row, "error")).is_empty() {
            format!("error: {error}")
        } else if truthy(field(row, "pulled")) {
            format!(
                "{} item(s), {} new, {} updated, {} skipped",
                row["items"].as_i64().unwrap_or_default(),
                row["new"].as_i64().unwrap_or_default(),
                row["updated"].as_i64().unwrap_or_default(),
                row["skipped"].as_i64().unwrap_or_default()
            )
        } else if truthy(field(row, "unchanged")) {
            "no new intake".into()
        } else {
            "no fresh reply".into()
        };
        out.push_str(&format!(
            "  {name:<10} {state}; {}{}\n",
            text(field(row, "health")),
            if truthy(field(row, "unchanged")) {
                "; unchanged"
            } else {
                ""
            }
        ));
    }
    for (index, followup) in rec["followups"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
    {
        let mut title = String::new();
        if show {
            if let Some(row) = feed_rows
                .iter()
                .rev()
                .find(|row| row["id"] == followup["id"])
            {
                title = format!("  ({})", text(field(row, "title")));
            }
        }
        out.push_str(&format!(
            "  event {:<3} {:<13} {:<8} {}: {}{title}\n",
            index + 1,
            text(field(followup, "class")),
            text(field(followup, "verdict")),
            text(field(followup, "source")),
            followup["actions"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|action| text(Some(action)))
                .collect::<Vec<_>>()
                .join("; ")
        ));
    }
    for goal in rec["goals"].as_array().into_iter().flatten() {
        out.push_str(&format!("  {}\n", listen::goal_line(goal, show)));
    }
    if rec.get("standup").is_some() {
        out.push_str(&format!("  {}\n", live::standup_line(&rec["standup"])));
    }
    for source in rec["not_stored"].as_array().into_iter().flatten() {
        out.push_str(&format!(
            "not_stored  {}: a required source is not healthy; the cycle failed\n",
            text(Some(source))
        ));
    }
    for (index, action) in rec["actions"].as_array().into_iter().flatten().enumerate() {
        out.push_str(&format!("next {}. {}\n", index + 1, text(Some(action))));
    }
    (
        i32::from(
            rec["status"] == "failed"
                || rec["not_stored"]
                    .as_array()
                    .is_some_and(|sources| !sources.is_empty()),
        ),
        out,
    )
}

fn status_repr(value: &Canon) -> String {
    match value {
        Canon::Str(s) => careerbrew_policy::approvals::py_repr(s),
        Canon::List(items) => format!(
            "[{}]",
            items.iter().map(status_repr).collect::<Vec<_>>().join(", ")
        ),
        Canon::Map(pairs) => format!(
            "{{{}}}",
            pairs
                .iter()
                .map(|(k, v)| format!("{}: {}", status_repr(k), status_repr(v)))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        Canon::Float(n) => careerbrew_vault::json_yaml::python_json_float(*n),
        _ => careerbrew_setup::cli::python_repr(&careerbrew_setup::value::from_canon(value)),
    }
}

fn status_text(value: &Canon) -> String {
    match value {
        Canon::Str(s) => s.clone(),
        _ => status_repr(value),
    }
}

pub fn live_status(root: &Path, json_output: bool) -> Value {
    live_status_with_labels(root, json_output, str::to_owned)
}

/// The CLI supplies the web vocabulary without making live depend on web.
pub fn live_status_with_labels(root: &Path, json_output: bool, label: fn(&str) -> String) -> Value {
    match live::status_with_record(root) {
        Ok((state, record)) => {
            if json_output {
                let canon = careerbrew_setup::value::to_canon(&state);
                return match careerbrew_vault::json_yaml::json_write(&canon) {
                    Ok(text) => invocation(0, text + "\n"),
                    Err(_) => invocation(2, "error: cannot render status\n".into()),
                };
            }
            let last = canon_field(&record, "last").unwrap_or(&Canon::Null);
            let mut out = format!(
                "live feed: {}; {} cycle(s)",
                if truthy(field(&state, "running")) {
                    "running"
                } else {
                    "stopped"
                },
                canon_field(&record, "cycles").map_or_else(|| "0".into(), status_text)
            );
            if truthy(field(&state, "last")) {
                let show = |key: &str| status_text(canon_field(last, key).unwrap_or(&Canon::Null));
                out.push_str(&format!(
                    "; last {} {} at {}",
                    show("n"),
                    show("status"),
                    show("at")
                ));
            }
            out.push('\n');
            let health = &state["health"];
            out.push_str(&format!(
                "source health: {}; {} of {} required source(s); {} coverage\n",
                text(field(health, "status")),
                health["healthy"].as_i64().unwrap_or_default(),
                health["required"].as_i64().unwrap_or_default(),
                text(field(health, "mode"))
            ));
            for command in health["commands"].as_array().into_iter().flatten() {
                out.push_str(&format!("  fix: {}\n", text(Some(command))));
            }
            if truthy(field(&state["last"], "not_stored")) {
                let names: Vec<String> = match canon_field(last, "not_stored") {
                    Some(Canon::Map(pairs)) => {
                        pairs.iter().map(|(key, _)| status_text(key)).collect()
                    }
                    Some(Canon::List(items)) => items.iter().map(status_text).collect(),
                    Some(Canon::Str(s)) => s.chars().map(|c| c.to_string()).collect(),
                    _ => Vec::new(),
                };
                out.push_str(&format!(
                    "  {}: {}\n",
                    label("not_stored"),
                    names.join(", ")
                ));
            }
            for source in state["sources"].as_array().into_iter().flatten() {
                out.push_str(&format!(
                    "  {:<10} {:<8} {}  {}; since {}; last cycle {}  ({})\n",
                    text(field(source, "name")),
                    text(field(source, "kind")),
                    if truthy(field(source, "required")) {
                        "required"
                    } else {
                        "optional"
                    },
                    text(field(source, "adapter")),
                    if truthy(field(source, "since")) {
                        canon_field(&record, "cursors")
                            .and_then(|rows| canon_field(rows, &text(field(source, "name"))))
                            .map(status_text)
                            .unwrap_or_default()
                    } else {
                        "-".into()
                    },
                    if truthy(field(source, "last_stored")) {
                        "stored"
                    } else {
                        "stored nothing"
                    },
                    text(field(source, "origin"))
                ));
            }
            if state["sources"].as_array().is_none_or(Vec::is_empty)
                && text(field(health, "status")) == "missing"
            {
                out.push_str("no live sources: careerbrew work live start --sources <file.yaml> (or a plugin with live sources)\n");
            }
            for (index, action) in state["actions"]
                .as_array()
                .into_iter()
                .flatten()
                .enumerate()
            {
                out.push_str(&format!("next {}. {}\n", index + 1, text(Some(action))));
            }
            invocation(0, out)
        }
        Err(error) => invocation(2, format!("error: {}\n", error.message)),
    }
}

pub fn live_stop(root: &Path) -> Value {
    match live::stop(root) {
        Ok(result) => invocation(
            0,
            if truthy(field(&result, "was_running")) {
                format!("live feed stopped after {} cycle(s); cursors kept, so the next start continues\n", result["cycles"].as_i64().unwrap_or_default())
            } else {
                "the live feed was not running\n".into()
            },
        ),
        Err(error) => invocation(2, format!("error: {}\n", error.message)),
    }
}

trait PipeEmpty {
    fn pipe_empty(self, default: &str) -> String;
}
impl PipeEmpty for String {
    fn pipe_empty(self, default: &str) -> String {
        if self.is_empty() {
            default.into()
        } else {
            self
        }
    }
}

pub enum ReviewDraft {
    Hidden,
    Redacted,
    Terminal,
}

pub fn review_ask(root: &Path, url: &str, extra: &[String], check: Option<&Path>) -> Value {
    review_ask_with_view(
        root,
        url,
        extra,
        check.map(read_plain),
        ReviewDraft::Hidden,
        &[],
    )
}

pub fn review_ask_with_view(
    root: &Path,
    url: &str,
    extra: &[String],
    check: Option<crate::Result<String>>,
    draft: ReviewDraft,
    terms: &[String],
) -> Value {
    let say = |line: String| {
        let line = line.strip_suffix('\n').unwrap_or(&line);
        format!("{}\n", careerbrew_policy::outputs::redact(line, terms))
    };
    // A refused link is echoed cut at 80: hide a term on that cut first.
    let hidden;
    let url = if review::parse_url(url).is_err() {
        hidden = careerbrew_policy::outputs::cut(url, 80, terms);
        hidden.as_str()
    } else {
        url
    };
    let result = if let Some(check) = check {
        check.and_then(|text| review::check_pr(root, url, &text)).map(|result| {
            if !truthy(field(&result, "ok")) {
                return invocation(1, say(format!("refused: the draft names {} person(s) and {} group handle(s); this PR needs {} named people (group handles do not count) (breaks US-90)", result["people"].as_i64().unwrap_or_default(), result["groups"].as_i64().unwrap_or_default(), result["needed"].as_i64().unwrap_or_default())));
            }
            invocation(0, say(format!("ok: the draft names {} person(s) for {} required approvals", result["people"].as_i64().unwrap_or_default(), result["needed"].as_i64().unwrap_or_default())))
        })
    } else {
        review::build(root, url, extra).map(|result| {
            let source = if text(field(&result, "source")) != "unknown" {
                format!("{} required by {}", result["required"].as_i64().unwrap_or_default(), text(field(&result, "source")))
            } else {
                "required count unreadable".into()
            };
            let people = result["people"].as_array().map_or(0, Vec::len);
            let needed = result["needed"].as_i64().unwrap_or_default();
            let status = text(field(&result, "status"));
            let cut = if truthy(field(&result, "files_cut")) { " read; the list is cut" } else { "" };
            let mut out = say(format!("review ask: {status}; needs {needed} approvals ({source}; never fewer than {}); names {people} person(s); {} group handle(s) not counted; {} changed file(s){cut}", review::MIN_PEOPLE, result["groups"].as_array().map_or(0, Vec::len), result["files"].as_i64().unwrap_or_default()));
            if status == "short" {
                out.push_str(&say(format!("refused: {} more person(s) needed (fix: add --reviewer <login> per person) (breaks US-90)", needed - people as i64)));
            }
            match draft {
                ReviewDraft::Redacted => out.push_str(&say(text(field(&result, "text")))),
                ReviewDraft::Terminal => out.push_str(&text(field(&result, "text"))),
                ReviewDraft::Hidden => out.push_str(&say("draft hidden: stdout is not a terminal and no plugin policy allows agents to read business data".into())),
            }
            invocation(i32::from(status != "ready"), out)
        })
    };
    result.unwrap_or_else(|error| {
        invocation(2, say(format!("error: {} (breaks US-90)", error.message)))
    })
}

pub fn notify_check(root: &Path, wait: bool) -> Value {
    match notify::run(root, wait, None) {
        Ok(result) => {
            if !truthy(field(&result, "enabled")) {
                return invocation(0, "notifications are off: turn them on with careerbrew config set notify_events true (careerbrew notify status shows the rules)\n".into());
            }
            let state = notify::status(root).unwrap_or_else(|_| json!({}));
            let batched = result["batched"].as_i64().unwrap_or_default();
            let reason = match text(field(&result, "reason")).as_str() {
                "sent" => format!("1 pop-up ({batched} together)"),
                "scheduled" => format!("1 pop-up scheduled ({batched} together); delivery is not yet confirmed"),
                "not_sent" => "pop-up not sent; check the Notifications view".into(),
                "quiet" => format!("no pop-up: quiet hours ({}); {batched} arrive together after them", text(field(&state, "quiet_hours"))),
                "cap" => format!("no pop-up: the daily cap ({}) is reached; {batched} wait in the Notifications view", state["daily_cap"].as_i64().unwrap_or_default()),
                "batch" => format!("no pop-up yet: {batched} arrive with the next one (notify_batch_minutes)"),
                "off" => format!("no pop-up ({}); {batched} wait in the Notifications view", text(field(&state, "backend_note")).split(';').next().unwrap_or("")),
                _ => "nothing new to pop up".into(),
            };
            invocation(
                0,
                format!(
                    "checked: {} new, {} open; {reason}\n",
                    result["new"].as_i64().unwrap_or_default(),
                    result["open"].as_i64().unwrap_or_default()
                ),
            )
        }
        Err(error) => invocation(2, format!("error: {}\n", error.message)),
    }
}

pub fn notify_list(root: &Path, show: bool, all: bool) -> Value {
    match notify::view(root) {
        Ok(view) => {
            let state = &view["status"];
            let rows = view["items"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|row| all || notify::OPEN.contains(&text(field(row, "status")).as_str()))
                .collect::<Vec<_>>();
            let mut out = format!(
                "notifications: {} open ({} unread), {}\n",
                state["open"].as_i64().unwrap_or_default(),
                state["unread"].as_i64().unwrap_or_default(),
                if truthy(field(state, "enabled")) {
                    "on"
                } else {
                    "off"
                }
            );
            if show {
                out.push_str("titles hidden: stdout is not a terminal and no plugin policy allows agents to read business data\n");
            }
            for row in rows {
                out.push_str(&format!(
                    "- {} [{}] p{} {}",
                    text(field(row, "id")),
                    text(field(row, "status")),
                    row["priority"].as_i64().unwrap_or_default(),
                    text(field(row, "headline"))
                ));
                if row["count"].as_i64().unwrap_or_default() > 1 {
                    out.push_str(&format!(
                        " ({}x)",
                        row["count"].as_i64().unwrap_or_default()
                    ));
                }
                out.push('\n');
                out.push_str(&format!(
                    "    why: {}. next: {}. act: careerbrew notify act {} {}\n",
                    text(field(row, "why")),
                    text(field(row, "next")),
                    text(field(row, "id")),
                    if row["actions"].as_array().is_none_or(Vec::is_empty) {
                        "read".into()
                    } else {
                        row["actions"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .map(|value| text(Some(value)))
                            .collect::<Vec<_>>()
                            .join("|")
                    }
                ));
            }
            if view["items"].as_array().is_none_or(Vec::is_empty)
                && !truthy(field(state, "enabled"))
            {
                out.push_str("nothing open: careerbrew config set notify_events true turns notifications on\n");
            }
            invocation(0, out)
        }
        Err(error) => invocation(2, format!("error: {}\n", error.message)),
    }
}

pub fn notify_status(root: &Path) -> Value {
    match notify::status(root) {
        Ok(state) => {
            let quiet = text(field(&state, "quiet_hours"));
            let mut out = format!(
                "notifications: {}\n",
                if truthy(field(&state, "enabled")) {
                    "on"
                } else {
                    "off (opt in: careerbrew config set notify_events true)"
                }
            );
            out.push_str(&format!(
                "pop-ups: {}\n",
                text(field(&state, "backend_note"))
            ));
            out.push_str(&format!("rules: priority >= {} (5 a page on you, 4 a DM or review request, 3 a mention, important mail, or suggestion), quiet hours {}{}, cap {} a day ({} today), batch {} min, snooze {} min\n", state["min_priority"].as_i64().unwrap_or_default(), if quiet.is_empty() { "none".into() } else { quiet }, if truthy(field(&state, "quiet_now")) { " (now)" } else { "" }, state["daily_cap"].as_i64().unwrap_or_default(), state["sent_today"].as_i64().unwrap_or_default(), state["batch_minutes"].as_i64().unwrap_or_default(), state["snooze_minutes"].as_i64().unwrap_or_default()));
            out.push_str(&format!("open: {} ({} unread): careerbrew notify list, or the web app's Notifications view\n", state["open"].as_i64().unwrap_or_default(), state["unread"].as_i64().unwrap_or_default()));
            invocation(0, out)
        }
        Err(error) => invocation(2, format!("error: {}\n", error.message)),
    }
}

pub fn notify_act(root: &Path, id: &str, action: &str) -> Value {
    match notify::act(root, id, action, "cli", None) {
        Ok(row) => {
            let mut out = format!("{id}: {}", text(field(&row, "status")));
            if text(field(&row, "status")) == "snoozed" {
                out.push_str(&format!(
                    " until {}",
                    careerbrew_sessions::sessions::clock_of(&text(field(&row, "snooze_until")))
                ));
            }
            if text(field(&row, "kind")) == "suggestion" && ["accept", "dismiss"].contains(&action)
            {
                out.push_str(" (the suggestion is decided in the inbox too)");
            }
            out.push('\n');
            invocation(0, out)
        }
        Err(error) => invocation(2, format!("error: {}\n", error.message)),
    }
}

pub fn notify_open(root: &Path, id: &str) -> Value {
    if !id.is_empty() {
        if let Err(error) = notify::act(root, id, "read", "cli", None) {
            return invocation(2, format!("error: {}\n", error.message));
        }
    }
    let view = if id.is_empty() {
        "notifications".to_owned()
    } else {
        format!("notifications/{id}")
    };
    invocation(0, format!("opened the web app in your browser: #/{view}\n"))
}

pub fn invocation_json(value: Value) -> Result<String> {
    Ok(invocation(
        0,
        careerbrew_vault::json_yaml::json_write(&careerbrew_setup::value::to_canon(&value))
            .map_err(|_| crate::error("ValueError", "cannot render JSON"))?
            + "\n",
    )
    .to_string())
}
