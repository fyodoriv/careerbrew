//! The settings whose validator needs more than the text of the value
//! (`config.DEFAULTS`): time zones, step lists, checkouts, the sign-in
//! probe, the job coach ranking and the agent session model. `POST
//! /api/config` and `careerbrew config set` share these checks.

use careerbrew_policy::approvals::py_repr;
use careerbrew_setup::redaction::py_space;
use careerbrew_vault::canon::Canon;
use careerbrew_vault::transfer::Context;

/// What one validator decides.
pub enum Checked {
    Value(Canon),
    /// Python's `ValueError` text, without the `<key>: ` prefix.
    Refused(String),
    /// A value this module does not decide.
    Unknown,
}

fn strip(text: &str) -> &str {
    text.trim_matches(py_space)
}

fn list(raw: &str) -> Vec<Canon> {
    raw.split(',')
        .map(strip)
        .filter(|item| !item.is_empty())
        .map(|item| Canon::Str(item.into()))
        .collect()
}

/// None for a key whose validator is not one of these.
pub fn check(key: &str, raw: &str) -> Option<Checked> {
    let refused = |text: &str| Checked::Refused(text.into());
    Some(match key {
        "standup_tz" => match careerbrew_purevec::validate_timezone(strip(raw)) {
            Ok(zone) => Checked::Value(Canon::Str(zone)),
            Err(_) => refused(
                "use an IANA time zone such as Europe/Berlin, or empty for the timezone setting",
            ),
        },
        "work_checkouts" => checkouts(raw),
        "work_signin_probe" => {
            let raw = strip(raw);
            if raw.chars().count() > 500 || raw.contains(['\n', '\r', '\0']) {
                refused("use one line of at most 500 characters")
            } else if !raw.is_empty() && careerbrew_vault::cli::editor_argv(raw).is_err() {
                refused("the command has an unclosed quote")
            } else {
                Checked::Value(Canon::Str(raw.into()))
            }
        }
        "work_steps" => steps(raw),
        "jobs_weakest_first" => {
            let areas = list(raw);
            let known = ["coding", "system-design", "behavioral"];
            let valid = areas.iter().enumerate().all(|(at, area)| {
                matches!(area, Canon::Str(name) if known.contains(&name.as_str()))
                    && !areas[..at].contains(area)
            });
            if valid {
                Checked::Value(Canon::List(areas))
            } else {
                refused("rank coding, system-design or behavioral once each, weakest first")
            }
        }
        "jobs_last_funnel" => funnel(raw),
        "indie_session_model" => session_model(raw),
        _ => return None,
    })
}

fn checkouts(raw: &str) -> Checked {
    let mut paths = Vec::new();
    for path in raw.split(',').map(strip).filter(|path| !path.is_empty()) {
        if path != "careerbrew" && !path.starts_with('/') && !path.starts_with("~/") {
            let head: String = path.chars().take(40).collect();
            return Checked::Refused(format!(
                "{}: use careerbrew (its own checkout) or a full path such as ~/apps/notes",
                py_repr(&head)
            ));
        }
        let path = Canon::Str(path.into());
        if !paths.contains(&path) {
            paths.push(path);
        }
    }
    Checked::Value(Canon::List(paths))
}

/// The words for a step list that no parser here or in Python reads.
pub(crate) const UNREAD_STEPS: &str = "the JSON list does not parse, or nests too deep";

/// Deeper than the parser reads. A step list is three levels at most.
fn too_deep(raw: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(raw)
        .is_err_and(|error| error.to_string().starts_with("recursion limit"))
}

fn steps(raw: &str) -> Checked {
    let raw = if raw.trim_start_matches(py_space).starts_with('[') {
        match careerbrew_vault::json_yaml::json_read(raw) {
            Ok(value) => value,
            // Python refuses it too: broken text, or deeper than any step list.
            Err(_) if !careerbrew_vault::json_yaml::is_python_json(raw) || too_deep(raw) => {
                return Checked::Refused(UNREAD_STEPS.into())
            }
            Err(_) => return Checked::Unknown,
        }
    } else {
        Canon::List(list(raw))
    };
    let parsed =
        careerbrew_workday::steps::validate(&careerbrew_setup::value::from_canon(&raw), "settings");
    match (raw, parsed) {
        (Canon::List(items), Ok(steps)) => items
            .into_iter()
            .zip(steps)
            .map(|(raw, step)| match raw {
                Canon::Map(_) => Some(raw),
                _ => Some(Canon::Str(step.get("step")?.as_str()?.into())),
            })
            .collect::<Option<Vec<_>>>()
            .map_or(Checked::Unknown, |items| Checked::Value(Canon::List(items))),
        (_, Err(error)) => Checked::Refused(error.message.to_string()),
        _ => Checked::Unknown,
    }
}

fn funnel(raw: &str) -> Checked {
    let counts: Vec<&str> = raw.split(',').map(strip).collect();
    let digits =
        |count: &&str| (1..=9).contains(&count.len()) && count.bytes().all(|b| b.is_ascii_digit());
    if counts.len() != 4 || !counts.iter().all(digits) {
        return Checked::Refused(
            "give four counts of up to nine digits: applied, screen, onsite, offer".into(),
        );
    }
    let Ok(values) = counts
        .iter()
        .map(|count| count.parse::<u64>())
        .collect::<Result<Vec<_>, _>>()
    else {
        return Checked::Unknown;
    };
    if values.windows(2).any(|pair| pair[0] < pair[1]) {
        return Checked::Refused("each stage count must be at most the previous count".into());
    }
    Checked::Value(Canon::List(
        values.into_iter().map(|n| Canon::Int(n.into())).collect(),
    ))
}

/// `models.session_models()`: the aliases in the file's order.
fn session_model(raw: &str) -> Checked {
    let Ok(ctx) = Context::from_env() else {
        return Checked::Unknown;
    };
    let path = careerbrew_voice::models::config_dir().join("models.yaml");
    let Ok(config) = ctx.store().read_yaml(&path, Canon::Null, false) else {
        return Checked::Unknown;
    };
    let mut known: Vec<String> = Vec::new();
    let section = match &config {
        Canon::Map(pairs) => pairs
            .iter()
            .rev()
            .find(|(key, _)| matches!(key, Canon::Str(k) if k == "session_models")),
        _ => None,
    };
    if let Some((_, Canon::Map(aliases))) = section {
        for (alias, model) in aliases {
            if let (Canon::Str(alias), Canon::Str(model)) = (alias, model) {
                let alias = strip(alias);
                if !alias.is_empty()
                    && !strip(model).is_empty()
                    && !known.iter().any(|k| k == alias)
                {
                    known.push(alias.to_owned());
                }
            }
        }
    }
    if known.iter().any(|alias| alias == raw) {
        Checked::Value(Canon::Str(raw.into()))
    } else {
        let names = if known.is_empty() {
            "(none: config/models.yaml has no session_models)".to_owned()
        } else {
            known.join(", ")
        };
        Checked::Refused(format!("use one of {names}"))
    }
}
