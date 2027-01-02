//! Count open migration rows without invoking the CLI or web handlers.
use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    io::Read,
    path::Path,
    process::{Command, ExitCode},
};

/// The program's own lookup, so that the count and the printed text agree.
#[allow(dead_code)]
#[path = "../../crates/web/src/refusal.rs"]
mod refusal;

const LEDGER: &str = "config/handover-ledger.csv";
const ROUTES: &str = "config/native-routes.txt";
const HEADER: &str = "command,input,where,class,decision,issue";
const BASE: &str = "refs/remotes/origin/main";
const CENSUS: &str = "config/python-need.csv";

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

fn read(mut input: impl Read) -> Result<Vec<Row>, String> {
    let mut text = String::new();
    input
        .read_to_string(&mut text)
        .map_err(|error| error.to_string())?;
    if !text.ends_with('\n') {
        return Err("the file must end with a line end".into());
    }
    let mut csv = csv::Reader::from_reader(text.as_bytes());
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
            // `*` names a row that holds for every command.
            let named = row
                .command
                .starts_with(|first: char| first == '*' || first.is_ascii_alphabetic());
            if !valid
                || !named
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

// The sentence is part of the primary key. Accept only the exact replacement
// for a retired repair instruction, and only once.
const REPAIR_KEYS: &[(&str, &str, &str)] = &[
    ("connect;mail.scan;work.collect;work.feed.pull;work.review-ask",
      "The machine has proxy settings this reader cannot use, so select a supported HTTPS proxy or use the Python command.",
      "The machine has proxy settings this reader cannot use, so select a supported HTTPS proxy."),
    ("open;notify.open;serve",
      "No web server can start here, so run `uv sync`, build the web app with `cd web && npm ci && npm run build`, check CAREERBREW_WEB_BIN, and try again.",
      "No web server can start here, so run `scripts/build-native.sh`, build the web app with `cd web && npm ci && npm run build`, check CAREERBREW_WEB_BIN, and try again."),
    ("start",
      "This `careerbrew` program was built from another checkout, so run `uv sync` in this checkout and run `careerbrew start` again.",
      "This `careerbrew` program was built from another checkout, so run `scripts/build-native.sh` and `scripts/install-launcher.sh` in this checkout and run `careerbrew start` again."),
    ("POST /api/drill/voice;POST /api/teach/complete;POST /api/teach/draft;POST /api/teach/feedback",
      "The coaching step cannot run code with this install or exercise folder setting, so run uv sync in the careerbrew folder and start the web app again.",
      "The coaching step cannot run code here, so check the exercise folder and install python3 on PATH (on macOS run `brew install python`) before restarting the web app."),
    ("exercises.check;exercises.submit;exercises.sync",
      "Running solutions needs the checkout Python environment, so run uv sync in the careerbrew folder and run the command again.",
      "Running solutions needs python3 on PATH, so install Python (on macOS run `brew install python`) and try again."),
    ("teach.next;teach.complete;teach.feedback;teach.improvements",
      "An exercise step needs the Python in the checkout, so run uv sync and try again.",
      "An exercise step needs python3 on PATH, so install Python (on macOS run `brew install python`) and try again."),
];

fn compare(rows: &[Row], base: &[Row]) -> Result<usize, String> {
    let mut decisions: BTreeMap<_, _> = rows.iter().map(|row| (row.key(), row.decision)).collect();
    for row in base {
        let Some(decision) = decisions.remove(&row.key()).or_else(|| {
            let &(command, _, updated) = REPAIR_KEYS
                .iter()
                .find(|&&(command, old, _)| row.key() == (command, old))?;
            decisions.remove(&(command, updated))
        }) else {
            return Err(format!(
                "missing baseline row '{}' / '{}'; keep it and record the closing PR as done",
                row.command, row.input
            ));
        };
        if row.decision == Decision::Done && decision == Decision::Port {
            return Err(format!(
                "reopened port row '{}' / '{}'",
                row.command, row.input
            ));
        }
    }
    Ok(rows.len() - base.len())
}

fn baseline(root: &Path) -> Result<Option<Vec<Row>>, String> {
    let git = |args: &[&str]| {
        let output = Command::new("git")
            .current_dir(root)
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
    // Pin both reads to the rows this branch inherited, even if main moves.
    let shared = String::from_utf8(git(&["merge-base", BASE, "HEAD"])?)
        .map_err(|error| error.to_string())?;
    let shared = shared.trim();
    // ls-tree distinguishes first adoption from a failed Git read.
    if git(&["ls-tree", "--name-only", shared, "--", LEDGER])?.is_empty() {
        return Ok(None);
    }
    let data = git(&["show", &format!("{shared}:{LEDGER}")])?;
    read(data.as_slice())
        .map(Some)
        .map_err(|error| format!("{shared}: {error}"))
}

fn print_refusals(rows: &[Row]) {
    for row in rows.iter().filter(|row| row.decision == Decision::Refuse) {
        println!("{}: {}", row.command, row.input);
    }
}

/// The `refuse` rows with a command whose refusal would not print the row's
/// sentence: no command of that name, or a `*` row with no reason for it.
fn unreached<'a>(rows: &'a [Row], routes: &str) -> Vec<&'a Row> {
    let routes: Vec<&str> = routes
        .lines()
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| line.split_whitespace().next())
        .collect();
    let reaches = |row: &Row, pattern: &str| {
        if pattern == "*" {
            return refusal::GENERAL
                .iter()
                .any(|(_, part)| row.input.contains(part));
        }
        pattern == "OTHER *"
            || pattern.starts_with("GET /api/")
            || pattern.starts_with("POST /api/")
            || routes.iter().any(|route| refusal::names(pattern, route))
    };
    rows.iter()
        .filter(|row| row.decision == Decision::Refuse)
        .filter(|row| !row.command.split(';').all(|pattern| reaches(row, pattern)))
        .collect()
}

/// The shape of each row of the Python need count. The count itself takes
/// about 20 minutes, so a broken row must fail here first (#2204).
fn census_rows(text: &str) -> Result<(), String> {
    for (number, line) in text.lines().enumerate().skip(1) {
        let fields = line.split(',').collect::<Vec<_>>();
        let [command, home, "native" | "python", reason] = fields[..] else {
            return Err(format!(
                "{CENSUS}: line {}: not command,home,native|python,reason",
                number + 1
            ));
        };
        if command.is_empty() || home.is_empty() || reason.is_empty() {
            return Err(format!("{CENSUS}: line {}: an empty field", number + 1));
        }
    }
    Ok(())
}

const LAUNCHER: &str = "scripts/install-launcher.sh";

/// The launcher must not default to the native program while an input still
/// needs Python (#2245).
fn default_switch(script: &str, port: usize) -> Result<(), String> {
    if port > 0 && script.lines().any(|line| line == "default=native") {
        return Err(format!(
            "{LAUNCHER} defaults to native while {port} port rows are open; port them first"
        ));
    }
    Ok(())
}

fn check(refusals: bool) -> Result<(), String> {
    let rows = read(File::open(LEDGER).map_err(|error| error.to_string())?)?;
    if refusals {
        print_refusals(&rows);
        return Ok(());
    }
    census_rows(&std::fs::read_to_string(CENSUS).map_err(|error| format!("{CENSUS}: {error}"))?)?;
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
    let base = baseline(Path::new("."))?.unwrap_or_default();
    let new = compare(&rows, &base)?;
    println!(
        "handover-ledger: {} rows, {normal} normal, {rare} rare, {state} state, {port} port, {refuse} refuse, {} done, {new} new",
        rows.len(),
        rows.len() - port - refuse
    );
    let routes = std::fs::read_to_string(ROUTES).map_err(|error| format!("{ROUTES}: {error}"))?;
    let unreached = unreached(&rows, &routes);
    println!(
        "handover-ledger: {} refuse rows whose sentence does not reach the person",
        unreached.len()
    );
    let script =
        std::fs::read_to_string(LAUNCHER).map_err(|error| format!("{LAUNCHER}: {error}"))?;
    default_switch(&script, port)?;
    match unreached.first() {
        None => Ok(()),
        Some(row) => Err(format!(
            "no refusal prints the sentence of '{}' / '{}'; name a command of {ROUTES} or an API route",
            row.command, row.input
        )),
    }
}

pub(crate) fn command(refusals: bool) -> ExitCode {
    match check(refusals) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            if error.starts_with(CENSUS) {
                eprintln!("{error}");
            } else {
                eprintln!("{LEDGER}: {error}");
            }
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod switch_tests {
    #[test]
    fn a_native_default_needs_a_ledger_with_no_port_row() {
        let native = "set -eu\ndefault=native\n";
        assert!(super::default_switch(native, 0).is_ok());
        let error = super::default_switch(native, 2).unwrap_err();
        assert!(error.contains("2 port rows"), "{error}");
        assert!(super::default_switch("default=python\n", 2).is_ok());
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
    fn a_refuse_row_that_names_no_command_is_counted() {
        let rows = read(
            format!(
                "{HEADER}\nday.end;cards.*,\"Broken, so fix it.\",a.rs:1,rare,refuse,\n\
                 day.gone,\"Gone, so fix it.\",a.rs:1,rare,refuse,\n\
                 *,\"Unmapped, so fix it.\",a.rs:1,rare,refuse,\n"
            )
            .as_bytes(),
        )
        .unwrap();
        let routes = "# names\nday.end native\ncards.publish native\n";
        let found: Vec<&str> = unreached(&rows, routes)
            .iter()
            .map(|row| row.command.as_str())
            .collect();
        assert_eq!(found, ["day.gone", "*"]);
    }

    #[test]
    fn a_census_row_needs_all_four_fields() {
        let table = |row: &str| format!("command,home,result,reason\n{row}\n");
        assert_eq!(census_rows(&table("a.b,init,native,handled")), Ok(()));
        for row in [
            "a.b,init,native,",
            "a.b,init,,handled",
            ",init,native,handled",
            "a.b,init,rust,handled",
            "a.b,init,native",
        ] {
            let error = census_rows(&table(row)).unwrap_err();
            assert!(error.contains("line 2"), "{row}: {error}");
        }
    }

    #[test]
    fn header_only_ledger_fails() {
        assert_eq!(
            read(format!("{HEADER}\n").as_bytes()).err().as_deref(),
            Some("ledger must contain at least one row")
        );
    }

    #[test]
    fn a_command_must_start_with_a_letter_or_be_every_command() {
        let row = |command: &str| {
            read(format!("{HEADER}\n{command},input,a.rs:1,state,port,#123\n").as_bytes()).is_ok()
        };
        assert!(row("*"));
        assert!(!row("\\nGET /api/jobs/search"));
    }

    #[test]
    fn a_file_without_a_final_line_end_fails() {
        let text = format!("{HEADER}\nexample.read,input,a.rs:1,state,port,#123");
        assert_eq!(
            read(text.as_bytes()).err().as_deref(),
            Some("the file must end with a line end")
        );
    }

    #[test]
    fn a_repair_may_only_move_to_its_exact_successor_once() {
        for &(command, old, new) in REPAIR_KEYS {
            let row = |input: &str| Row {
                command: command.to_owned(),
                input: input.to_owned(),
                source: "setup.rs".into(),
                class: Class::State,
                decision: Decision::Refuse,
                issue: String::new(),
            };
            assert_eq!(compare(&[row(new)], &[row(old)]), Ok(0));
            assert!(compare(&[row("Other repair.")], &[row(old)]).is_err());
            assert!(compare(&[row(new)], &[row(old), row(new)]).is_err());
            assert!(compare(&[], &[row(old)]).is_err());
        }
    }

    #[test]
    fn baseline_requires_new_main_rows_only_after_the_merge() {
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path();
        let git = |args: &[&str]| {
            let result = Command::new("git")
                .current_dir(root)
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .args([
                    "-c",
                    "user.name=Fixture",
                    "-c",
                    "user.email=fixture@example.com",
                ])
                .args(args)
                .output()
                .unwrap();
            assert!(result.status.success(), "{args:?}: {result:?}");
        };
        git(&["init", "-b", "main"]);
        std::fs::create_dir(root.join("config")).unwrap();
        let initial = format!("{HEADER}\nexample.read,Read,read.rs:1,normal,done,#123\n");
        std::fs::write(root.join(LEDGER), &initial).unwrap();
        git(&["add", LEDGER]);
        git(&["commit", "-m", "shared row"]);
        git(&["branch", "topic"]);
        let added = "example.write,Write,write.rs:1,normal,done,#124\n";
        std::fs::write(root.join(LEDGER), format!("{initial}{added}")).unwrap();
        git(&["commit", "-am", "new main row"]);
        git(&["update-ref", BASE, "HEAD"]);
        git(&["checkout", "topic"]);
        git(&["commit", "--allow-empty", "-m", "unrelated work"]);

        let base = baseline(root).unwrap().unwrap();
        let unchanged = read(File::open(root.join(LEDGER)).unwrap()).unwrap();
        assert_eq!(compare(&unchanged, &base), Ok(0));
        let reopened = read(initial.replace("done", "port").as_bytes()).unwrap();
        assert!(compare(&reopened, &base)
            .unwrap_err()
            .contains("reopened port row"));

        git(&["merge", "--no-edit", "main"]);
        let merged = baseline(root).unwrap().unwrap();
        assert_eq!(
            compare(
                &read(File::open(root.join(LEDGER)).unwrap()).unwrap(),
                &merged
            ),
            Ok(0)
        );
        assert!(compare(&unchanged, &merged)
            .unwrap_err()
            .contains("missing baseline row 'example.write'"));
    }

    #[test]
    fn baseline_rows_stay_after_their_ports_close() {
        let rows = |entry: &str| {
            read(format!("{HEADER}\n{entry}\nexample.other,Retained example,other.rs:1,state,port,#125\n").as_bytes()).unwrap()
        };
        let base = rows("example.read,Supported query,read.rs:1,normal,port,#123");
        let closed = rows("example.read,Supported query,read.rs:2,normal,done,#124");
        assert_eq!(compare(&base, &base), Ok(0));
        assert_eq!(compare(&closed, &base), Ok(0));
        assert_eq!(compare(&base, &base[1..]), Ok(1));
        assert_eq!(open(&closed), 1);
        assert_eq!(
            compare(&closed[1..], &base).unwrap_err(),
            "missing baseline row 'example.read' / 'Supported query'; keep it and record the closing PR as done"
        );
        assert_eq!(
            compare(&base, &closed).unwrap_err(),
            "reopened port row 'example.read' / 'Supported query'"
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
