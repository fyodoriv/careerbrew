//! The checkup row for the agent hooks `Agentfile.yaml` declares (#1353).
//! A hook agentbrew never installed is silent otherwise. This only reads.

use std::path::{Path, PathBuf};

use serde_json::Value;

const FIX: &str = "run `agentbrew sync` in the main careerbrew checkout";

/// The agents the row checks: its name, agentbrew's name, folder and hooks file.
const AGENTS: [(&str, &str, &str, &str); 2] = [
    ("claude", "claude-code", ".claude", "settings.json"),
    ("codex", "codex", ".codex", "hooks.json"),
];

struct Hook {
    event: String,
    matcher: String,
    text: String,
    command: bool,
    agents: Vec<String>,
}

fn word<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key)?.as_str()
}

fn declared(checkout: &Path) -> Option<Vec<Hook>> {
    let text = std::fs::read_to_string(checkout.join("Agentfile.yaml")).ok()?;
    let file = careerbrew_setup::value::yaml_read(&text).ok()?;
    let rows = match file.as_object()?.get("hooks") {
        None | Some(Value::Null) => return Some(Vec::new()),
        Some(rows) => rows.as_array()?,
    };
    rows.iter()
        .map(|row| {
            let command = word(row, "command");
            Some(Hook {
                event: word(row, "event")?.to_owned(),
                matcher: word(row, "matcher").unwrap_or("*").to_owned(),
                text: command.or_else(|| word(row, "prompt"))?.to_owned(),
                command: command.is_some(),
                agents: row
                    .get("agents")
                    .and_then(Value::as_array)
                    .map(|names| {
                        names
                            .iter()
                            .filter_map(|name| Some(name.as_str()?.to_owned()))
                            .collect()
                    })
                    .unwrap_or_default(),
            })
        })
        .collect()
}

/// The same rule as `agentbrew status`: the group with this matcher holds the
/// command, alone or behind a wrapper.
fn installed(settings: &Value, hook: &Hook) -> bool {
    let groups = settings["hooks"][hook.event.as_str()].as_array();
    let wrapped = format!(" {}", hook.text);
    groups.into_iter().flatten().any(|group| {
        word(group, "matcher").unwrap_or("*") == hook.matcher
            && group["hooks"].as_array().into_iter().flatten().any(|item| {
                word(item, "command")
                    .or_else(|| word(item, "prompt"))
                    .is_some_and(|text| text == hook.text || text.ends_with(&wrapped))
            })
    })
}

/// The script a command runs, so the row holds no folder of this machine.
fn label(hook: &Hook) -> String {
    let script = hook
        .text
        .split(['"', '\'', ' ', ';', '/'])
        .find(|part| part.ends_with(".sh"));
    let name = script
        .or_else(|| hook.text.lines().next())
        .unwrap_or_default();
    format!("{} {} {name}", hook.event, hook.matcher)
}

fn read_settings(path: &Path) -> Result<Value, &'static str> {
    let text = std::fs::read_to_string(path).map_err(|error| match error.kind() {
        std::io::ErrorKind::NotFound => "is missing",
        _ => "cannot be read",
    })?;
    serde_json::from_str::<Value>(&text)
        .ok()
        .filter(Value::is_object)
        .ok_or("cannot be read")
}

fn has_agentbrew(home: &Path, path: &[PathBuf]) -> bool {
    home.join(".config/agentbrew").is_dir()
        || path.iter().any(|dir| dir.join("agentbrew").is_file())
}

/// One line in the doctor's form, and the exit code: 1 only for `FAIL`.
pub fn row(checkout: &Path, home: &Path, path: &[PathBuf]) -> (String, i32) {
    let note = |why: &str| (format!("note  agent hooks: not checked: {why}"), 0);
    let Some(hooks) = declared(checkout) else {
        return (
            "FAIL  agent hooks: could not check: Agentfile.yaml cannot be read \
             -> fix: repair Agentfile.yaml (git diff Agentfile.yaml)"
                .to_owned(),
            1,
        );
    };
    if hooks.is_empty() {
        return ("ok    agent hooks: none declared".to_owned(), 0);
    }
    let agents: Vec<_> = AGENTS
        .iter()
        .filter(|(_, _, folder, _)| home.join(folder).is_dir())
        .collect();
    if agents.is_empty() {
        return note("neither Claude Code nor Codex is set up here");
    }
    if !has_agentbrew(home, path) {
        return note("agentbrew is not installed here");
    }
    let mut missing = Vec::new();
    let mut unchecked = Vec::new();
    let mut broken = false;
    for (name, agent, folder, file) in &agents {
        let wanted: Vec<&Hook> = hooks
            .iter()
            .filter(|hook| hook.agents.is_empty() || hook.agents.iter().any(|a| a == agent))
            // Codex takes command hooks only.
            .filter(|hook| hook.command || *name != "codex")
            .collect();
        if wanted.is_empty() {
            continue;
        }
        match read_settings(&home.join(folder).join(file)) {
            Ok(settings) => {
                let absent: Vec<String> = wanted
                    .iter()
                    .filter(|hook| !installed(&settings, hook))
                    .map(|hook| label(hook))
                    .collect();
                if !absent.is_empty() {
                    missing.push(format!("not installed for {name}: {}", absent.join(", ")));
                }
            }
            Err(why) => {
                broken |= why == "cannot be read";
                unchecked.push(format!("could not check {name} (~/{folder}/{file} {why})"));
            }
        }
    }
    missing.append(&mut unchecked);
    if missing.is_empty() {
        let names: Vec<&str> = agents.iter().map(|agent| agent.0).collect();
        let others: String = AGENTS
            .iter()
            .filter(|agent| !names.contains(&agent.0))
            .map(|agent| format!("; {} is not set up here", agent.0))
            .collect();
        return (
            format!(
                "ok    agent hooks: {} declared, installed for {}{others}",
                hooks.len(),
                names.join(", ")
            ),
            0,
        );
    }
    let repair = if broken { "repair the file, then " } else { "" };
    (
        format!(
            "FAIL  agent hooks: {} -> fix: {repair}{FIX}",
            missing.join("; ")
        ),
        1,
    )
}
