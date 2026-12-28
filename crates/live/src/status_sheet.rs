//! The person's own rows in a team status sheet (#42).
//! Off until `work/status-sheet.yaml` exists. The sheet connector of the agent
//! reads and writes the tab; this module says which cells get which text and
//! checks them after the write. Rows are found by owner and item text in a
//! fresh read, never by a saved row number.

use crate::{read_yaml, text};
use serde_json::{json, Value};
use std::io::Read;
use std::path::Path;

const CONFIG: &str = "work/status-sheet.yaml";
const USAGE: &str =
    "usage: careerbrew status-sheet plan|check  (stdin: {\"rows\": [[...]], \"items\": [{\"item\", \"prs\", \"status\"}]})";

fn same(left: &str, right: &str) -> bool {
    let plain = |value: &str| {
        value
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase()
    };
    plain(left) == plain(right)
}

fn column(mut index: usize) -> String {
    let mut name = Vec::new();
    loop {
        name.push(b'A' + (index % 26) as u8);
        if index < 26 {
            break;
        }
        index = index / 26 - 1;
    }
    name.iter().rev().map(|byte| *byte as char).collect()
}

struct Columns {
    header: usize,
    owner: usize,
    item: usize,
    prs: usize,
    status: usize,
}

fn headers(config: &Value) -> Result<[String; 4], String> {
    let get = |key: &str, default: &str| {
        let value = text(config.get(key));
        match (value.is_empty(), default.is_empty()) {
            (false, _) => Ok(value),
            (true, false) => Ok(default.to_owned()),
            (true, true) => Err(format!("{CONFIG} has no {key}")),
        }
    };
    Ok([
        get("owner_column", "Owner")?,
        get("item_column", "Item")?,
        get("pr_column", "")?,
        get("status_column", "")?,
    ])
}

/// The first row that holds all four headers.
fn columns(rows: &[Vec<String>], wanted: &[String; 4]) -> Result<Columns, String> {
    for (header, row) in rows.iter().enumerate() {
        let found = wanted
            .iter()
            .map(|name| {
                let at: Vec<usize> = (0..row.len()).filter(|i| same(&row[*i], name)).collect();
                (name, at)
            })
            .collect::<Vec<_>>();
        if found.iter().any(|(_, at)| at.is_empty()) {
            continue;
        }
        if let Some((name, _)) = found.iter().find(|(_, at)| at.len() > 1) {
            return Err(format!("the header {name} is in two columns"));
        }
        return Ok(Columns {
            header,
            owner: found[0].1[0],
            item: found[1].1[0],
            prs: found[2].1[0],
            status: found[3].1[0],
        });
    }
    Err(format!(
        "no row holds the headers {} (read the whole tab, from A1)",
        wanted.join(", ")
    ))
}

fn grid(value: &Value) -> Result<Vec<Vec<String>>, String> {
    value
        .as_array()
        .ok_or("rows is not a list")?
        .iter()
        .map(|row| {
            let row = row.as_array().ok_or("a row is not a list")?;
            Ok(row.iter().map(|cell| text(Some(cell))).collect())
        })
        .collect()
}

/// The cells to write for `items`, and each item that must not be written.
pub fn plan(config: &Value, rows: &Value, items: &Value) -> Result<Value, String> {
    let rows = grid(rows)?;
    let owner = text(config.get("owner"));
    let tab = text(config.get("tab"));
    if owner.is_empty() || tab.is_empty() {
        return Err(format!("{CONFIG} needs owner and tab"));
    }
    let at = columns(&rows, &headers(config)?)?;
    // The optional cutline: rows from the one that holds this text are not read.
    let cutline = text(config.get("cutline"));
    let end = rows
        .iter()
        .enumerate()
        .skip(at.header + 1)
        .find(|(_, row)| !cutline.is_empty() && row.iter().any(|cell| same(cell, &cutline)))
        .map_or(rows.len(), |(index, _)| index);
    let cell = |row: &[String], index: usize| row.get(index).cloned().unwrap_or_default();
    let quoted = tab.replace('\'', "''");
    let mut writes = Vec::new();
    let mut skipped = Vec::new();
    for entry in items.as_array().ok_or("items is not a list")? {
        let item = text(entry.get("item"));
        let found: Vec<usize> = (at.header + 1..end)
            .filter(|i| {
                same(&cell(&rows[*i], at.owner), &owner) && same(&cell(&rows[*i], at.item), &item)
            })
            .collect();
        let row = match found[..] {
            [row] if !item.is_empty() => row,
            [] => {
                skipped.push(json!({"item": item, "reason": "not found"}));
                continue;
            }
            _ => {
                let numbers: Vec<String> = found.iter().map(|i| (i + 1).to_string()).collect();
                let reason = format!("found twice or more (rows {})", numbers.join(", "));
                skipped.push(json!({"item": item, "reason": reason}));
                continue;
            }
        };
        let mut values = Vec::new();
        // An absent field leaves its column as it is.
        if let Some(prs) = entry.get("prs").and_then(Value::as_array) {
            let bullets: Vec<String> = prs
                .iter()
                .map(|pr| format!("• {}", text(Some(pr))))
                .collect();
            values.push((at.prs, bullets.join("\n")));
        }
        if let Some(status) = entry.get("status").and_then(Value::as_str) {
            values.push((at.status, status.trim().to_owned()));
        }
        if values
            .iter()
            .any(|(_, value)| value.starts_with(['=', '+', '-', '@']))
        {
            let reason = "a text starts like a formula (=, +, -, @)";
            skipped.push(json!({"item": item, "reason": reason}));
            continue;
        }
        for (index, value) in values {
            writes.push(json!({
                "item": item,
                "cell": format!("'{quoted}'!{}{}", column(index), row + 1),
                "now": cell(&rows[row], index),
                "value": value,
            }));
        }
    }
    Ok(json!({"id": text(config.get("id")), "writes": writes, "skipped": skipped}))
}

/// After the write: each cell of a second fresh read that does not hold its
/// text, found by owner and item again. `verified` is false also for an item
/// whose row is now gone or found twice.
pub fn check(config: &Value, rows: &Value, items: &Value) -> Result<Value, String> {
    let again = plan(config, rows, items)?;
    let wrong: Vec<Value> = again["writes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|write| write["now"] != write["value"])
        .cloned()
        .collect();
    let verified = wrong.is_empty() && again["skipped"].as_array().is_none_or(Vec::is_empty);
    Ok(json!({"verified": verified, "wrong": wrong, "skipped": again["skipped"]}))
}

fn run(root: &Path, args: &[String], input: &str) -> Result<(Value, i32), String> {
    let step = match args {
        [step] if step == "plan" || step == "check" => step.as_str(),
        _ => return Err(USAGE.to_owned()),
    };
    let config = read_yaml(root, CONFIG, Value::Null).map_err(|error| error.message)?;
    if config.is_null() {
        return Err(format!("the status sheet is off: no {CONFIG}"));
    }
    let input: Value = serde_json::from_str(input).map_err(|_| USAGE.to_owned())?;
    if step == "plan" {
        return Ok((plan(&config, &input["rows"], &input["items"])?, 0));
    }
    let out = check(&config, &input["rows"], &input["items"])?;
    let code = i32::from(out["verified"] != json!(true));
    Ok((out, code))
}

/// `careerbrew status-sheet plan|check`: JSON in, JSON out.
pub fn execute(args: &[String]) -> i32 {
    execute_from(args, std::io::stdin())
}

/// [`execute`] with a given input, which is read only for `plan` and `check`.
pub fn execute_from(args: &[String], mut stdin: impl Read) -> i32 {
    match args {
        [flag] if flag == "--help" || flag == "-h" => {
            println!("{USAGE}");
            return 0;
        }
        [step] if step == "plan" || step == "check" => {}
        _ => {
            eprintln!("status-sheet: {USAGE}");
            return 2;
        }
    }
    let mut input = String::new();
    let outcome = stdin
        .read_to_string(&mut input)
        .map_err(|error| error.to_string())
        .and_then(|_| {
            let root = crate::root().map_err(|error| error.message)?;
            run(&root, args, &input)
        });
    match outcome {
        Ok((out, code)) => {
            println!("{out}");
            code
        }
        Err(error) => {
            eprintln!("status-sheet: {error}");
            2
        }
    }
}
