//! Record terminal comparisons on the pinned console. Replay only the native side.
use super::common::{self, Home, Observed, Side};
use super::oracle::{answer, next_case, observed, portable_args, result, without_new_lock};
use serde_json::json;

// Each suite uses the helpers its commands need.
#[allow(dead_code)]
pub fn observe_tty(h: &Home, args: &[&str], side: &Side) -> Observed {
    if matches!(side, Side::Native) {
        return common::native_terminal(h, args);
    }
    let key = format!("tty/{}", next_case());
    let inputs = json!([portable_args(h, args), matches!(side, Side::Console)]);
    let saved = answer(&key, json!([super::oracle::start(h, args), inputs]), || {
        let output = common::observe_tty(h, args, side);
        json!({"inputs":inputs,"result":result(&output)})
    });
    assert_eq!(saved["inputs"], inputs, "{key}: stale terminal case");
    observed(saved["result"].clone())
}

#[allow(dead_code)]
pub fn assert_same_tty(h: &Home, args: &[&str], label: &str) {
    let key = format!("terminal/{}", next_case());
    let inputs = json!([portable_args(h, args), label]);
    let saved = answer(&key, json!([super::oracle::start(h, args), inputs]), || {
        let expected = common::observe_tty(h, args, &Side::Python);
        assert_eq!(
            common::observe_tty(h, args, &Side::Console),
            expected,
            "{label}: console"
        );
        json!({"inputs":inputs,"python":result(&expected)})
    });
    assert_eq!(saved["inputs"], inputs, "{key}: stale terminal comparison");
    let mut direct = observe_tty(h, args, &Side::Native);
    // Intentional difference #101: Python printed no line for each source.
    direct.stdout = common::without_source_counts(&direct.stdout);
    if label == "terminal, a note it cannot write" {
        before_staged_note(h, &mut direct);
    }
    assert_ne!(direct.code, Some(64), "{label}: terminal regression");
    let mut expected = saved["python"].clone();
    common::named_json_list(args, &mut expected["stdout"]);
    if args == ["work", "focus"] {
        // Intentional difference #1562. These synthetic tasks have unique
        // sizes. Fill only Python's blank promotion names for those tasks.
        let mut text = expected["stdout"].as_str().unwrap().to_owned();
        for (amount, size, name) in [
            ("1", "0.333333", "collaboration"),
            ("1", "7", "impact"),
            ("1.5", "2.5", "design"),
            ("3", "1", "delivery"),
        ] {
            text = text.replace(
                &format!("promotion bonus {amount} for ) / sqrt({size}h)"),
                &format!("promotion bonus {amount} for {name}) / sqrt({size}h)"),
            );
        }
        expected["stdout"] = text.into();
    }
    let direct = without_new_lock(&json!(args), &expected, result(&direct));
    assert_eq!(direct, expected, "{label}: terminal");
}

/// Intentional difference (#3216): the sync state names a new note and its lines
/// before it writes them, so a stopped write is known later. Python saved none.
#[allow(dead_code)]
fn before_staged_note(h: &Home, direct: &mut Observed) {
    const STATE: &str = "work/memory-sync.json";
    const FILE: &str = "/nonexistent-synthetic/notes.md";
    let text = std::fs::read_to_string(h.data.join(STATE)).unwrap();
    let state: serde_json::Value = serde_json::from_str(&text).unwrap();
    let record = &state["files"][FILE];
    let notes = record["notes"].as_object().unwrap();
    assert!(
        notes.len() == 1 && notes.values().all(|note| note[2] == "add"),
        "{text}"
    );
    // The heading and the one line below it.
    assert_eq!(record["own"].as_array().unwrap().len(), 2, "{text}");
    let recorded =
        format!("{{\n  \"files\": {{\n    \"{FILE}\": {{\n      \"notes\": {{}}\n    }}\n  }}\n}}");
    let row = direct
        .files
        .iter_mut()
        .find(|row| row.starts_with(&format!("{STATE} ")))
        .unwrap();
    *row = common::file_line(STATE, recorded.as_bytes());
}

/// `observe_tty` that answers each `Enter=…) ` prompt with the next reply of
/// the comma-separated list. The recording also holds the console script to
/// the same screen, so a hand-over must leave the terminal to the binary.
#[allow(dead_code)]
pub fn observe_typed(h: &Home, args: &[&str], side: &Side, replies: &str) -> Observed {
    if matches!(side, Side::Native) {
        return common::observe_typed(h, args, side, Some(replies));
    }
    let key = format!("typed/{}", next_case());
    let inputs = json!([portable_args(h, args), replies]);
    let saved = answer(&key, json!([super::oracle::start(h, args), inputs]), || {
        let output = common::observe_typed(h, args, &Side::Python, Some(replies));
        assert_eq!(
            common::observe_typed(h, args, &Side::Console, Some(replies)),
            output,
            "console"
        );
        json!({"inputs":inputs,"result":result(&output)})
    });
    assert_eq!(saved["inputs"], inputs, "{key}: stale terminal case");
    observed(saved["result"].clone())
}
