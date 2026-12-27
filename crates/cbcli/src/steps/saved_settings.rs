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
const NOTIFY: &str = "notify_events notify_min_priority notify_quiet_hours notify_daily_cap notify_batch_minutes notify_snooze_minutes notify_backend project_priority";
const SESSIONS: &str = "agent_keep_days agent_quiet_minutes work_session_cap";
const LIVE: &str = "feed_tool_sources live_source_max_age_minutes";

// Declare inputs by operation. The parser and repair for a key are shared.
fn inputs(name: &str, args: &Parsed) -> &'static [&'static str] {
    match name {
        "day.plan" | "day.next" | "work.focus" => &[PLAN],
        "day.log" | "day.pm-grade" | "day.send" => &[PLAN, REPORT],
        "day.inbox" => &[INBOX],
        "day.history" => &[STEPS],
        "day.question.add" => &["work_steps work_step_timeout work_slow_percent", WRAP, "work_checkouts"],
        "day.question.check-text" | "day.question.recheck" | "day.question.stamp" => &["timezone"],
        "day.end" => &[STEPS, WRAP, PLAN, REPORT, SESSIONS],
        "day.start" if args.flag("fix") || args.flag("force") && !args.flag("update_only") => &[],
        "day.start" if args.flag("update_only") => &["work_checkouts work_steps"],
        "day.start" => &[STEPS, WRAP, "work_checkouts work_signin_probe run_pages"],
        "day.run" | "day.check" | "day.render" | "day.update" => &[STEPS, WRAP, "work_checkouts run_pages"],
        "day.wrap" => &[WRAP],
        "day.watch" if args.text("action") == Some("once") => &[PLAN, INBOX, NOTIFY, REPORT, "jobs_scan_daily metrics_share project_memory_sync"],
        "start" if args.flag("no_refresh") => &["run_pages start_watch start_web serve_port web_server"],
        "start" => &[
            PLAN,
            INBOX,
            NOTIFY,
            REPORT,
            "start_watch start_web serve_port web_server jobs_scan_daily metrics_share project_memory_sync",
        ],
        "notify.check" | "notify.status" | "notify.list" => &[NOTIFY],
        "ops.status" => &["jobs_scan_daily"],
        "work.standup" => &["selected_team project_priority standup_days standup_time standup_tz standup_window standup_minutes standup_proof_minutes standup_me"],
        "work.priority.set" | "work.priority.show" | "work.priority.remove" | "work.team.feed" => &["selected_team project_priority"],
        "work.agent.show" => &["agent_keep_days agent_quiet_minutes"],
        "work.session.list" => &[SESSIONS],
        "work.claim.take" => &["agent_keep_days work_claim_minutes"],
        "work.claim.list" | "work.agent.event" | "draft.replace" | "day.loop" => &["agent_keep_days"],
        "work.collect" => &["run_pages project_memory_sync"],
        "work.project.sync" => &["project_memory_sync"],
        "work.live.status" | "work.feed.cycle" => &[LIVE],
        "work.gaps" | "work.plan" | "work.promo" | "ladder.levels" => &["selected_team ladder target_level project_priority pro_data_url"],
        "indie.run" => &["run_pages work_session_cap indie_roots indie_repos indie_session_model indie_session_effort"],
        "indie.review" => &["selected_team run_pages indie_agent_time_command"],
        "interview" => &["pro_data_url"],
        "jobs.plan" | "jobs.profession" | "jobs.week" | "machine.ready" | "plugin.new" => &["selected_team run_pages ladder target_level"],
        "checklist" | "jobs.strategy" | "drill.next" | "drill.progress" | "drill.session" => &["selected_team target_level"],
        "config.show" | "checkup" => &["run_pages"],
        _ => &[],
    }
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

/// Make a temporary read view only when YAML changed a value's type.
/// Editors still compare and rewrite the original mapping under lock.
pub(super) fn prepare(ctx: &Ctx, name: &str, args: &Parsed) -> Result<Option<View>, Outcome> {
    let groups = inputs(name, args);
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
    let Ok(Canon::Map(pairs)) = careerbrew_vault::json_yaml::yaml_read(&original) else {
        return Ok(None);
    };
    let reads = |key: &str| {
        groups
            .iter()
            .any(|group| group.split_ascii_whitespace().any(|k| k == key))
    };
    let updating = name == "day.start" && args.flag("update_only");
    let web = name != "start"
        || (!args.flag("no_web")
            && !pairs
                .iter()
                .any(|(k, v)| matches!(k,Canon::Str(s) if s=="start_web") && !truthy(v)));
    let has_steps = || {
        pairs
            .iter()
            .any(|(k, v)| matches!(k,Canon::Str(s) if s=="work_steps") && truthy(v))
            || ctx.plugins_present()
    };
    let needs_probe = name != "day.start" || !updating && has_steps();
    let mut changed = false;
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
        // It must see the original declaration but no scheduling restrictions.
        if updating && key != "work_checkouts" {
            if key == "work_steps" {
                values.push((field, value));
            } else {
                changed = true;
            }
            continue;
        }
        if (key == "work_signin_probe" && !needs_probe)
            || (name == "start" && key == "start_watch" && args.flag("no_watch"))
            || (name == "work.claim.take"
                && key == "work_claim_minutes"
                && (args.int("minutes").is_some()
                    || args
                        .text("resource")
                        .is_some_and(|resource| !resource.contains(':'))))
            || (name == "work.session.list"
                && key == "work_session_cap"
                && !args.flag("json")
                && !ctx.root.join("work/sessions.json").exists())
            || (name == "work.live.status"
                && key == "live_source_max_age_minutes"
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
        let as_text = |v| careerbrew_day::py_str_ordered(v).map(Canon::Str);
        let new = match (key.as_str(), kind, &value) {
            // Python enables the adapter by truthiness, then splits str(command).
            ("indie_agent_time_command", _, v) if used => {
                if truthy(v) {
                    as_text(v)
                } else {
                    Some(Canon::Str(String::new()))
                }
            }
            ("work_step_timeout", _, _) if name == "day.run" => Some(value.clone()),
            ("indie_roots" | "indie_repos" | "indie_session_model" | "indie_session_effort" | "notify_backend" | "target_level", _, v) if used => as_text(v),
            ("timezone", _, v) if used && !truthy(v) => Some(Canon::Str(String::new())),
            ("timezone", _, v) if used && !matches!(v,Canon::Str(z) if careerbrew_career::when::zone(z).is_ok()) => {
                return Err(invalid("an IANA time zone such as Europe/Berlin", "Europe/Berlin"))
            }
            ("ladder", _, Canon::Map(_) | Canon::List(_)) if used => return Err(invalid("a ladder name", "generic-swe")),
            ("ladder", _, v) if used => as_text(v),
            ("standup_days", _, v) if used && !truthy(v) => {
                return Err(Outcome {
                    stdout: "error: no standup day is set (fix: careerbrew config set standup_days 0,1,2,3,4)\n".into(),
                    stderr: String::new(),
                    code: 2,
                    emit_event: false,
                })
            }
            ("work_days", _, Canon::Map(m)) if used && m.is_empty() => Some(Canon::List(vec![])),
            ("work_start" | "work_end" | "standup_time", _, Canon::Str(s)) if used => {
                if key == "work_end" && !reads("work_start") && super::rust16::wrap_clock_form(s) {
                    Some(value.clone())
                } else if let Some((h, m)) = careerbrew_day::watch::python_hour(s) {
                    Some(Canon::Str(format!("{h:02}:{m:02}")))
                } else {
                    return Err(invalid("HH:MM, for example 09:00", r#""08:00""#));
                }
            }
            ("selected_team", _, Canon::Str(_)) if !used && name.starts_with("day.question.") => None,
            ("selected_team", _, Canon::Null | Canon::Str(_)) => Some(value.clone()),
            ("selected_team", _, _) if used => {
                return Err(Outcome {
                    stdout: "error: invalid saved team (fix: select a team again)\n".into(),
                    stderr: String::new(),
                    code: 2,
                    emit_event: false,
                });
            }
            ("selected_team", _, _) => None,
            (_, Some(Flag), v) if used => Some(Canon::Bool(truthy(v))),
            (_, Some(Flag), Canon::Int(n)) => Some(Canon::Bool(n != &0.into())),
            (_, Some(Number { low, high, example }), v) if used && !matches!(v, Canon::Int(_)) => {
                if let Canon::Str(s) = v {
                    if let Ok(n) = s.trim().parse::<i64>() {
                        changed = true;
                        values.push((field, Canon::Int(n.into())));
                        continue;
                    }
                }
                return Err(invalid(&format!("a whole number from {low} to {high}"), &example.to_string()));
            }
            (_, Some(Number { .. }), Canon::Bool(_)) => None,
            ("work_end", _, Canon::Int(n)) if used && !reads("work_start") => {
                let clock = n.to_string();
                let time = match clock.len() {
                    2 => format!("{clock}:00"),
                    4 => format!("{}:{}", &clock[..2], &clock[2..]),
                    6 => format!("{}:{}:{}", &clock[..2], &clock[2..4], &clock[4..]),
                    _ => clock,
                };
                if !super::rust16::wrap_clock_form(&time) {
                    return Err(invalid("HH:MM, for example 09:00", r#""08:00""#));
                }
                Some(Canon::Str(time))
            }
            ("work_start" | "work_end" | "standup_time", _, v) if !matches!(v, Canon::Str(_)) => {
                if used {
                    return Err(invalid("HH:MM, for example 09:00", r#""08:00""#));
                }
                None
            }
            ("work_days" | "standup_days", _, v) if !matches!(v, Canon::List(_) | Canon::Map(_)) => {
                if used {
                    return Err(invalid("weekday numbers 0-6 (Monday=0), comma-separated, for example 0,1,2,3,4", "0,1,2,3,4"));
                }
                None
            }
            ("work_steps", _, v) if used && !matches!(v, Canon::Null | Canon::List(_)) && !matches!(v,Canon::Str(s) if s.is_empty()) => {
                let story = match name {
                    "day.history" => "US-105",
                    "day.check" => "US-100",
                    "day.end" => "US-106",
                    "day.question.add" => "US-104",
                    _ => "US-94",
                };
                let mut error = super::rust15::workday_fail("work_steps from settings must be a list of step names", story);
                error.emit_event = false;
                return Err(error);
            }
            ("work_checkouts" | "project_priority" | "standup_me", _, v) if used && !truthy(v) => Some(Canon::List(Vec::new())),
            // A scalar path would refresh one directory per letter.
            ("work_checkouts", _, v) if used && !matches!(v, Canon::List(_)) => {
                return Err(invalid("a list containing careerbrew (its own checkout) or full paths such as ~/apps/notes", "careerbrew"))
            }
            ("project_priority" | "standup_me", _, Canon::Str(s)) if used => Some(Canon::List(s.chars().map(|c| Canon::Str(c.to_string())).collect())),
            ("project_priority" | "standup_me", _, v) if used && !matches!(v, Canon::List(_) | Canon::Map(_)) => return Err(invalid("a comma-separated list", "sample")),
            ("feed_tool_sources", _, Canon::Str(s)) if used && s.is_empty() => Some(Canon::List(vec![])),
            ("feed_tool_sources", _, Canon::Map(m)) if used && m.is_empty() => Some(Canon::List(vec![])),
            ("feed_tool_sources", _, v) if used && !matches!(v, Canon::List(_)) => return Err(invalid("glob=source, for example mcp__chat__*=chat", "'mcp__chat__*=chat'")),
            (_, Some(List), Canon::Str(_)) if !used => None,
            ("ladder" | "target_level", _, _) if name.starts_with("day.question.") && !used => None,
            ("timezone" | "pm_email" | "stt_command", _, Canon::Null) => Some(Canon::Str(String::new())),
            ("pm_send_via", _, v) if used && !matches!(v,Canon::Str(s) if s=="email") => Some(Canon::Str("slack".into())),
            ("pm_slack" | "pm_email" | "pm_report_title", _, v) if used => as_text(v),
            ("work_signin_probe" | "standup_tz" | "notify_quiet_hours", _, v) if used && !truthy(v) => Some(Canon::Str(String::new())),
            ("standup_window", _, v) if used => {
                if truthy(v) {
                    as_text(v)
                } else {
                    Some(Canon::Str("previous-day".into()))
                }
            }
            ("work_signin_probe", _, Canon::Int(_)) if used => return Err(invalid("a command on one line", "''")),
            ("notify_quiet_hours", _, v) if used && !quiet_range(v) => return Err(invalid("HH:MM-HH:MM, for example 19:00-08:00", "19:00-08:00")),
            ("standup_tz", _, v) if used && !matches!(v,Canon::Str(z) if careerbrew_career::when::zone(z).is_ok()) => {
                return Err(invalid("an IANA time zone such as Europe/Berlin", "Europe/Berlin"))
            }
            ("web_server", _, Canon::Int(_)) if used && !args.flag("no_web") => return Err(invalid("native", "native")),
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
