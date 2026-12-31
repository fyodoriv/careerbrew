//! Optional list-price warning for one work brief. Discard the local report
//! here, including all project metadata and any diagnostics.
use careerbrew_sources::transport::{read_tool_status, NoAnswer};
use serde_json::Value;
use std::{path::Path, process::Command, time::Duration};

const MISSING: &str = "the program is missing";
const BAD: &str = "its answer cannot be read";
const DOLLAR: u128 = 1_000_000;

fn cost(root: &Path, day: &str, zone: &str) -> Result<u128, &'static str> {
    let (program, limit) = if careerbrew_vault::test_home::is_marked(root) {
        // Never search PATH for a real archive in a marked home.
        (
            root.with_file_name("fake-agentsview"),
            Duration::from_millis(500),
        )
    } else {
        (
            super::rust28b::start::which("agentsview").ok_or(MISSING)?,
            Duration::from_secs(10),
        )
    };
    let mut cmd = Command::new(program);
    cmd.env("AGENTSVIEW_NO_DAEMON", "1")
        .args(["report", "usage", "daily", "--since", day, "--until", day]);
    if !zone.is_empty() {
        cmd.args(["--timezone", zone]);
    }
    cmd.args(["--local", "--no-sync", "--offline", "--json"]);
    let (status, output) = read_tool_status(cmd, limit).map_err(|error| match error {
        NoAnswer::Start => MISSING,
        NoAnswer::Unfinished => "it did not answer in time",
    })?;
    if !status.success() {
        return Err(BAD);
    }
    let report: Value = serde_json::from_str(&output).map_err(|_| BAD)?;
    let mut total = 0u128;
    for row in report["daily"].as_array().ok_or(BAD)? {
        if row["date"] == day {
            total += u128::from(row["totalCost"]["microdollars"].as_u64().ok_or(BAD)?);
        }
    }
    Ok(total)
}

fn dollars(amount: u128) -> String {
    let mut digits = amount.to_string();
    for i in (1..=digits.len().saturating_sub(3)).rev().step_by(3) {
        digits.insert(i, ',');
    }
    format!("${digits}")
}

pub(super) fn warning(root: &Path, day: &str) -> Option<String> {
    let settings = super::rust16::zone_settings(root)?;
    let budget = u128::from(settings["work_daily_budget"].as_u64()?);
    if !(1..=100_000).contains(&budget) {
        return None;
    }
    let zone = settings["timezone"].as_str().unwrap_or_default();
    let used = match cost(root, day, zone) {
        Ok(n) if n * 100 < budget * 80 * DOLLAR => return None,
        Ok(n) => n,
        Err(reason) => {
            return Some(format!(
                "Daily AI budget: today's cost is unknown ({reason}). Check agentsview."
            ))
        }
    };
    let percent = used * 100 / (budget * DOLLAR);
    Some(format!("Daily AI budget: {} of {} used today ({percent}%) at list prices. Tell the owner once today.", dollars(used / DOLLAR), dollars(budget)))
}
