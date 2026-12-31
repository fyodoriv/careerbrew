//! Interpret saved overrides before the first side effect. Repair commands
//! read the original document. A command only validates its own inputs.
use super::{rust28c::damaged_stop, Ctx, Outcome, Parsed};
use careerbrew_day::inbox::truthy;
use careerbrew_vault::{canon::Canon, damaged, settings::View};

const PLAN: &str = "timezone selected_team work_start work_end work_days run_pages ladder target_level project_priority";
const STEPS: &str = "selected_team work_steps work_step_timeout work_slow_percent";
const WRAP: &str = "work_end work_wrap_minutes";
const REPORT: &str = "pm_send_via pm_email pm_slack pm_report_title";
const INBOX: &str = "selected_team ladder target_level project_priority questions_per_day inbox_group_min inbox_expire_done";
const NOTIFY: &str = "selected_team notify_events notify_min_priority notify_quiet_hours notify_daily_cap notify_batch_minutes notify_snooze_minutes notify_backend";
const AGENTS: &str = "agent_keep_days agent_quiet_minutes";
const LIVE: &str = "feed_tool_sources live_source_max_age_minutes";

// Declare inputs by operation. The parser and repair for a key are shared.
fn inputs(ctx: &Ctx, name: &str, args: &Parsed) -> &'static [&'static str] {
    match name {
        "day.plan" | "day.next" | "work.focus" => &[PLAN],
        // A requested log is rebuilt only if there is no saved copy.
        "day.log"
            if args.flag("list")
                || args
                    .text("date")
                    .and_then(super::rust16::iso_date)
                    .is_some_and(|date| ctx.root.join(format!("day/log-{date}.md")).exists()) =>
        {
            &[]
        }
        "day.log" => &[PLAN],
        "day.pm-grade" | "day.send" => &[PLAN, REPORT],
        "day.inbox" => &[INBOX],
        "day.history" => &[STEPS, WRAP, "work_checkouts"],
        "day.question.add" => &["work_steps work_step_timeout work_slow_percent", WRAP, "work_checkouts"],
        "day.question.check-text" | "day.question.due" | "day.question.recheck" | "day.question.stamp" => &["timezone"],
        "day.end" => &[STEPS, WRAP, PLAN, REPORT, "agent_keep_days work_checkouts"],
        "day.loop" if args.text("action") == Some("end") => &["agent_keep_days"],
        "day.loop" if matches!(args.text("action"), Some("pass" | "run" | "catch-up")) => {
            &[STEPS, WRAP, "work_days"]
        }
        "day.start" if args.flag("fix") || args.flag("force") && !args.flag("update_only") => &[],
        "day.start" if args.flag("update_only") => &["work_checkouts work_steps"],
        "day.start" if ctx.root.join("work/sessions.json").exists() => &[STEPS, WRAP, AGENTS, "work_checkouts work_signin_probe"],
        "day.start" => &[STEPS, WRAP, "work_checkouts work_signin_probe"],
        "day.run" | "day.check" | "day.render" | "day.update" => &[STEPS, WRAP, "work_checkouts run_pages"],
        "day.wrap" => &[WRAP],
        "day.watch" if args.text("action") == Some("once") => &[PLAN, INBOX, NOTIFY, REPORT, "jobs_scan_daily metrics_share project_memory_sync"],
        "start" if args.flag("no_refresh") => &[PLAN, "start_watch start_web serve_port"],
        "start" => &[
            PLAN,
            INBOX,
            NOTIFY,
            REPORT,
            "start_watch start_web serve_port jobs_scan_daily metrics_share project_memory_sync",
        ],
        "notify.status" => &[NOTIFY],
        "notify.check" | "notify.list" => &[NOTIFY, "project_priority"],
        "ops.status" => &["jobs_scan_daily timezone"],
        "work.chat" => &["work_chat_limit"],
        "work.standup" => &["selected_team project_priority standup_days standup_time standup_tz standup_window standup_minutes standup_proof_minutes standup_me"],
        "work.priority.set" | "work.priority.show" | "work.priority.remove" => &["selected_team project_priority"],
        "work.team.feed" => &["selected_team project_priority timezone"],
        "work.agent.show" => &[AGENTS],
        "work.session.list" if args.flag("json") => &[AGENTS, "work_session_cap"],
        "work.session.list" => &[AGENTS],
        "work.session.ask" => &["operator_sends_drafts"],
        "work.claim.take" if args.text("resource").is_some_and(|r| super::rust10::work::resource(r, &[]).is_err()) => &[],
        "work.claim.take" | "draft.replace" if args.text("session").is_some_and(|s| !s.is_empty()) => &["agent_keep_days work_claim_minutes"],
        "work.claim.list" | "work.agent.event" => &["agent_keep_days"],
        "work.collect" => &["run_pages project_memory_sync"],
        "work.project.sync" => &["project_memory_sync"],
        "work.live.status" | "work.feed.cycle" => &[LIVE],
        "work.gaps" | "ladder.levels" => &["selected_team ladder target_level"],
        "work.plan" => &["selected_team ladder target_level project_priority"],
        "work.promo" => &["selected_team ladder target_level pro_data_url"],
        "indie.run" if super::rust19::corporate(ctx) == Some(true) => &[],
        "indie.run" => &["run_pages work_session_cap indie_roots indie_repos indie_session_model indie_session_effort"],
        "indie.review" => &["run_pages indie_agent_time_command"],
        "interview" => &["pro_data_url"],
        "machine.ready" => &["selected_team run_pages ladder target_level"],
        "jobs.plan" | "jobs.profession" | "jobs.week" | "plugin.new" => &["run_pages"],
        "drill.next" | "drill.session" => &["selected_team target_level"],
        "checklist" | "jobs.strategy" | "drill.progress" => &["run_pages"],
        "config.show" => &["selected_team"],
        "checkup" => &["run_pages"],
        _ => &[],
    }
}

// Decide fallback on the YAML value. str(0) and str([]) are both nonempty.
fn text(value: &Canon, fallback: Option<&str>) -> Option<Canon> {
    if let Some(default) = fallback.filter(|_| !truthy(value)) {
        return Some(Canon::Str(default.into()));
    }
    careerbrew_day::py_str_ordered(value).map(Canon::Str)
}

// Do not turn a saved yes/no into a count. For numbers int() truncates
// toward zero, while decimal text must contain a whole number.
fn integer(value: &Canon) -> Option<Canon> {
    let n = match value {
        Canon::Int(n) => return Some(Canon::Int(n.clone())),
        Canon::Str(s) => careerbrew_projects::views::int_text(s)?,
        Canon::Float(f) if f.is_finite() => format!("{:.0}", f.trunc()).parse::<i64>().ok()?,
        _ => return None,
    };
    Some(Canon::Int(n.into()))
}

fn iso_time(value: &Canon) -> Option<Canon> {
    let raw = careerbrew_day::py_str_ordered(value)?;
    let clock = raw.strip_prefix('T').unwrap_or(&raw);
    // datetime.combine uses the schedule zone, discarding a time's offset.
    let (at, _) = careerbrew_vault::clock::parse(&format!("2000-01-01T{clock}")).ok()?;
    let time = at.time().to_string();
    Some(Canon::Str(
        time.strip_suffix(":00").unwrap_or(&time).to_owned(),
    ))
}

fn hour(value: &Canon) -> Option<Canon> {
    let Canon::Str(s) = value else { return None };
    let (h, m) = careerbrew_day::watch::python_hour(s)?;
    Some(Canon::Str(format!("{h:02}:{m:02}")))
}

fn sequence(value: &Canon) -> Option<Canon> {
    if !truthy(value) {
        return Some(Canon::List(vec![]));
    }
    Some(match value {
        Canon::Str(s) => Canon::List(s.chars().map(|c| Canon::Str(c.to_string())).collect()),
        Canon::Map(pairs) => Canon::List(pairs.iter().map(|(k, _)| k.clone()).collect()),
        Canon::List(_) => value.clone(),
        _ => return None,
    })
}

fn zone(value: &Canon) -> Option<Canon> {
    let Canon::Str(name) = text(value, Some(""))? else {
        return None;
    };
    (name.is_empty() || careerbrew_career::when::zone(&name).is_ok()).then_some(Canon::Str(name))
}

fn quiet_range(value: &Canon) -> bool {
    let Canon::Str(text) = value else {
        return false;
    };
    text.split_once('-').is_some_and(|(a, b)| {
        careerbrew_day::watch::python_hour(a).is_some()
            && careerbrew_day::watch::python_hour(b).is_some()
    })
}

fn standup_days(value: &Canon) -> Option<Canon> {
    let Canon::List(days) = sequence(value)? else {
        return None;
    };
    days.iter()
        .map(integer)
        .collect::<Option<Vec<_>>>()
        .map(Canon::List)
}

// Use the same normalized steps and first-declaration rule as the day plan.
// When discovery fails, leave the error to the step reader.
fn declared(ctx: &Ctx, pairs: &[(Canon, Canon)]) -> Option<Vec<serde_json::Value>> {
    let configured = pairs
        .iter()
        .find_map(|(k, v)| {
            matches!(k, Canon::Str(key) if key == "work_steps")
                .then(|| careerbrew_setup::value::from_canon(v))
        })
        .unwrap_or_default();
    let plugins = super::rust15::plugin_steps(&super::rust15::plan_plugins(ctx)?);
    // Null distinguishes a missing timeout from a step's own limit.
    careerbrew_workday::steps::declared(&ctx.root, &configured, &plugins, serde_json::Value::Null)
        .ok()
}

fn browser_step(steps: &[serde_json::Value]) -> bool {
    steps.iter().any(|step| {
        step["uses"].as_array().is_some_and(|uses| {
            uses.iter()
                .any(|u| u.as_str().is_some_and(|s| s.starts_with("browser:")))
        })
    })
}

fn compares_timeout(ctx: &Ctx, steps: &[serde_json::Value]) -> bool {
    let names = steps
        .iter()
        .filter(|s| s["long_running"] != true && s["timeout"].is_null())
        .filter_map(|s| s["step"].as_str().map(str::to_owned))
        .collect::<Vec<_>>();
    careerbrew_workday::status::rows(&ctx.root, &names, careerbrew_workday::today()).is_ok_and(
        |rows| {
            rows.iter().any(|row| {
                row["status"] == "running" && row["started"].as_str().is_some_and(|s| !s.is_empty())
            })
        },
    )
}

/// Make a temporary read view only when YAML changed a value's type.
/// Editors still compare and rewrite the original mapping under lock.
pub(super) fn prepare(ctx: &Ctx, name: &str, args: &Parsed) -> Result<Option<View>, Outcome> {
    // The brief invokes day.run directly. Include its command-specific
    // conversions as well as its input list, except for the static rollback.
    let name = match name {
        "work.brief" if super::work_brief::legacy() => return Ok(None),
        "work.brief" => "day.run",
        other => other,
    };
    let groups = inputs(ctx, name, args);
    if groups.is_empty() {
        return Ok(None);
    }
    let Ok(vault) = careerbrew_vault::transfer::Context::from_env() else {
        return Ok(None);
    };
    let path = ctx.root.join("settings.yaml");
    let Ok(Some((bytes, sealed))) = vault.store().read_record(&path, false) else {
        return Ok(None);
    };
    let Ok(original) = String::from_utf8(bytes) else {
        return Ok(None);
    };
    let Ok(Canon::Map(mut pairs)) = careerbrew_vault::json_yaml::yaml_read(&original) else {
        return Ok(None);
    };
    let reads = |key: &str| {
        groups
            .iter()
            .any(|group| group.split_ascii_whitespace().any(|k| k == key))
    };
    // Normalize before deciding whether to validate notification inputs.
    // Generic flag conversion below would otherwise turn quoted false on.
    let mut changed = false;
    for (field, value) in &mut pairs {
        let Canon::Str(key) = field else { continue };
        if let Some(name) = careerbrew_vault::settings::opt_in_key(key).filter(|k| reads(k)) {
            let enabled = careerbrew_vault::settings::saved_opt_in(name, Some(value));
            changed |= !matches!(value, Canon::Bool(_));
            *value = Canon::Bool(enabled);
        }
    }
    let updating = name == "day.start" && args.flag("update_only");
    let web = name != "start"
        || (!args.flag("no_web")
            && !pairs
                .iter()
                .any(|(k, v)| matches!(k,Canon::Str(s) if s=="start_web") && !truthy(v)));
    let enabled = |key: &str| {
        pairs
            .iter()
            .any(|(k, v)| matches!(k, Canon::Str(s) if s == key) && truthy(v))
    };
    let steps = std::cell::LazyCell::new(|| declared(ctx, &pairs).unwrap_or_default());
    let needs_probe =
        name == "day.start" && !updating && enabled("work_signin_probe") && browser_step(&steps);
    let skip_timeout = reads("work_step_timeout")
        && !matches!(name, "day.run" | "day.loop")
        && pairs.iter().any(|(k, v)| {
            matches!(k, Canon::Str(s) if s == "work_step_timeout") && !matches!(v, Canon::Int(_))
        })
        && !compares_timeout(ctx, &steps);
    drop(steps);
    let direct_tools = enabled("feed_tool_sources");
    let enabled_notifications = enabled("notify_events");
    let ranks = reads("project_priority") && (name != "notify.check" || enabled_notifications);
    let mut values = Vec::with_capacity(pairs.len());
    for (index, (field, value)) in pairs.into_iter().enumerate() {
        let Canon::Str(key) = &field else {
            return Ok(None);
        };
        if name == "config.show" && key != "selected_team" {
            values.push((field, value));
            continue;
        }
        // Source discovery tolerates invalid work_steps and retries next time.
        // Keep the team that selects steps, without scheduling restrictions.
        let updates = [
            "work_checkouts",
            "day_branch_return",
            "day_recommended_items",
            "day_install_recommended",
            "work_gate_seconds",
        ];
        if updating && !updates.contains(&key.as_str()) {
            if key == "work_steps" || (key == "selected_team" && matches!(value, Canon::Str(_))) {
                values.push((field, value));
            } else {
                changed = true;
            }
            continue;
        }
        if (key == "work_signin_probe" && !needs_probe && name == "day.start")
            || (key == "project_priority" && !ranks && name.starts_with("notify."))
            || (key == "notify_quiet_hours" && name == "notify.check" && !enabled_notifications)
            || (key == "ladder"
                && matches!(name, "work.gaps" | "work.promo" | "work.plan")
                && args.text("ladder").is_some_and(|v| !v.is_empty()))
            || (key == "agent_keep_days"
                && matches!(name, "draft.replace" | "work.claim.take")
                && !ctx.root.join("work/sessions.json").exists())
            || (name == "start" && key == "start_watch" && args.flag("no_watch"))
            || (name == "work.claim.take"
                && key == "work_claim_minutes"
                && args.int("minutes").is_some())
            || (name == "work.live.status"
                && key == "live_source_max_age_minutes"
                && !direct_tools
                && !ctx.root.join("work/feed/direct-cycle.json").exists()
                && !ctx.root.join("work/live-sources.yaml").exists()
                && !ctx.root.join("work/live").exists()
                && !ctx.root.join("work/sources.yaml").exists()
                && !ctx.plugins_present())
            || !web && matches!(key.as_str(), "serve_port" | "web_server")
        {
            changed = true;
            continue;
        }
        let used = reads(key);
        let invalid = |what: &str, example: &str| {
            let line = damaged::line_of(&original, "yaml", &[key]).unwrap_or(1);
            let place = if sealed {
                format!("item {}, key {key}", index + 1)
            } else {
                format!("line {line}")
            };
            damaged_stop(damaged::message(
                "settings.yaml",
                &place,
                &format!("{key} must be {what}"),
                &format!("careerbrew config set {key} {example}"),
            ))
        };
        use careerbrew_purevec::SettingType::*;
        let kind = careerbrew_purevec::setting_type(key);
        let new = match (key.as_str(), kind, &value) {
            // These readers own the conversion, including the order of refusals.
            ("questions_per_day", _, _) if name == "day.inbox" => Some(value.clone()),
            ("work_session_cap", _, Canon::Str(s)) if name == "indie.run" && !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphabetic()) => Some(value.clone()),
            ("live_source_max_age_minutes", _, _) if name == "work.live.status" => Some(value.clone()),
            ("serve_port", _, Canon::Str(s)) if careerbrew_projects::views::int_text(s).is_some() => Some(value.clone()),
            (_, Some(Number { example, .. }), Canon::Str(s)) if name == "notify.status" && used && careerbrew_projects::views::int_text(s).is_none() => {
                return Err(super::rust14::cli_error(
                    ctx,
                    name,
                    "valueerror",
                    &format!("{key} in settings.yaml must be a whole number (fix: careerbrew config set {key} {example})"),
                ));
            }
            ("work_step_timeout", _, _) if name == "day.run" => Some(value.clone()),
            ("work_step_timeout", _, _) if skip_timeout => None,
            ("work_session_cap", _, _) if name == "work.session.list" && !args.flag("json") => Some(value.clone()),
            ("work_signin_probe", _, v) if name == "day.run" && !matches!(v, Canon::Str(_)) => text(v, Some("")),
            ("web_server", _, _) if name == "start" => None,
            ("indie_agent_time_command" | "pm_slack" | "pro_data_url", _, v) if used => text(v, Some("")),
            ("standup_window", _, v) if used => text(v, Some("previous-day")),
            ("indie_roots" | "indie_repos" | "indie_session_model" | "indie_session_effort" | "notify_backend" | "target_level" | "pm_email" | "pm_report_title", _, v)
                if used =>
            {
                text(v, None)
            }
            // Ops names an unknown zone in the refusal ledger. Preserve that route for text.
            ("timezone", _, Canon::Str(_)) if name == "ops.status" => Some(value.clone()),
            ("timezone" | "standup_tz", _, v) if used => Some(zone(v).ok_or_else(|| invalid("an IANA time zone such as Europe/Berlin", "Europe/Berlin"))?),
            ("ladder", _, v) if matches!(name, "ladder.levels" | "machine.ready") => text(v, None),
            ("ladder", _, Canon::Map(_) | Canon::List(_)) if used => return Err(invalid("a ladder name", "generic-swe")),
            ("ladder", _, v) if used => text(v, None),
            ("standup_days", _, v) if used && !truthy(v) => {
                return Err(Outcome {
                    stdout: "error: no standup day is set (fix: careerbrew config set standup_days 0,1,2,3,4)\n".into(),
                    stderr: String::new(),
                    code: 2,
                    emit_event: false,
                })
            }
            ("standup_days", _, v) if used => {
                Some(standup_days(v).ok_or_else(|| invalid("weekday numbers 0-6 (Monday=0), comma-separated, for example 0,1,2,3,4", "0,1,2,3,4"))?)
            }
            ("work_days", _, Canon::Map(m)) if used && m.is_empty() => Some(Canon::List(vec![])),
            ("work_start" | "work_end" | "standup_time", _, v) if used => {
                let at = if key == "work_end" && !reads("work_start") { iso_time(v) } else { hour(v) };
                Some(at.ok_or_else(|| invalid("HH:MM, for example 09:00", r#""08:00""#))?)
            }
            ("selected_team", _, Canon::Str(_)) if !used && name.starts_with("day.question.") => None,
            ("selected_team", _, Canon::Null | Canon::Str(_)) => Some(value.clone()),
            ("selected_team", _, _) if used => {
                let command = if name == "config.show" { "config" } else { name };
                return Err(super::rust14::cli_error(ctx, command, "pluginerror", "invalid saved team (fix: select a team again)"));
            }
            ("selected_team", _, _) => None,
            (_, Some(Flag), v) if careerbrew_vault::settings::opt_in_key(key).is_some() => Some(v.clone()),
            (_, Some(Flag), v) if used => Some(Canon::Bool(truthy(v))),
            (_, Some(Flag), Canon::Int(n)) => Some(Canon::Bool(n != &0.into())),
            (_, Some(Number { low, high, example }), v) if used => {
                Some(integer(v).ok_or_else(|| invalid(&format!("a whole number from {low} to {high}"), &example.to_string()))?)
            }
            (_, Some(Number { .. }), Canon::Bool(_)) => None,
            ("work_start" | "work_end" | "standup_time", _, v) if !matches!(v, Canon::Str(_)) => None,
            ("work_days" | "standup_days", _, v) if !matches!(v, Canon::List(_) | Canon::Map(_)) => {
                if used {
                    return Err(invalid("weekday numbers 0-6 (Monday=0), comma-separated, for example 0,1,2,3,4", "0,1,2,3,4"));
                }
                None
            }
            ("work_steps", _, v) if used && !matches!(v, Canon::Null | Canon::List(_)) && !matches!(v,Canon::Str(s) if s.is_empty()) => {
                if name == "day.loop" {
                    return Err(invalid("a list of step names", "'/step-a,/step-b'"));
                }
                let story = match name {
                    "day.history" => "US-105",
                    "day.check" => "US-100",
                    "day.end" => "US-106",
                    "day.question.add" => "US-104",
                    _ => "US-94",
                };
                return Err(super::rust15::workday_fail("work_steps from settings must be a list of step names", story));
            }
            ("work_checkouts", _, v) if used && !truthy(v) => Some(Canon::List(Vec::new())),
            // A scalar path would refresh one directory per letter.
            ("work_checkouts", _, v) if used && !matches!(v, Canon::List(_)) => {
                let stop = invalid("a list containing careerbrew (its own checkout) or full paths such as ~/apps/notes", "careerbrew");
                // Validation stops before the update timer starts. Keep the
                // repair instruction in the stamped caller's JSON response.
                if updating && args.flag("json") && args.text("loaded_stamp").is_some() {
                    return Err(super::rust28b::start::work_update::unavailable(0.0, stop.stderr.trim()));
                }
                return Err(stop);
            }
            ("project_priority" | "standup_me", _, v) if used => Some(sequence(v).ok_or_else(|| invalid("a comma-separated list", "sample"))?),
            ("feed_tool_sources", _, Canon::Str(s)) if used && s.is_empty() => Some(Canon::List(vec![])),
            ("feed_tool_sources", _, Canon::Map(m)) if used && m.is_empty() => Some(Canon::List(vec![])),
            ("feed_tool_sources", _, v) if used && !matches!(v, Canon::List(_)) => return Err(invalid("glob=source, for example mcp__chat__*=chat", "'mcp__chat__*=chat'")),
            (_, Some(List), Canon::Str(_)) if !used => None,
            ("ladder" | "target_level" | "backup_targets", _, _) if name.starts_with("day.question.") && !used => None,
            ("timezone" | "pm_email" | "stt_command", _, Canon::Null) => Some(Canon::Str(String::new())),
            ("pm_send_via", _, v) if used && !matches!(v,Canon::Str(s) if s=="email") => Some(Canon::Str("slack".into())),
            ("work_signin_probe" | "notify_quiet_hours", _, v) if used && !truthy(v) => text(v, Some("")),
            ("work_signin_probe", _, v) if used && !matches!(v, Canon::Str(_)) => return Err(invalid("a command on one line", "''")),
            ("notify_quiet_hours", _, v) if used && !quiet_range(v) => return Err(invalid("HH:MM-HH:MM, for example 19:00-08:00", "19:00-08:00")),
            ("web_server", _, Canon::Int(_)) => None,
            (_, Some(Text), Canon::Int(n)) if used => Some(Canon::Str(n.to_string())),
            (_, Some(Text), Canon::Int(_)) => None,
            _ => Some(value.clone()),
        };
        changed |= new.as_ref() != Some(&value);
        if let Some(new) = new {
            values.push((field, new));
        }
    }
    Ok(changed.then_some(View {
        path,
        original,
        values: Canon::Map(values),
    }))
}
