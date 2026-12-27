//! Interpret saved overrides before the first side effect. Repair commands
//! read the original document. A command only validates its own inputs.
use super::{rust28c::damaged_stop, Ctx, Outcome, Parsed};
use careerbrew_vault::{canon::Canon, damaged, settings::View};

const PLAN: &str =
    "selected_team work_start work_end work_days run_pages ladder target_level project_priority";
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
        "day.start" => &[STEPS, WRAP, "work_checkouts work_signin_probe run_pages"],
        "day.run" | "day.check" | "day.render" | "day.update" => &[STEPS, WRAP, "work_checkouts run_pages"],
        "day.wrap" => &[WRAP],
        "day.watch" if args.text("action") == Some("once") => &[PLAN, INBOX, NOTIFY, REPORT, "jobs_scan_daily metrics_share project_memory_sync"],
        "start" if args.flag("no_refresh") => &["run_pages start_watch start_web serve_port web_server"],
        "start" => &[PLAN, INBOX, NOTIFY, REPORT, "start_watch start_web serve_port web_server jobs_scan_daily metrics_share project_memory_sync"],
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
        let used = reads(key) && !(key == "serve_port" && args.flag("no_web"));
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
            ("selected_team", _, Canon::Str(_)) if !used && name.starts_with("day.question.") => {
                None
            }
            ("selected_team", _, Canon::Null | Canon::Str(_)) => Some(value.clone()),
            ("selected_team", _, _) if used => {
                if let Some(error) = ctx.python_error(
                    name,
                    "pluginerror",
                    "invalid saved team (fix: select a team again)",
                ) {
                    return Err(error);
                }
                return Ok(None);
            }
            ("selected_team", _, _) => None,
            (_, Some(Flag), Canon::Int(n)) => Some(Canon::Bool(*n != 0.into())),
            (_, Some(Number { low, high, example }), Canon::Bool(_)) if used => {
                return Err(invalid(
                    &format!("a whole number from {low} to {high}"),
                    &example.to_string(),
                ))
            }
            (_, Some(Number { .. }), Canon::Bool(_)) => None,
            ("work_start" | "work_end" | "standup_time", _, v) if !matches!(v, Canon::Str(_)) => {
                if used {
                    if key == "work_end" && !reads("work_start") {
                        if let Canon::Int(n) = v {
                            if let Some(error) = ctx.python_error(
                                name,
                                "valueerror",
                                &format!("Invalid isoformat string: '{n}'"),
                            ) {
                                return Err(error);
                            }
                        }
                    }
                    return Err(invalid("HH:MM, for example 09:00", r#""08:00""#));
                }
                None
            }
            ("work_days" | "standup_days", _, v)
                if !matches!(v, Canon::List(_) | Canon::Map(_)) =>
            {
                if used {
                    return Err(invalid(
                        "weekday numbers 0-6 (Monday=0), comma-separated, for example 0,1,2,3,4",
                        "0,1,2,3,4",
                    ));
                }
                None
            }
            ("work_steps", _, Canon::Str(s)) if !s.is_empty() && used => {
                let story = match name {
                    "day.history" => "US-105",
                    "day.check" => "US-100",
                    "day.end" => "US-106",
                    "day.question.add" => "US-104",
                    _ => "US-94",
                };
                return Err(super::rust15::workday_fail(
                    "work_steps from settings must be a list of step names",
                    story,
                ));
            }
            // Python iterates the characters and can refresh unrelated repositories.
            ("work_checkouts", _, Canon::Str(s)) if used && !s.is_empty() => {
                return Err(invalid("a list containing careerbrew (its own checkout) or full paths such as ~/apps/notes", "careerbrew"))
            }
            ("work_checkouts", _, Canon::Str(_) | Canon::Null) if used => Some(Canon::List(Vec::new())),
            ("project_priority" | "standup_me", _, Canon::Str(s)) if used => {
                Some(Canon::List(
                    s.chars().map(|c| Canon::Str(c.to_string())).collect(),
                ))
            }
            ("feed_tool_sources", _, Canon::Str(_)) if used => {
                return Err(invalid(
                    "glob=source, for example mcp__chat__*=chat",
                    "'mcp__chat__*=chat'",
                ))
            }
            (_, Some(List), Canon::Str(_)) if !used => None,
            ("ladder" | "target_level", _, _) if name.starts_with("day.question.") && !used => None,
            ("timezone" | "pm_email" | "stt_command", _, Canon::Null) => {
                Some(Canon::Str(String::new()))
            }
            ("pm_send_via", _, Canon::Int(_)) if used => Some(Canon::Str("slack".into())),
            ("work_signin_probe", _, Canon::Int(_)) if used => {
                return Err(invalid("a command on one line", "''"))
            }
            ("notify_quiet_hours", _, Canon::Int(_)) if used => {
                return Err(invalid(
                    "HH:MM-HH:MM, for example 19:00-08:00",
                    "19:00-08:00",
                ))
            }
            ("standup_tz", _, Canon::Int(_)) if used => {
                return Err(invalid(
                    "an IANA time zone such as Europe/Berlin",
                    "Europe/Berlin",
                ))
            }
            ("standup_window", _, Canon::Int(_)) if used => {
                return Err(invalid("one of previous-day, since-last", "previous-day"))
            }
            ("web_server", _, Canon::Int(_)) if used && !args.flag("no_web") => {
                return Err(invalid("native", "native"))
            }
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
