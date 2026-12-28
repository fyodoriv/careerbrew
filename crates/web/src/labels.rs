//! The words a person reads for an id (#1624). Every page shows `x_label`, never `x`; the id stays for links, keys,
//! and typed commands. This is the one place that turns an id into words: web code never maps them itself.
//!
//! The server adds the labels only when a request carries [`HEADER`] (the web app does), so every other answer stays
//! byte for byte as it was.

use crate::http::{Request, Response};
use crate::json::{self, J};

pub const HEADER: &str = "X-Careerbrew-Labels";

/// The goals form posts its answer back, so it takes no extra fields.
const POSTED_BACK: &str = "/api/goals";

/// Fields whose value is an id or a setting value. `name` counts only for an action or argument name (it holds a dot or an underscore).
const ID_FIELDS: [&str; 19] = [
    "id", "key", "kind", "status", "state", "source", "level", "stage", "area", "role", "topic",
    "value", "reading", "origin", "tier", "chosen", "metric", "health", "allowed",
];

/// Words the plain rule would spell wrong.
const WORDS: [(&str, &str); 4] = [
    ("tasks-md", "TASKS.md"),
    ("github-issues", "GitHub issues"),
    ("gh", "GitHub"),
    ("ok", "OK"),
];

const ACRONYMS: [&str; 11] = [
    "ai", "api", "ci", "llm", "mcp", "ml", "mrr", "pm", "pr", "sql", "url",
];

/// The fields whose keys are ids that a page shows.
const ID_MAPS: [&str; 5] = [
    "ai_policy",
    "by_source",
    "by_topic",
    "step_share",
    "suggested",
];

/// An id as words: `work.feed_sync` reads "Work feed sync".
pub fn label(id: &str) -> String {
    if let Some((_, words)) = WORDS.iter().find(|(known, _)| *known == id) {
        return (*words).to_owned();
    }
    let parts = id.split(['.', '_', '-']).filter(|part| !part.is_empty());
    let mut out = String::new();
    for (at, part) in parts.enumerate() {
        if at > 0 {
            out.push(' ');
        }
        if ACRONYMS.contains(&part) {
            out.push_str(&part.to_ascii_uppercase());
        } else if at == 0 {
            let mut chars = part.chars();
            out.extend(chars.next().map(|c| c.to_ascii_uppercase()));
            out.push_str(chars.as_str());
        } else {
            out.push_str(part);
        }
    }
    out
}

/// A "v" and digits with dots is a version number, not an id.
fn is_version(text: &str) -> bool {
    text.strip_prefix('v').is_some_and(|rest| {
        rest.starts_with(|c: char| c.is_ascii_digit())
            && rest.bytes().all(|b| b.is_ascii_digit() || b == b'.')
    })
}

/// Prose, dates, paths, and names the owner typed (capitals, spaces) are not ids.
fn id_shaped(text: &str) -> bool {
    !is_version(text)
        && text.len() <= 60
        && text.starts_with(|c: char| c.is_ascii_lowercase())
        && text
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._-".contains(&b))
}

/// Adds `<field>_label` next to each id, at any depth. A label the view already sent wins.
pub fn add(value: &mut J) {
    match value {
        J::List(items) => items.iter_mut().for_each(add),
        J::Obj(fields) => {
            let mut at = 0;
            while at < fields.len() {
                let (key, item) = &mut fields[at];
                add(item);
                let words = match item {
                    J::Str(id)
                        if id_shaped(id)
                            && (ID_FIELDS.contains(&key.as_str())
                                || (key == "name" && id.contains(['.', '_']))) =>
                    {
                        Some((format!("{key}_label"), J::Str(label(id))))
                    }
                    // A map keyed by id: the words come as a second map.
                    J::Obj(entries) if ID_MAPS.contains(&key.as_str()) => Some((
                        format!("{key}_labels"),
                        J::Obj(
                            entries
                                .iter()
                                .filter(|(id, _)| id_shaped(id))
                                .map(|(id, _)| (id.clone(), J::Str(label(id))))
                                .collect(),
                        ),
                    )),
                    _ => None,
                };
                at += 1;
                if let Some((name, words)) = words {
                    if !fields.iter().any(|(k, _)| *k == name) {
                        fields.insert(at, (name, words));
                        at += 1;
                    }
                }
            }
        }
        _ => {}
    }
}

/// The answer with labels, when the request asks for them and the answer is a JSON body this server can read back.
pub fn answer(req: &Request, mut response: Response) -> Response {
    let json_body = response.status == 200
        && response
            .headers
            .iter()
            .any(|(k, v)| k == "Content-Type" && v == "application/json");
    if req.header(HEADER).is_none() || !json_body || req.path() == POSTED_BACK {
        return response;
    }
    let Some(mut value) = std::str::from_utf8(&response.body)
        .ok()
        .and_then(crate::reads::parse)
    else {
        return response;
    };
    add(&mut value);
    response.body = json::dumps(&value).into_bytes();
    let length = response.body.len().to_string();
    for (name, held) in &mut response.headers {
        if name == "Content-Length" {
            held.clone_from(&length);
        }
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(target: &str, headers: &[(&str, &str)]) -> Request {
        Request {
            method: "GET".to_owned(),
            target: target.to_owned(),
            headers: headers
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect(),
            http09: false,
        }
    }

    #[test]
    fn an_id_reads_as_words() {
        assert_eq!(label("work.feed_sync"), "Work feed sync");
        assert_eq!(label("ci"), "CI");
        assert_eq!(label("work.pm-update"), "Work PM update");
        assert_eq!(label("tasks-md"), "TASKS.md");
        assert!(!id_shaped("v1.2.0"));
        assert!(id_shaped("vault.check"));
        let mut answer = crate::reads::parse(r#"{"by_source": {"gh": 2}}"#).unwrap();
        add(&mut answer);
        assert_eq!(
            json::dumps(&answer),
            r#"{"by_source": {"gh": 2}, "by_source_labels": {"gh": "GitHub"}}"#
        );
    }

    #[test]
    fn labels_sit_next_to_ids_and_nowhere_else() {
        let mut value = crate::reads::parse(
            r#"{"rows": [{"id": "side_project", "kind": "task", "title": "ship it", "name": "Ada"}],
                "name": "config.show", "status": "Not an id", "state": "on", "state_label": "Kept"}"#,
        )
        .unwrap();
        add(&mut value);
        assert_eq!(
            json::dumps(&value),
            r#"{"rows": [{"id": "side_project", "id_label": "Side project", "kind": "task", "kind_label": "Task", "title": "ship it", "name": "Ada"}], "name": "config.show", "name_label": "Config show", "status": "Not an id", "state": "on", "state_label": "Kept"}"#
        );
    }

    #[test]
    fn only_a_request_that_asks_gets_labels() {
        let body = r#"{"kind": "task"}"#;
        let sent = || crate::server::send(200, body.as_bytes().to_vec(), "application/json", &[]);
        let asked = [("x-careerbrew-labels", "1")];
        let plain = answer(&request("/api/today", &[]), sent());
        assert_eq!(plain.body, body.as_bytes());
        let goals = answer(&request("/api/goals", &asked), sent());
        assert_eq!(goals.body, body.as_bytes());
        let labelled = answer(&request("/api/today", &asked), sent());
        assert_eq!(labelled.body, br#"{"kind": "task", "kind_label": "Task"}"#);
        let length = labelled.body.len().to_string();
        assert!(labelled
            .headers
            .iter()
            .any(|(k, v)| k == "Content-Length" && *v == length));
    }
}
