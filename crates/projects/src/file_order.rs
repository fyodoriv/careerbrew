//! `work/projects.yaml` keeps the order of the saved file, as Python's dict
//! does (#2006). The records are sorted maps in memory, so a writer takes the
//! order back from the saved file. New keys go to the end, in the order
//! Python inserts them.

use careerbrew_setup::value::{from_canon, to_canon};
use careerbrew_vault::canon::Canon;
use serde_json::{Map, Value};

/// JSON edits address text keys only. Never let a YAML key like null
/// shadow the project named "null". `ordered` copies typed keys from disk.
pub(crate) fn editable(value: &Canon) -> Value {
    match value {
        Canon::Map(pairs) => Value::Object(
            pairs
                .iter()
                .filter_map(|(key, item)| match key {
                    Canon::Str(name) => Some((name.clone(), editable(item))),
                    _ => None,
                })
                .collect(),
        ),
        Canon::List(items) => Value::Array(items.iter().map(editable).collect()),
        other => from_canon(other),
    }
}

/// Python `new_record` and the keys it gets later.
const RECORD: &[&str] = &[
    "incarnation_id",
    "created_at",
    "memory",
    "stale_after_days",
    "sources",
    "tasks",
    "title",
    "group",
    "parent",
    "kind",
    "event_on",
    "proposed",
    "links",
    "updates",
    "archived_at",
];
/// A new promise record: `add_promise` and `sync_pm_promises`.
const PROMISE_RECORD: &[&str] = &[
    "incarnation_id",
    "created_at",
    "memory",
    "stale_after_days",
    "sources",
    "tasks",
    "kind",
    "title",
    "promise",
    "parent",
    "proposed",
    "updates",
    "archived_at",
];
const SOURCE: &[&str] = &[
    "kind",
    "ref",
    "title",
    "parent",
    "via",
    "checked_at",
    "status",
    "reference",
];
const PROMISE: &[&str] = &["event", "to", "due", "made_at", "steps"];
const SENT_PROMISE: &[&str] = &[
    "source",
    "pm_day",
    "identity_digest",
    "event",
    "due",
    "weight",
    "to",
    "made_at",
    "steps",
];
/// Keys a saved promise gets later.
const LATER: &[&str] = &[
    "pm_observation",
    "pm_decision",
    "pm_decision_history",
    "original_due",
    "pm_moved",
    "closed",
    "pm_removed",
];
const DECISION: &[&str] = &[
    "revision",
    "state",
    "day",
    "due",
    "accepted_at",
    "resolution",
    "resolved_at",
];

/// The keys of a new map under `key`, in Python's order.
fn order(key: &str, map: &Map<String, Value>) -> Vec<&'static str> {
    match key {
        "" if map.contains_key("promise") => PROMISE_RECORD.to_vec(),
        "" => RECORD.to_vec(),
        "sources" | "proposed" => SOURCE.to_vec(),
        "updates" => vec!["at", "kind", "text"],
        "promise" if map.contains_key("source") => [SENT_PROMISE, LATER].concat(),
        "promise" => [PROMISE, LATER].concat(),
        "pm_observation" => vec!["day", "revision", "state", "due"],
        "pm_decision" | "pm_decision_history" => DECISION.to_vec(),
        _ => Vec::new(),
    }
}

fn value(old: Option<&Canon>, new: &Value, key: &str) -> Canon {
    // An unchanged value stays as the file holds it.
    if let Some(old) = old.filter(|old| editable(old) == *new) {
        return old.clone();
    }
    match new {
        Value::Object(map) => ordered(old, map, &order(key, map), |name| name.to_owned()),
        Value::Array(items) => {
            let before = match old {
                Some(Canon::List(before)) => before.as_slice(),
                _ => &[],
            };
            let before = before
                .iter()
                .map(|item| (item, editable(item)))
                .collect::<Vec<_>>();
            // A source is known by its kind and ref.
            let same = |a: &Value, b: &Value| {
                a == b || (a["ref"].is_string() && a["ref"] == b["ref"] && a["kind"] == b["kind"])
            };
            Canon::List(
                items
                    .iter()
                    .enumerate()
                    .map(|(at, item)| {
                        let found = before
                            .iter()
                            .find(|(_, old)| same(old, item))
                            .or_else(|| before.get(at));
                        value(found.map(|(old, _)| *old), item, key)
                    })
                    .collect(),
            )
        }
        _ => to_canon(new),
    }
}

/// The saved keys where they are, then the new ones by `rank` and name.
/// `child` names the key that decides the order under a key.
fn ordered<S: AsRef<str>>(
    old: Option<&Canon>,
    new: &Map<String, Value>,
    rank: &[S],
    child: impl Fn(&str) -> String,
) -> Canon {
    let mut out = Vec::new();
    let mut taken = std::collections::BTreeSet::new();
    if let Some(Canon::Map(pairs)) = old {
        for (key, old) in pairs {
            let Canon::Str(name) = key else {
                out.push((key.clone(), old.clone()));
                continue;
            };
            if let Some(new) = new.get(name) {
                taken.insert(name.as_str());
                out.push((key.clone(), value(Some(old), new, &child(name))));
            }
        }
    }
    let mut rest = new
        .iter()
        .filter(|(name, _)| !taken.contains(name.as_str()))
        .collect::<Vec<_>>();
    // The sort is stable, so keys with no rank stay in name order.
    rest.sort_by_key(|(name, _)| {
        rank.iter()
            .position(|k| k.as_ref() == name.as_str())
            .unwrap_or(rank.len())
    });
    for (name, new) in rest {
        out.push((Canon::Str(name.clone()), value(None, new, &child(name))));
    }
    Canon::Map(out)
}

/// The file value `{projects: ...}` for `every`, after the saved `file`.
/// `added` names new projects in the order Python adds them.
pub fn file_value(file: &Canon, every: &Value, added: &[String]) -> Canon {
    let saved = match file {
        Canon::Map(pairs) => pairs
            .iter()
            .find(|(key, _)| matches!(key, Canon::Str(key) if key == "projects"))
            .map(|(_, value)| value),
        _ => None,
    };
    let projects = match every {
        Value::Object(map) => ordered(saved, map, added, |_| String::new()),
        other => to_canon(other),
    };
    Canon::Map(vec![(Canon::Str("projects".into()), projects)])
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn names(value: &Canon) -> Vec<&str> {
        let Canon::Map(pairs) = value else {
            return Vec::new();
        };
        pairs
            .iter()
            .filter_map(|(key, _)| match key {
                Canon::Str(key) => Some(key.as_str()),
                _ => None,
            })
            .collect()
    }

    fn at<'a>(value: &'a Canon, name: &str) -> &'a Canon {
        let Canon::Map(pairs) = value else {
            panic!("not a map")
        };
        let found = pairs
            .iter()
            .find(|(key, _)| *key == Canon::Str(name.into()));
        &found.expect("key").1
    }

    #[test]
    fn saved_keys_stay_and_new_keys_go_to_the_end() {
        let saved = to_canon(&json!({}));
        let first = file_value(&saved, &json!({"zeta": {"tasks": []}}), &[]);
        let next = file_value(
            &first,
            &json!({
                "beta": {"memory": "", "created_at": "c", "promise": {"due": "d", "event": "e"},
                    "kind": "promise", "title": "t"},
                "alpha": {"tasks": [], "incarnation_id": "i"},
                "zeta": {"incarnation_id": "i", "tasks": []},
            }),
            &["beta".to_owned(), "alpha".to_owned()],
        );
        let projects = at(&next, "projects");
        assert_eq!(names(projects), ["zeta", "beta", "alpha"]);
        assert_eq!(names(at(projects, "zeta")), ["tasks", "incarnation_id"]);
        assert_eq!(
            names(at(projects, "beta")),
            ["created_at", "memory", "kind", "title", "promise"]
        );
        assert_eq!(names(at(at(projects, "beta"), "promise")), ["event", "due"]);
    }
}
