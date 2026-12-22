//! Local filters for the job-switch skill. Read one JSON array from stdin.
//! Only a successful board request writes supplied text to stdout.
use careerbrew_setup::redaction::py_space;
use serde_json::Value;
use std::collections::HashMap;
use std::io::{self, Write};
use std::process::ExitCode;

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#x27;")
}

fn stage_board(ranked: &[Value]) -> Result<String, String> {
    // Keep first-seen stage order and the supplied order within each stage.
    let mut positions = HashMap::new();
    let mut columns = Vec::new();
    for row in ranked {
        let company = row["company"].as_str().ok_or("invalid ranked row")?;
        let stage = match row.get("stage") {
            None => "",
            Some(value) => value
                .as_str()
                .ok_or("invalid stage")?
                .trim_matches(py_space),
        };
        let stage = if stage.is_empty() {
            "Stage to confirm"
        } else {
            stage
        };
        let index = *positions.entry(stage).or_insert_with(|| {
            columns.push((stage, String::new()));
            columns.len() - 1
        });
        columns[index]
            .1
            .push_str(&format!("<li>{}</li>", escape(company)));
    }
    let mut board = String::from("<div class=\"stage-board\">");
    for (stage, items) in columns {
        board.push_str(&format!(
            "<section><h3>{}</h3><ol>{items}</ol></section>",
            escape(stage)
        ));
    }
    board.push_str("</div>");
    Ok(board)
}

fn validate_study_weeks(weeks: &[Value]) -> Result<(), String> {
    for (index, week) in weeks.iter().enumerate() {
        let row = index + 1;
        let round = |block: &str| -> Result<String, String> {
            let (label, _) = week[block]
                .as_str()
                .and_then(|value| value.split_once(':'))
                .filter(|(label, task)| {
                    !label.trim_matches(py_space).is_empty()
                        && !task.trim_matches(py_space).is_empty()
                })
                .ok_or_else(|| format!("study row {row}: {block} needs a round type and a task"))?;
            Ok(careerbrew_tutor::casefold(label)
                .split(py_space)
                .filter(|word| !word.is_empty())
                .collect::<Vec<_>>()
                .join(" "))
        };
        if round("main")? == round("side")? {
            return Err(format!(
                "study row {row}: main and side need different interview round types"
            ));
        }
    }
    Ok(())
}

fn run() -> Result<(), String> {
    let mut args = std::env::args_os().skip(1);
    let command = args.next();
    let mode = match (command.as_deref().and_then(|s| s.to_str()), args.next()) {
        (Some(mode @ ("board" | "weeks")), None) => mode,
        _ => return Err("usage: switch-report board|weeks < rows.json".into()),
    };
    let rows: Vec<Value> =
        serde_json::from_reader(io::stdin().lock()).map_err(|_| "expected a JSON array")?;
    if mode == "weeks" {
        return validate_study_weeks(&rows);
    }
    let board = stage_board(&rows)?;
    io::stdout()
        .lock()
        .write_all(board.as_bytes())
        .map_err(|_| "cannot write stage board".into())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(reason) => {
            eprintln!("{reason}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn every_ranked_row_appears_once_in_stage_order() {
        let mut rows: Vec<_> = (1..=7)
            .map(|i| json!({"company":format!("Sample {i}"),"stage":"Warm-up"}))
            .collect();
        rows.insert(1, json!({"company":"A & B","stage":"Top pick"}));
        rows.push(json!({"company":"<Sample>","stage":""}));
        let board = stage_board(&rows).unwrap();
        let items: String = (1..=7).map(|i| format!("<li>Sample {i}</li>")).collect();
        assert_eq!(board.matches("<li>").count(), rows.len());
        assert_eq!(board, format!("<div class=\"stage-board\"><section><h3>Warm-up</h3><ol>{items}</ol></section><section><h3>Top pick</h3><ol><li>A &amp; B</li></ol></section><section><h3>Stage to confirm</h3><ol><li>&lt;Sample&gt;</li></ol></section></div>"));
    }

    #[test]
    fn escape_stage_names_and_keep_invalid_rows_out() {
        let board = stage_board(&[
            json!({"company":"a","stage":" <'&\"> "}),
            json!({"company":"b"}),
        ])
        .unwrap();
        assert!(board.contains("<h3>&lt;&#x27;&amp;&quot;&gt;</h3>"));
        assert!(board.contains("<h3>Stage to confirm</h3>"));
        assert_eq!(
            stage_board(&[json!({"company":"hidden"}), json!({})]).unwrap_err(),
            "invalid ranked row"
        );
    }

    #[test]
    fn require_distinct_rounds_in_every_week() {
        let mut weeks = vec![
            json!({"main":"System design: design a queue", "side":"Behavioral: rehearse a conflict story"});
            12
        ];
        validate_study_weeks(&weeks).unwrap();
        for label in ["system DESIGN", " SYSTEM\t design "] {
            weeks[11]["side"] = json!(format!("{label}: review queue sizing"));
            assert_eq!(
                validate_study_weeks(&weeks).unwrap_err(),
                "study row 12: main and side need different interview round types"
            );
        }
    }

    #[test]
    fn both_blocks_need_a_label_and_task() {
        for block in ["main", "side"] {
            for bad in [
                json!(""),
                json!("Behavioral"),
                json!("Behavioral:  "),
                json!(": rehearse a story"),
                Value::Null,
            ] {
                let mut week =
                    json!({"main":"Coding: trace a traversal","side":"Design: outline a queue"});
                week[block] = bad;
                assert_eq!(
                    validate_study_weeks(&[week]).unwrap_err(),
                    format!("study row 1: {block} needs a round type and a task")
                );
            }
        }
    }
}
