//! Count open migration rows without invoking the CLI or web handlers.
use serde::Deserialize;
use std::{
    collections::BTreeSet,
    fs::File,
    io::Read,
    process::{Command, ExitCode},
};

const LEDGER: &str = "config/handover-ledger.csv";
const HEADER: &str = "command,input,where,class,decision,issue";
const BASE: &str = "refs/remotes/origin/main";

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Class {
    Normal,
    Rare,
    State,
}

#[derive(Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum Decision {
    Port,
    Refuse,
    Done,
}

#[derive(Deserialize)]
struct Row {
    command: String,
    input: String,
    #[serde(rename = "where")]
    source: String,
    class: Class,
    decision: Decision,
    issue: String,
}

impl Row {
    fn key(&self) -> (&str, &str) {
        (&self.command, &self.input)
    }
}

fn read(input: impl Read) -> Result<Vec<Row>, String> {
    let mut csv = csv::Reader::from_reader(input);
    let header = csv.headers().map_err(|error| error.to_string())?;
    if !header.iter().eq(HEADER.split(',')) {
        return Err(format!("expected header {HEADER}"));
    }
    let mut seen = BTreeSet::new();
    let rows = csv
        .deserialize::<Row>()
        .enumerate()
        .map(|(index, row)| {
            let row = row.map_err(|error| error.to_string())?;
            let valid_issue = row
                .issue
                .strip_prefix('#')
                .and_then(|text| text.parse::<u64>().ok())
                .is_some_and(|number| number > 0);
            let valid = match (row.class, row.decision) {
                (Class::Rare, Decision::Port) | (Class::Normal, Decision::Refuse) => false,
                (_, Decision::Port | Decision::Done) => valid_issue,
                (_, Decision::Refuse) => row.issue.is_empty() && row.input.ends_with('.'),
            };
            if !valid
                || [&row.command, &row.input, &row.source]
                    .iter()
                    .any(|field| field.trim().is_empty())
                || !seen.insert((row.command.clone(), row.input.clone()))
            {
                return Err(format!(
                    "invalid or duplicate entry on CSV row {}",
                    index + 2
                ));
            }
            Ok(row)
        })
        .collect::<Result<Vec<_>, String>>()?;
    if rows.is_empty() {
        return Err("ledger must contain at least one row".into());
    }
    Ok(rows)
}

fn open(rows: &[Row]) -> usize {
    rows.iter()
        .filter(|row| row.decision == Decision::Port)
        .count()
}

fn compare(rows: &[Row], base: &[Row]) -> Result<(), String> {
    let keys: BTreeSet<_> = rows.iter().map(Row::key).collect();
    for row in base {
        if !keys.contains(&row.key()) {
            return Err(format!(
                "missing baseline row '{}' / '{}'; keep it and record the closing PR as done",
                row.command, row.input
            ));
        }
    }
    let current = open(rows);
    let previous = open(base);
    if current > previous {
        return Err(format!("open port rows grew from {previous} to {current}"));
    }
    Ok(())
}

fn baseline() -> Result<Option<Vec<Row>>, String> {
    let git = |args: &[&str]| {
        let output = Command::new("git")
            .args(args)
            .output()
            .map_err(|error| error.to_string())?;
        if !output.status.success() {
            return Err(format!(
                "git {} failed: {}",
                args.join(" "),
                String::from_utf8_lossy(&output.stderr).trim()
            ));
        }
        Ok(output.stdout)
    };
    // ls-tree distinguishes first adoption from a failed Git read.
    if git(&["ls-tree", "--name-only", BASE, "--", LEDGER])?.is_empty() {
        return Ok(None);
    }
    let data = git(&["show", &format!("{BASE}:{LEDGER}")])?;
    read(data.as_slice())
        .map(Some)
        .map_err(|error| format!("{BASE}: {error}"))
}

fn print_refusals(rows: &[Row]) {
    for row in rows.iter().filter(|row| row.decision == Decision::Refuse) {
        println!("{}: {}", row.command, row.input);
    }
}

fn check(refusals: bool) -> Result<(), String> {
    let rows = read(File::open(LEDGER).map_err(|error| error.to_string())?)?;
    if refusals {
        print_refusals(&rows);
        return Ok(());
    }
    let mut normal = 0;
    let mut rare = 0;
    let mut state = 0;
    for row in &rows {
        match row.class {
            Class::Normal => normal += 1,
            Class::Rare => rare += 1,
            Class::State => state += 1,
        }
    }
    let port = open(&rows);
    let refuse = rows
        .iter()
        .filter(|row| row.decision == Decision::Refuse)
        .count();
    println!(
        "handover-ledger: {} rows, {normal} normal, {rare} rare, {state} state, {port} port, {refuse} refuse, {} done",
        rows.len(),
        rows.len() - port - refuse
    );
    if let Some(base) = baseline()? {
        compare(&rows, &base)?;
    }
    Ok(())
}

pub(crate) fn command(refusals: bool) -> ExitCode {
    match check(refusals) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{LEDGER}: {error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_open_rows_and_accepts_quoted_messages() {
        let text = format!(
            "{HEADER}\nexample.read,Supported query,read.rs:1,normal,port,#123\n\
             example.read,\"The file is damaged, so restore it.\",read.rs:2,rare,refuse,\n"
        );
        let rows = read(text.as_bytes()).unwrap();
        assert_eq!(open(&rows), 1);
        assert_eq!(rows[1].input, "The file is damaged, so restore it.");
    }

    #[test]
    fn header_only_ledger_fails() {
        assert_eq!(
            read(HEADER.as_bytes()).err().as_deref(),
            Some("ledger must contain at least one row")
        );
    }

    #[test]
    fn baseline_rows_stay_after_their_ports_close() {
        let rows = |entry: &str| {
            read(format!("{HEADER}\n{entry}\nexample.other,Retained example,other.rs:1,state,port,#125\n").as_bytes()).unwrap()
        };
        let base = rows("example.read,Supported query,read.rs:1,normal,port,#123");
        let closed = rows("example.read,Supported query,read.rs:2,normal,done,#124");
        assert_eq!(compare(&base, &base), Ok(()));
        assert_eq!(compare(&closed, &base), Ok(()));
        assert_eq!(open(&closed), 1);
        assert_eq!(
            compare(&closed[1..], &base).unwrap_err(),
            "missing baseline row 'example.read' / 'Supported query'; keep it and record the closing PR as done"
        );
        assert_eq!(
            compare(&base, &closed).unwrap_err(),
            "open port rows grew from 1 to 2"
        );
    }

    #[test]
    fn bad_class_decisions_missing_issues_and_duplicates_fail() {
        for body in [
            "example,Fix it.,example.rs:1,normal,refuse,",
            "example,input,example.rs:1,rare,port,#123",
            "example,input,example.rs:1,state,port,",
            "example,input,example.rs:1,state,done,",
            "example,input,example.rs:1,rare,refuse,",
            "example,input,example.rs:1,state,port,#123\nexample,input,example.rs:2,state,port,#123",
        ] {
            assert!(read(format!("{HEADER}\n{body}\n").as_bytes()).is_err(), "{body}");
        }
    }
}
