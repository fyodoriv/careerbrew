//! The team and on-call gate of a work step (issue #35).
//!
//! A step may name `teams:` and `oncall: true`. [`apply`] drops a step
//! whose need is not met and says why, and drops the two fields from the
//! steps it keeps, so a plan without them is unchanged.

use crate::{field, text, Result};
use serde_json::{json, Value};
use std::path::Path;

/// The owner's file that names the on-call check, in the data folder.
pub const ONCALL_FILE: &str = "oncall.yaml";

const OTHER_TEAM: &str = "it is for other teams than yours";
const NO_TEAM: &str = "it names teams and no team is selected (setting selected_team)";
const OFF_CALL: &str = "you are not on call";
const UNREADABLE: &str = "the on-call schedule could not be read (check oncall.yaml)";

#[derive(Debug, PartialEq)]
pub struct Skipped {
    pub step: String,
    pub why: &'static str,
}

#[derive(Clone, Copy)]
enum OnCall {
    Yes,
    No,
    Unknown,
}

/// The `check:` value that is read by careerbrew itself, not run.
const PAGERDUTY: &str = "pagerduty";

/// Runs `check:` of `oncall.yaml` without a shell. Exit 0 is on call and
/// exit 1 is off call. A missing or unreadable file, any other exit, a
/// signal or a timeout says nothing about the schedule. `check: pagerduty`
/// asks `pagerduty` instead, where None says nothing about it.
fn on_call(root: &Path, on_launch: &dyn Fn(), pagerduty: &dyn Fn() -> Option<bool>) -> OnCall {
    let Ok(config) = crate::read_yaml(root, ONCALL_FILE, json!({})) else {
        return OnCall::Unknown;
    };
    let command = text(field(&config, "check"));
    if command.trim().is_empty() {
        return OnCall::Unknown;
    }
    if command.trim() == PAGERDUTY {
        return match pagerduty() {
            Some(true) => OnCall::Yes,
            Some(false) => OnCall::No,
            None => OnCall::Unknown,
        };
    }
    on_launch();
    match crate::questions::run_verify(&command) {
        Ok((true, _)) => OnCall::Yes,
        Ok((false, why)) if why == "exit 1" => OnCall::No,
        _ => OnCall::Unknown,
    }
}

/// Why `teams:` keeps a step from running for `team`.
fn team_reason(teams: Option<&Value>, team: &str) -> Option<&'static str> {
    let teams = teams?.as_array()?;
    if team.is_empty() {
        Some(NO_TEAM)
    } else if teams.iter().any(|t| t.as_str() == Some(team)) {
        None
    } else {
        Some(OTHER_TEAM)
    }
}

/// `found` without the steps of other teams, for a reader that starts no
/// command: an `oncall:` step stays.
pub fn for_team(mut found: Vec<Value>, team: &str) -> Vec<Value> {
    found.retain(|step| team_reason(step.get("teams"), team).is_none());
    found
}

/// The steps that may run for `team`, and the skipped ones. The check runs
/// at most once, and only when a step asks for on-call. `on_launch` is
/// called before the owner's command starts. `pagerduty` is the built-in
/// check, which marks its own network read.
pub fn apply(
    root: &Path,
    found: Vec<Value>,
    team: &str,
    on_launch: &dyn Fn(),
    pagerduty: &dyn Fn() -> Option<bool>,
) -> Result<(Vec<Value>, Vec<Skipped>)> {
    let mut state = None;
    let (mut kept, mut skipped) = (Vec::new(), Vec::new());
    for mut step in found {
        let Some(map) = step.as_object_mut() else {
            kept.push(step);
            continue;
        };
        let teams = map.remove("teams");
        let needs_oncall = map.remove("oncall") == Some(Value::Bool(true));
        let mut why = team_reason(teams.as_ref(), team);
        if why.is_none() && needs_oncall {
            why = match *state.get_or_insert_with(|| on_call(root, on_launch, pagerduty)) {
                OnCall::Yes => None,
                OnCall::No => Some(OFF_CALL),
                OnCall::Unknown => Some(UNREADABLE),
            };
        }
        match why {
            Some(why) => skipped.push(Skipped {
                step: text(field(&step, "step")),
                why,
            }),
            None => kept.push(step),
        }
    }
    Ok((kept, skipped))
}
