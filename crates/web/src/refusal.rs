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

/// A part of the one sentence that a command prints only after it tested the
/// cause. It is never a possible cause: the test already said no (#3158).
pub const TESTED: &str = "cannot write to its data folder";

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
        .filter(|sentence| {
            !sentence.contains(TESTED)
                && !sentence.starts_with("A day input is a symbolic link.")
                && !sentence.starts_with("Manual turn stopped. ")
        })
        .collect()
}

/// The sentence of the row of `name` that holds `part`: the refusal site
/// named its own row. None when `name` has no such row.
pub fn named(name: &str, part: &str) -> Option<&'static str> {
    // A manual turn can identify one general check even when its reason
    // covers several rows. Keep unnamed refusals and other commands unchanged.
    let general = name == "day.watch" && GENERAL.iter().any(|&(_, key)| key == part);
    rows()
        .iter()
        .filter(|(commands, _)| {
            (general && commands == "*") || commands.split(';').any(|pattern| names(pattern, name))
        })
        .map(|(_, sentence)| sentence.as_str())
        .find(|sentence| sentence.contains(part))
}

/// The standard-error lines before the machine-read line. Use a general repair
/// when the ledger has no sentence. A refusal site that names its row (`row`) gets
/// that sentence alone. Else the causes are only possible ones: a command
/// can also refuse an input that no row names.
pub fn lines(name: &str, reason: &str, row: Option<&str>) -> String {
    if let Some(sentence) = row.and_then(|part| named(name, part)) {
        return format!("refused: this input is not supported.\nrefused: - {sentence}\n");
    }
    let sentences = sentences(name, reason);
    if sentences.is_empty() {
        return format!("refused: could not understand the input for {name}. Check the arguments with `careerbrew --help` and retry. Nothing was changed.\n");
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
    fn checkup_omits_retired_interpreter_advice() {
        let causes = lines("checkup", "", None);
        assert!(causes.contains("storage key"));
        assert!(!causes.contains(".venv"));
    }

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
    fn a_tested_cause_prints_alone_or_not_at_all() {
        assert!(!lines("day.start", "handler", None).contains(TESTED));
        let alone = lines("day.start", "handler", Some(TESTED));
        assert!(alone.contains(TESTED) && !alone.contains("possible causes"));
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
