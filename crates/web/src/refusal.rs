//! The sentences a refused input prints (#2148). Each `refuse` row of the
//! hand-over ledger says what is wrong and what to do next. `cargo xtask
//! handover-ledger` includes this file too, so it counts the rows that no
//! refusal can print with the same rules.
use std::sync::OnceLock;

/// A row's commands and its sentence.
type Row = (String, String);

fn rows() -> &'static [Row] {
    static ROWS: OnceLock<Vec<Row>> = OnceLock::new();
    ROWS.get_or_init(|| {
        csv::Reader::from_reader(&include_bytes!("../../../config/handover-ledger.csv")[..])
            .records()
            .filter_map(Result::ok)
            .filter(|row| row.get(4) == Some("refuse"))
            .filter_map(|row| Some((row.get(0)?.to_owned(), row.get(1)?.to_owned())))
            .collect()
    })
}

/// The rows for every command (`*`) that a hand-over reason names, by a part
/// of their sentence. The caller of a refusal knows only the reason.
pub const GENERAL: &[(&str, &str)] = &[
    ("home", "data folder is unavailable"),
    ("home", "doubled or trailing slash"),
    ("registry", "command list is incomplete"),
    ("policy", "plugin policy cannot be read"),
    ("policy", "machine file holds an unknown role"),
    ("redaction", "redaction rules or error text"),
    ("terminal", "current terminal encoding"),
    ("argv", "argument is not valid UTF-8"),
];

/// The `GET` and `POST` patterns of the rows.
pub fn api_patterns() -> Vec<&'static str> {
    rows()
        .iter()
        .flat_map(|(commands, _)| commands.split(';'))
        .filter(|pattern| pattern.starts_with("GET ") || pattern.starts_with("POST "))
        .collect()
}

/// True when `pattern`, one command of a row, names `name`. A final `*`
/// matches any rest, and `OTHER` any method but GET and POST.
pub fn names(pattern: &str, name: &str) -> bool {
    if pattern == "OTHER *" {
        return name
            .split_once(' ')
            .is_some_and(|(method, _)| method != "GET" && method != "POST");
    }
    match pattern.strip_suffix('*') {
        Some(start) => !pattern.starts_with('*') && name.starts_with(start),
        None => pattern == name,
    }
}

/// The sentences for a refusal of `name` (a command such as `day.results`,
/// or a request such as `GET /api/today`) for `reason`. A reason that a `*`
/// row names is the cause, so that row is printed alone.
pub fn sentences(name: &str, reason: &str) -> Vec<&'static str> {
    let general: Vec<&str> = rows()
        .iter()
        .filter(|(commands, sentence)| {
            commands == "*"
                && GENERAL
                    .iter()
                    .any(|(id, part)| *id == reason && sentence.contains(part))
        })
        .map(|(_, sentence)| sentence.as_str())
        .collect();
    if !general.is_empty() {
        return general;
    }
    rows()
        .iter()
        .filter(|(commands, _)| commands.split(';').any(|pattern| names(pattern, name)))
        .map(|(_, sentence)| sentence.as_str())
        .collect()
}

/// The standard-error lines before the machine-read line. Empty when the
/// ledger has no sentence. The causes are only possible ones: a command can
/// also refuse an input that no row names.
pub fn lines(name: &str, reason: &str) -> String {
    let sentences = sentences(name, reason);
    if sentences.is_empty() {
        return String::new();
    }
    sentences.iter().fold(
        "refused: this input is not supported.\n\
         refused: possible causes; it may be none of these:\n"
            .to_owned(),
        |text, sentence| text + "refused: - " + sentence + "\n",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_general_part_names_one_row_and_each_general_row_has_a_part() {
        let general: Vec<&str> = rows()
            .iter()
            .filter(|(commands, _)| commands == "*")
            .map(|(_, sentence)| sentence.as_str())
            .collect();
        for (_, part) in GENERAL {
            assert_eq!(
                general.iter().filter(|s| s.contains(part)).count(),
                1,
                "{part}"
            );
        }
        for sentence in &general {
            assert!(
                GENERAL.iter().any(|(_, part)| sentence.contains(part)),
                "{sentence}"
            );
        }
    }

    #[test]
    fn patterns_match_a_command_a_family_and_another_method() {
        assert!(names("day.end", "day.end"));
        assert!(!names("day.end", "day.ending"));
        assert!(names("cards.*", "cards.publish"));
        assert!(names("GET /api/focus/*", "GET /api/focus/next"));
        assert!(names("OTHER *", "PUT /api/goals"));
        assert!(!names("OTHER *", "GET /api/goals"));
        assert!(!names("*", "day.end"));
    }
}
