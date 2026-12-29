//! Counts, on this machine only, how often a command stayed native and how
//! often it went to Python (#1682). One file per day, in the state folder and
//! never in the data folder. A line holds the command, the caller and the side:
//! no argument, path, text or id. Nothing sends it anywhere.
use chrono::{Days, Local, NaiveDate};
use std::collections::BTreeMap;
use std::io::{IsTerminal, Write};
use std::path::PathBuf;

/// Days of files kept, today included.
const KEEP_DAYS: u64 = 30;
/// Days the report covers, today included.
const REPORT_DAYS: u64 = 7;

fn folder() -> Option<PathBuf> {
    let set = |key: &str| {
        std::env::var_os(key)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    };
    let state =
        set("XDG_STATE_HOME").or_else(|| set("HOME").map(|home| home.join(".local/state")))?;
    Some(state.join("careerbrew/handovers"))
}

fn way() -> &'static str {
    let get = |key: &str| std::env::var(key).unwrap_or_default();
    if get("CAREERBREW_NATIVE_VIA") == "ui" {
        "web"
    } else if !get("CAREERBREW_WATCH_PHASE").is_empty() {
        "watcher"
    } else {
        // The console script captures the output, so it names the terminal.
        match get("CAREERBREW_NATIVE_STDOUT_TTY").as_str() {
            "1" => "terminal",
            "0" => "pipe",
            _ if std::io::stdout().is_terminal() => "terminal",
            _ => "pipe",
        }
    }
}

/// Counts one call. `command` is a registry key, never a typed argument.
/// A write error is dropped: counting never changes the command.
pub fn record(command: &str, to_python: bool) {
    if std::env::var("CAREERBREW_EVENTS").as_deref() == Ok("off") {
        return;
    }
    let Some(folder) = folder() else {
        return;
    };
    let today = Local::now().date_naive();
    let file = folder.join(today.to_string());
    if !file.exists() {
        if std::fs::create_dir_all(&folder).is_err() {
            return;
        }
        drop_old(&folder, today);
    }
    let side = if to_python { "python" } else { "native" };
    let line = format!("{command}\t{}\t{side}\n", way());
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(file)
    {
        let _ = file.write_all(line.as_bytes());
    }
}

/// Removes day files older than `KEEP_DAYS`. Other names stay.
fn drop_old(folder: &std::path::Path, today: NaiveDate) {
    let Some(oldest) = today.checked_sub_days(Days::new(KEEP_DAYS - 1)) else {
        return;
    };
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        let day = entry
            .file_name()
            .to_str()
            .and_then(|name| name.parse::<NaiveDate>().ok());
        if day.is_some_and(|day| day < oldest) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// The calls of the last `REPORT_DAYS` days.
pub struct Summary {
    pub incomplete: bool,
    pub calls: u64,
    pub handed: u64,
    /// Commands that went to Python, most frequent first.
    pub commands: Vec<(String, u64)>,
}

impl Summary {
    /// The percent of calls that stayed native. Rounded down, so 100 means
    /// that no call went to Python.
    pub fn share(&self) -> Option<u64> {
        (self.calls > 0).then(|| (self.calls - self.handed) * 100 / self.calls)
    }
}

pub fn summary() -> Summary {
    let today = Local::now().date_naive();
    let mut incomplete = false;
    let mut calls = 0u64;
    let mut python: BTreeMap<String, u64> = BTreeMap::new();
    for back in 0..REPORT_DAYS {
        let (Some(folder), Some(day)) = (folder(), today.checked_sub_days(Days::new(back))) else {
            break;
        };
        let text = match std::fs::read_to_string(folder.join(day.to_string())) {
            Ok(text) => text,
            Err(error) => {
                incomplete |= error.kind() != std::io::ErrorKind::NotFound;
                continue;
            }
        };
        for row in text.lines() {
            let mut fields = row.split('\t');
            let (Some(command), Some(_way), Some(side)) =
                (fields.next(), fields.next(), fields.next())
            else {
                continue;
            };
            calls += 1;
            if side == "python" {
                *python.entry(command.replace('.', " ")).or_default() += 1;
            }
        }
    }
    let handed = python.values().sum();
    let mut commands: Vec<_> = python.into_iter().collect();
    commands.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    Summary {
        incomplete,
        calls,
        handed,
        commands,
    }
}

/// The report as text; `line_only` keeps the summary.
pub fn report(line_only: bool) -> String {
    let found = summary();
    let warning = "Hand-over count incomplete. Check access to the daily logs and retry.";
    let Some(share) = found.share() else {
        if found.incomplete {
            return format!("{warning}\n");
        }
        return format!("Hand-overs: no calls counted in the last {REPORT_DAYS} days.\n");
    };
    let mut out = format!(
        "Hand-overs: {share}% of {} calls stayed native in the last {REPORT_DAYS} days; {} went to Python.",
        found.calls, found.handed
    );
    if found.incomplete {
        out.push(' ');
        out.push_str(warning);
    }
    out.push('\n');
    if !line_only {
        for (command, count) in found.commands {
            out.push_str(&format!("{count:>5}  {command}\n"));
        }
    }
    out
}
