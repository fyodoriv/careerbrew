//! `team_settings.layers`: the workflow defaults that installed team-aware
//! plugins supply, under the user's own `settings.yaml`.

use std::collections::BTreeMap;

use careerbrew_vault::canon::Canon;
use careerbrew_vault::transfer::Context;

use crate::plugins::{self, MANIFEST};

/// `team_settings.WORKFLOW_KEYS`: the only settings a plugin may default.
pub const WORKFLOW_KEYS: &[&str] = &[
    "feed_ask_overdue_hours",
    "ladder",
    "notify_min_priority",
    "pm_report_title",
    "project_priority",
    "standup_days",
    "standup_me",
    "standup_minutes",
    "standup_proof_minutes",
    "standup_time",
    "standup_tz",
    "standup_window",
    "target_level",
    "work_days",
    "work_end",
    "work_start",
    "work_wrap_minutes",
];

/// Each defaulted key with its parsed value and its source, `plugin` or `team`.
pub type Layers = BTreeMap<String, (Canon, &'static str)>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayerError {
    /// `require_team`, and the name is in no plugin or in more than one.
    NoUniqueTeam,
    /// Python raises another error here or Rust cannot parse the value.
    Unsupported,
}

/// `team_settings.layers(selection, require_team=...)`. `selection` is the
/// saved `selected_team` value.
pub fn layers(
    vault: &Context,
    selection: Option<&Canon>,
    require_team: bool,
) -> Result<Layers, LayerError> {
    let selection = match selection {
        None | Some(Canon::Null) => None,
        Some(Canon::Str(name)) => Some(name.as_str()),
        Some(_) => return Err(LayerError::Unsupported),
    };
    let mut defaults = Layers::new();
    let mut matches = Vec::new();
    if vault.root.join("plugins.lock.json").is_file() {
        for (root, manifest, relative) in team_plugins(vault)? {
            if let Some(values) = field(&manifest, "settings_defaults") {
                merge(&mut defaults, values, "plugin")?;
            }
            if let Some(selection) = selection {
                let teams =
                    plugins::read_team_settings(&root, &relative).ok_or(LayerError::Unsupported)?;
                matches.extend(
                    teams
                        .into_iter()
                        .find(|(name, _)| matches!(name, Canon::Str(name) if name == selection))
                        .map(|(_, values)| values),
                );
            }
        }
    }
    if matches.len() > 1 || (require_team && matches.is_empty()) {
        return Err(LayerError::NoUniqueTeam);
    }
    if let Some(values) = matches.first() {
        merge(&mut defaults, values, "team")?;
    }
    Ok(defaults)
}

/// `config.effective()` from the rows of the settings vectors, which know no
/// plugin: a defaulted key takes the layer's value and source, and the saved
/// team is not a row. `stored` is the `settings.yaml` map. None: refuse.
/// `team` is `strategy::team_defaults_present`: the rule that picks the server.
pub fn effective_rows(
    vault: &Context,
    stored: &Canon,
    rows: Vec<Canon>,
    team: bool,
) -> Option<Vec<Canon>> {
    let defaults = layers(vault, field(stored, "selected_team"), false).ok()?;
    let mut out = Vec::with_capacity(rows.len());
    for mut row in rows {
        let Some(Canon::Str(key)) = field(&row, "key").cloned() else {
            return None;
        };
        if key == "selected_team" {
            continue;
        }
        let unsaved =
            matches!(field(&row, "source"), Some(Canon::Str(source)) if source == "default");
        if let (true, Some((value, source)), Canon::Map(items)) =
            (unsaved, defaults.get(&key), &mut row)
        {
            for (name, item) in items {
                match name {
                    Canon::Str(name) if name == "value" => *item = value.clone(),
                    Canon::Str(name) if name == "source" => *item = Canon::Str((*source).into()),
                    _ => {}
                }
            }
        }
        if key == "web_server" && team {
            note_python_serves(&mut row);
        }
        out.push(row);
    }
    Some(out)
}

/// Team settings keep Python serving, so a `native` value says so (#1499).
fn note_python_serves(row: &mut Canon) {
    if !matches!(field(row, "value"), Some(Canon::Str(value)) if value == "native") {
        return;
    }
    let Canon::Map(items) = row else {
        return;
    };
    for (name, item) in items {
        if let (Canon::Str(name), Canon::Str(help)) = (name, item) {
            if name == "help" {
                help.push_str(" (python serves now: team settings are on)");
            }
        }
    }
}

fn field<'a>(map: &'a Canon, key: &str) -> Option<&'a Canon> {
    let Canon::Map(items) = map else {
        return None;
    };
    items
        .iter()
        .find(|(name, _)| matches!(name, Canon::Str(name) if name == key))
        .map(|(_, value)| value)
}

/// Each installed plugin with `team_settings`, base plugins first: its
/// folder, its manifest and the file it names.
fn team_plugins(vault: &Context) -> Result<Vec<(std::path::PathBuf, Canon, String)>, LayerError> {
    let refuse = |_| LayerError::Unsupported;
    let installed = plugins::installed_in(vault, true).map_err(refuse)?;
    let mut entries = serde_json::Map::new();
    for plugin in &installed {
        // Python keys the entries by their own `name`.
        if plugin.entry.get("name").and_then(|name| name.as_str()) != Some(plugin.name.as_str()) {
            return Err(LayerError::Unsupported);
        }
        entries.insert(plugin.name.clone(), plugin.entry.clone());
    }
    let order = plugins::refresh_order(&serde_json::json!({ "plugins": entries }));
    let mut out = Vec::new();
    for name in order {
        let Some(plugin) = installed.iter().find(|plugin| plugin.name == name) else {
            continue;
        };
        // Read again as YAML values, so a date does not pass for text.
        let manifest = vault
            .store()
            .read_yaml(&plugin.root.join(MANIFEST), Canon::Map(Vec::new()), true)
            .map_err(|_| LayerError::Unsupported)?;
        match field(&manifest, "team_settings") {
            None => {}
            Some(Canon::Str(relative)) => {
                let relative = relative.clone();
                out.push((plugin.root.clone(), manifest, relative));
            }
            Some(_) => return Err(LayerError::Unsupported),
        }
    }
    Ok(out)
}

/// `_defaults`: parse each workflow key of one mapping with the setting's own
/// validator, as `config set` does.
fn merge(into: &mut Layers, values: &Canon, source: &'static str) -> Result<(), LayerError> {
    let empty = match values {
        Canon::Null => true,
        Canon::Bool(value) => !value,
        Canon::Int(value) => value.to_string() == "0",
        Canon::Float(value) => *value == 0.0,
        Canon::Str(value) => value.is_empty(),
        Canon::List(items) => items.is_empty(),
        _ => false,
    };
    if empty {
        return Ok(());
    }
    if !matches!(values, Canon::Map(_)) {
        return Err(LayerError::Unsupported);
    }
    for key in WORKFLOW_KEYS {
        let Some(raw) = field(values, key) else {
            continue;
        };
        into.insert((*key).to_owned(), (parse(key, &raw_text(raw)?)?, source));
    }
    Ok(())
}

/// The text Python hands to the validator: a string, a whole number, or a
/// list of those joined with commas.
fn raw_text(raw: &Canon) -> Result<String, LayerError> {
    match raw {
        Canon::Str(text) => Ok(text.clone()),
        Canon::Int(number) => Ok(number.to_string()),
        Canon::List(items) => items
            .iter()
            .map(|item| match item {
                // `isinstance(True, int)` holds in Python.
                Canon::Bool(true) => Ok("True".to_owned()),
                Canon::Bool(false) => Ok("False".to_owned()),
                Canon::Str(_) | Canon::Int(_) => raw_text(item),
                _ => Err(LayerError::Unsupported),
            })
            .collect::<Result<Vec<_>, _>>()
            .map(|items| items.join(",")),
        _ => Err(LayerError::Unsupported),
    }
}

fn parse(key: &str, raw: &str) -> Result<Canon, LayerError> {
    if key == "standup_tz" {
        return careerbrew_purevec::validate_timezone(raw.trim_matches(crate::redaction::py_space))
            .map(Canon::Str)
            .map_err(|_| LayerError::Unsupported);
    }
    let fixture = serde_json::json!({"vectors": [{
        "id": "native",
        "op": "set",
        "input": {"settings": Canon::Map(Vec::new()).to_json(), "key": key, "raw": raw},
    }]});
    let answer =
        careerbrew_purevec::run("settings", &fixture).map_err(|_| LayerError::Unsupported)?;
    answer["results"][0]["output"]["ok"]
        .get("value")
        .and_then(|value| Canon::from_json(value).ok())
        .ok_or(LayerError::Unsupported)
}

#[cfg(test)]
mod server_note_tests {
    use super::*;

    fn help_of(value: &str) -> Canon {
        let text = |text: &str| Canon::Str(text.into());
        let mut row = Canon::Map(vec![
            (text("value"), text(value)),
            (text("help"), text("h")),
        ]);
        note_python_serves(&mut row);
        field(&row, "help").unwrap().clone()
    }

    #[test]
    fn only_a_native_value_says_who_serves() {
        assert_eq!(
            help_of("native"),
            Canon::Str("h (python serves now: team settings are on)".into())
        );
        assert_eq!(help_of("python"), Canon::Str("h".into()));
    }
}
