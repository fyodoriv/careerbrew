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

#[derive(PartialEq)]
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
    let all = rows
        .iter()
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
        .collect::<Option<Vec<_>>>()?;
    // A hook declared twice is one hook.
    let mut hooks = Vec::new();
    for hook in all {
        if !hooks.contains(&hook) {
            hooks.push(hook);
        }
    }
    Some(hooks)
}

/// True for a script that runs its arguments: `wrap.sh` or `bash wrap.sh`.
/// Other words in front, such as `echo`, leave the command unrun.
fn is_wrapper(prefix: &str) -> bool {
    let words: Vec<&str> = prefix.split_whitespace().collect();
    let (["bash" | "sh", script] | [script]) = words.as_slice() else {
        return false;
    };
    script.trim_matches(['"', '\'']).ends_with(".sh")
        && !script.contains([';', '|', '&', '#', '<', '>', '`', '('])
}

/// The group with this matcher holds a hook of the same kind: the text itself,
/// or a command behind a wrapper that runs it.
fn installed(settings: &Value, hook: &Hook) -> bool {
    let kind = if hook.command { "command" } else { "prompt" };
    let groups = settings["hooks"][hook.event.as_str()].as_array();
    let runs = |text: &str| {
        text == hook.text
            || hook.command
                && text
                    .strip_suffix(hook.text.as_str())
                    .and_then(|front| front.strip_suffix(' '))
                    .is_some_and(is_wrapper)
    };
    groups.into_iter().flatten().any(|group| {
        word(group, "matcher").unwrap_or("*") == hook.matcher
            && group["hooks"].as_array().into_iter().flatten().any(|item| {
                word(item, "type").is_none_or(|found| found == kind)
                    && word(item, kind).is_some_and(runs)
            })
    })
}

/// The script a command runs, else its kind. Any other part of the text can
/// hold a path or a private value, so the row never shows it.
fn label(hook: &Hook) -> String {
    let name = if hook.command {
        hook.text
            .split(['"', '\'', ' ', ';', '/', '\n'])
            .find(|part| part.ends_with(".sh"))
            .unwrap_or("command")
    } else {
        "prompt"
    };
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

/// agentbrew's saved state; `Null` when there is none.
fn agentbrew_state(home: &Path) -> Option<Value> {
    match std::fs::read_to_string(home.join(".config/agentbrew/state.yaml")) {
        Ok(text) => careerbrew_setup::value::yaml_read(&text).ok(),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Some(Value::Null),
        Err(_) => None,
    }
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
    let Some(state) = agentbrew_state(home) else {
        return (
            "FAIL  agent hooks: could not check: ~/.config/agentbrew/state.yaml cannot be read \
             -> fix: repair the file, then run `agentbrew sync` in the main careerbrew checkout"
                .to_owned(),
            1,
        );
    };
    let agents: Vec<_> = AGENTS
        .iter()
        .filter_map(|&(name, agent, folder, file)| {
            let root = careerbrew_setup::agent_root(&state, home, agent, folder)?;
            Some((name, agent, root.join(file)))
        })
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
    for (name, agent, settings_file) in &agents {
        let wanted: Vec<&Hook> = hooks
            .iter()
            .filter(|hook| hook.agents.is_empty() || hook.agents.iter().any(|a| a == agent))
            // Codex takes command hooks only.
            .filter(|hook| hook.command || *name != "codex")
            .collect();
        if wanted.is_empty() {
            continue;
        }
        match read_settings(settings_file) {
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
                let shown = settings_file.strip_prefix(home).map_or_else(
                    |_| "its settings file".to_owned(),
                    |rest| format!("~/{}", rest.display()),
                );
                unchecked.push(format!("could not check {name} ({shown} {why})"));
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
