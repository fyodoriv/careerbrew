//! The status sheet step (#42) against a stub connector with a synthetic
//! sheet.

use careerbrew_live::status_sheet::{check, plan};
use serde_json::{json, Value};

/// The stub connector: one tab, read and written by A1 cell.
struct Sheet(Vec<Vec<String>>);

impl Sheet {
    fn new(rows: &[[&str; 4]]) -> Self {
        let own = |row: &[&str; 4]| row.iter().map(|cell| (*cell).to_owned()).collect();
        Self(rows.iter().map(own).collect())
    }

    fn read(&self) -> Value {
        json!(self.0)
    }

    fn write(&mut self, writes: &Value) {
        for write in writes.as_array().unwrap() {
            let cell = write["cell"].as_str().unwrap().rsplit('!').next().unwrap();
            let column = (cell.as_bytes()[0] - b'A') as usize;
            let row: usize = cell[1..].parse().unwrap();
            self.0[row - 1][column] = write["value"].as_str().unwrap().to_owned();
        }
    }
}

const HEADER: [&str; 4] = ["Item", "Owner", "PRs", "Status"];

fn config() -> Value {
    json!({
        "id": "sheet-1", "tab": "Week", "owner": "Sam Lee",
        "pr_column": "PRs", "status_column": "Status",
    })
}

fn items() -> Value {
    json!([{
        "item": "Ship the export",
        "prs": ["tool#4 export: https://example.com/4"],
        "status": "The export is in review.",
    }])
}

fn cells(out: &Value) -> Vec<&str> {
    let writes = out["writes"].as_array().unwrap();
    writes.iter().map(|w| w["cell"].as_str().unwrap()).collect()
}

#[test]
fn only_the_two_columns_of_the_own_row_are_written_and_read_back() {
    let mut sheet = Sheet::new(&[
        ["Team week", "", "", ""],
        HEADER,
        ["Ship the export", "Sam Leeds", "", "theirs"],
        ["Ship  the Export ", "sam lee", "", "old"],
    ]);
    let out = plan(&config(), &sheet.read(), &items()).unwrap();
    assert_eq!(cells(&out), ["'Week'!C4", "'Week'!D4"]);
    let before = check(&config(), &sheet.read(), &items()).unwrap();
    assert_eq!(before["wrong"].as_array().unwrap().len(), 2);
    sheet.write(&out["writes"]);
    assert_eq!(sheet.0[2][3], "theirs");
    assert_eq!(sheet.0[3][2], "• tool#4 export: https://example.com/4");
    let after = check(&config(), &sheet.read(), &items()).unwrap();
    assert_eq!(after["wrong"], json!([]));
}

#[test]
fn a_moved_row_is_found_by_its_text() {
    let sheet = Sheet::new(&[
        HEADER,
        ["Another item", "Sam Lee", "", ""],
        ["Third item", "Kim", "", ""],
        ["Ship the export", "Sam Lee", "", ""],
    ]);
    let out = plan(&config(), &sheet.read(), &items()).unwrap();
    assert_eq!(cells(&out), ["'Week'!C4", "'Week'!D4"]);
}

#[test]
fn a_row_found_twice_or_not_at_all_is_named_and_not_written() {
    let sheet = Sheet::new(&[
        HEADER,
        ["Ship the export", "Sam Lee", "", ""],
        ["Ship the export", "Sam Lee", "", ""],
    ]);
    let mut wanted = items();
    wanted
        .as_array_mut()
        .unwrap()
        .push(json!({"item": "Gone item", "status": "Done."}));
    let out = plan(&config(), &sheet.read(), &wanted).unwrap();
    assert_eq!(out["writes"], json!([]));
    assert_eq!(
        out["skipped"],
        json!([
            {"item": "Ship the export", "reason": "found twice or more (rows 2, 3)"},
            {"item": "Gone item", "reason": "not found"},
        ])
    );
}

#[test]
fn rows_below_the_cutline_are_left_and_a_formula_is_refused() {
    let sheet = Sheet::new(&[
        HEADER,
        ["Ship the export", "Sam Lee", "", ""],
        ["Below the line", "", "", ""],
        ["Old item", "Sam Lee", "", ""],
    ]);
    let mut config = config();
    config["cutline"] = json!("below the line");
    let wanted = json!([
        {"item": "Old item", "status": "Done."},
        {"item": "Ship the export", "status": "=1+1"},
    ]);
    let out = plan(&config, &sheet.read(), &wanted).unwrap();
    assert_eq!(out["writes"], json!([]));
    assert_eq!(out["skipped"].as_array().unwrap().len(), 2);
}

#[test]
fn a_missing_header_stops_the_step() {
    let sheet = Sheet::new(&[["Item", "Owner", "PRs", "Notes"]]);
    let error = plan(&config(), &sheet.read(), &items()).unwrap_err();
    assert!(error.contains("no row holds the headers"), "{error}");
}

#[test]
fn a_row_that_is_gone_at_read_back_is_not_verified() {
    let mut sheet = Sheet::new(&[HEADER, ["Ship the export", "Sam Lee", "", ""]]);
    let out = plan(&config(), &sheet.read(), &items()).unwrap();
    sheet.write(&out["writes"]);
    let done = check(&config(), &sheet.read(), &items()).unwrap();
    assert_eq!(done["verified"], json!(true));
    sheet.0[1][0] = "Renamed".to_owned();
    let gone = check(&config(), &sheet.read(), &items()).unwrap();
    assert_eq!(gone["wrong"], json!([]));
    assert_eq!(gone["verified"], json!(false));
}

/// An input that no command may wait for.
struct Unread;

impl std::io::Read for Unread {
    fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
        panic!("the input was read")
    }
}

#[test]
fn help_and_wrong_arguments_answer_without_reading_the_input() {
    let run = |args: &[&str]| {
        let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
        careerbrew_live::status_sheet::execute_from(&args, Unread)
    };
    assert_eq!(run(&["--help"]), 0);
    assert_eq!(run(&["-h"]), 0);
    assert_eq!(run(&[]), 2);
    assert_eq!(run(&["write"]), 2);
    assert_eq!(run(&["plan", "--help"]), 2);
}
