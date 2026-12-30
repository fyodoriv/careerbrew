//! The native argument reader against pinned argparse answers (#1835).
//! `argparse_inputs.json` holds the command arguments, groups and help
//! fingerprints from the Python reference registry. Add only inputs
//! that the pinned Python parser supports, then record `argparse_parity`
//! with the hosted `record-steps` job. Keep native-only additions out.
//! Use `jq -c .` to compact the downloaded answers before committing them.
use careerbrew_cli::args::{read, Read, Value};
use careerbrew_cli::registry::{Json, Registry};
use careerbrew_day::sha256_hex;
use serde_json::Value as J;
use std::collections::BTreeMap;
use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::LazyLock;

mod common;
#[path = "common/oracle.rs"]
mod oracle;

/// Parses each argument list as `cli.main` does, without running a handler.
const ORACLE: &str = r#"
import contextlib, io, json, math, sys
from careerbrew import cli

parser = cli.build_parser()


def plain(value):
    # JSON has no NaN or infinity.
    return str(value) if isinstance(value, float) and not math.isfinite(value) else value


out = []
for argv, names in json.load(sys.stdin):
    said, shown = io.StringIO(), io.StringIO()
    try:
        with contextlib.redirect_stderr(said), contextlib.redirect_stdout(shown):
            args, unknown = parser.parse_known_args(argv)
            if unknown:
                if args.cmd == "data" and getattr(args, "sub", "") == "set":
                    parser.error("invalid data set arguments")
                parser.error("unrecognized arguments: " + " ".join(unknown))
        out.append({"ok": {name: plain(getattr(args, name, None)) for name in names}})
    except SystemExit as stop:
        if stop.code == 0:
            out.append({"help": shown.getvalue()})
        else:
            out.append({"error": said.getvalue().split(": error: ", 1)[1].rstrip("\n")})
json.dump(out, sys.stdout)
"#;

const CASES: usize = 200;
const INPUTS: &str = include_str!("argparse_inputs.json");

fn pinned_inputs() -> Json {
    careerbrew_cli::registry::parse(INPUTS).unwrap()
}

fn added_options<'a>(reg: &'a Registry, pinned: &Json) -> BTreeMap<&'a str, Vec<&'a str>> {
    let rows = pinned.get("rows").unwrap().as_array().unwrap();
    reg.rows
        .iter()
        .filter_map(|row| {
            let name = row.get("name")?.as_str()?;
            let original = rows.iter().find(|old| old.get("name") == row.get("name"))?;
            let old = original.get("args")?.as_array()?;
            let mut added: Vec<_> = row
                .get("args")?
                .as_array()?
                .iter()
                .filter_map(|arg| {
                    let flag = arg.get("flag")?.as_str()?;
                    (!arg.get("required").is_some_and(Json::truthy)
                        && !old
                            .iter()
                            .any(|item| item.get("flag").and_then(Json::as_str) == Some(flag)))
                    .then_some(flag)
                })
                .collect();
            // #3349: specs adds this native option outside the registry.
            if name == "learn.concepts" {
                added.push("--json");
            }
            (!added.is_empty()).then_some((name, added))
        })
        .collect()
}

fn usage_without_added_options(usage: &str, added: &[&str]) -> String {
    // Match a standalone optional argument, including a value in brackets.
    // Keep groups joined by "|" so an original flag cannot be dropped.
    static OPTIONAL_USAGE: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"\[(--?[A-Za-z0-9][A-Za-z0-9_-]*)(?:\s+(?:[^\[\]|]|\[[^\[\]|]*\])*)?\]")
            .unwrap()
    });
    OPTIONAL_USAGE
        .replace_all(usage, |option: &regex::Captures<'_>| {
            if added.contains(&option.get(1).unwrap().as_str()) {
                String::new()
            } else {
                option[0].to_owned()
            }
        })
        .split_ascii_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Drops native options from the matches of an ambiguous short form.
fn error_without_added_options(message: &str, added: &[&str]) -> String {
    let Some((head, matches)) = message.split_once(" could match ") else {
        return message.to_owned();
    };
    let kept: Vec<_> = matches
        .split(", ")
        .filter(|option| !added.contains(option))
        .collect();
    format!("{head} could match {}", kept.join(", "))
}

/// A new option can make a short form ambiguous (`--g`: `--group` or the new
/// `--goal`). Python knew one match, so give the same words with that one.
fn with_the_one_old_option(message: &str, rest: &[String], added: &[&str]) -> Option<Vec<String>> {
    let (short, _) = message
        .strip_prefix("ambiguous option: ")?
        .split_once(" could match ")?;
    let short = short.split('=').next()?;
    let kept = error_without_added_options(message, added);
    let (_, old) = kept.split_once(" could match ")?;
    if old.is_empty() || old.contains(", ") {
        return None;
    }
    let long = |word: &String| match word.strip_prefix(short) {
        Some(end) if end.is_empty() || end.starts_with('=') => format!("{old}{end}"),
        _ => word.clone(),
    };
    Some(rest.iter().map(long).collect())
}

fn help_without_added_options(help: &str, added: &[&str]) -> Option<String> {
    let (usage, body) = help.split_once("\n\n")?;
    let usage = usage_without_added_options(usage, added);
    let mut omit = false;
    let words = body.lines().filter(|line| {
        if !line.starts_with("   ") {
            omit = line
                .strip_prefix("  ")
                .and_then(|entry| entry.split_ascii_whitespace().next())
                .is_some_and(|word| added.contains(&word.trim_end_matches(',')));
        }
        !omit
    });
    Some(
        std::iter::once(usage.as_str())
            .chain(words)
            .flat_map(str::split_ascii_whitespace)
            .collect::<Vec<_>>()
            .join(" "),
    )
}

fn help_matches(actual: &str, expected: &J, pinned: Option<&Json>, added: &[&str]) -> bool {
    let Some(expected) = expected.get("help").and_then(J::as_str) else {
        return false;
    };
    if sha256_hex(actual) == expected {
        return true;
    }
    let Some(pinned) = pinned.filter(|_| !added.is_empty()) else {
        return false;
    };
    pinned.get("exact").and_then(Json::as_str) == Some(expected)
        && help_without_added_options(actual, added).is_some_and(|help| {
            pinned
                .get("words")
                .and_then(Json::as_str)
                .is_some_and(|words| words == sha256_hex(&help))
        })
}

/// Lists that other suites send to a handler, so Python's reading of each
/// one is compared here.
const NAMED: &[(&str, &[&str])] = &[
    ("approvals.decide", &["aaaa0001", "maybe"]),
    ("pair.join", &["KEY", "extra"]),
    ("notify.act", &["n-0004", "open"]),
    (
        "day.handoff",
        &["add", "--link", "u", "lessons", "synthetic"],
    ),
    (
        "day.handoff",
        &["add", "lessons", "--link", "u", "synthetic"],
    ),
    ("work.promise.step", &["promise-aaaa1111", "review", "x"]),
    ("jobs.log", &["Synthetic Co", "practice", "lunch"]),
    ("machine.set", &["--label", "--", "personal"]),
    ("work.priority.set", &["p", "--rank", "+3"]),
    ("drill.session", &["--count", "1_000"]),
    ("cards.review", &["--count", " 4"]),
    ("indie.review", &["--weeks=04"]),
    ("indie.review", &["--weeks="]),
    ("day.history", &["--days", "0"]),
    ("day.history", &["--days", "abc"]),
    ("telemetry.users", &["--days", "366"]),
    ("indie.measure", &["b", "--value", "-3"]),
    ("indie.bet", &["b", "--success", "-1", "--pivot", "-5"]),
    ("ops.run", &["", "--", "1_000"]),
    ("config.unset", &["--x y"]),
    ("jobs.profession", &["office", "--f"]),
    ("interview", &["--level", "-1", "--help"]),
    ("cards.explain-queue", &[]),
    ("work.priority.set", &["--", "tools", "--rank", "1"]),
    ("ops.run", &["--", "scan", "--help"]),
];

const WORDS: &[&str] = &[
    "x",
    "7",
    "0",
    "-1",
    "+3",
    " 4",
    "1_000",
    "007",
    "1e3",
    ".5",
    "2.50",
    "-.5",
    "nan",
    "a b",
    "",
    "-",
    "--",
    "-h",
    "--help",
    "--he",
    "-x",
    "--zz",
    "--zz=1",
    "--=1",
    "-=1",
    "-h=1",
    "-hx",
    "=v",
    "q'uote",
    "true",
    "-a b",
    "--x y",
    "\u{661}\u{662}",
    "04",
    "-3",
    "366",
];

struct Rng(u64);

impl Rng {
    fn below(&mut self, limit: usize) -> usize {
        // A fixed linear congruential generator: every run tries the same lists.
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 33) % limit as u64) as usize
    }

    fn pick<'a>(&mut self, from: &[&'a str]) -> &'a str {
        from[self.below(from.len())]
    }
}

/// One argument list for a command with these flags and choices.
fn list(rng: &mut Rng, flags: &[(&str, bool)], choices: &[&str]) -> Vec<String> {
    let mut out = Vec::new();
    let value = |rng: &mut Rng| {
        if !choices.is_empty() && rng.below(2) == 0 {
            rng.pick(choices).to_owned()
        } else {
            rng.pick(WORDS).to_owned()
        }
    };
    for _ in 0..rng.below(6) {
        if flags.is_empty() || rng.below(2) == 0 {
            out.push(value(rng));
            continue;
        }
        let (flag, takes) = flags[rng.below(flags.len())];
        let flag = match rng.below(4) {
            0 => &flag[..2 + rng.below(flag.len() - 1)],
            _ => flag,
        };
        if rng.below(4) == 0 {
            out.push(format!("{flag}={}", value(rng)));
        } else {
            out.push(flag.to_owned());
            if takes && rng.below(5) != 0 {
                out.push(value(rng));
            }
        }
    }
    out
}

fn same(native: &Value, python: &J) -> bool {
    match (native, python) {
        (Value::Missing, J::Null) => true,
        // The registry leaves out a default of 0.
        (Value::Missing, J::Number(b)) => b.as_i64() == Some(0),
        (Value::List(items), J::Null) => items.is_empty(),
        (Value::Flag(a), J::Bool(b)) => a == b,
        (Value::Int(a), J::Number(b)) => b.as_i64() == Some(*a),
        (Value::Number(a), J::Number(b)) => a.trim().parse::<f64>().ok() == b.as_f64(),
        (Value::Number(a), J::String(b)) => a
            .trim()
            .parse::<f64>()
            .is_ok_and(|a| !a.is_finite() && a.to_string().eq_ignore_ascii_case(b)),
        (Value::Text(a), J::String(b)) => a == b,
        (Value::Text(a), J::Number(b)) => *a == b.to_string(),
        (Value::List(a), J::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| b.as_str() == Some(a))
        }
        _ => false,
    }
}

/// The two stops that are the native reader's own (`args/argparse.rs`).
fn native_only(message: &str) -> bool {
    message.ends_with(": use 0 or a larger number")
        || message.ends_with(": use a smaller plain number")
}

#[test]
fn exercise_number_is_a_native_only_option() {
    let reg = Registry::load().unwrap();
    let args = |flag: &str| read(&reg, "exercises.list", &[flag.into(), "016".into()]).unwrap();
    assert!(
        matches!(args("--number"), Read::Parsed(parsed) if parsed.text("number") == Some("016"))
    );
    assert!(matches!(args("--num"), Read::Error(_)));
}

#[test]
fn every_command_reads_its_arguments_as_argparse_does() {
    let reg = Registry::load().unwrap();
    let mut rng = Rng(1835);
    let mut cases = Vec::new();
    let inputs = pinned_inputs();
    let added = added_options(&reg, &inputs);
    let pinned_help = inputs.get("help").unwrap();
    for row in inputs.get("rows").unwrap().as_array().unwrap() {
        let name = row.get("name").and_then(Json::as_str).unwrap();
        let args = row.get("args").and_then(Json::as_array).unwrap();
        let text =
            |arg: &'_ Json, key: &str| arg.get(key).and_then(Json::as_str).map(str::to_owned);
        let names: Vec<String> = args.iter().filter_map(|a| text(a, "name")).collect();
        let flags: Vec<(&str, bool)> = args
            .iter()
            .filter_map(|a| {
                let flag = a.get("flag").and_then(Json::as_str)?;
                Some((flag, a.get("kind").and_then(Json::as_str) != Some("flag")))
            })
            .collect();
        let choices: Vec<&str> = args
            .iter()
            .filter_map(|a| a.get("choices").and_then(Json::as_array))
            .flatten()
            .filter_map(Json::as_str)
            .collect();
        for _ in 0..CASES {
            cases.push((name, list(&mut rng, &flags, &choices), names.clone()));
        }
        for (_, rest) in NAMED.iter().filter(|(command, _)| *command == name) {
            let rest = rest.iter().map(|&word| word.to_owned()).collect();
            cases.push((name, rest, names.clone()));
        }
    }
    let asked: Vec<_> = cases
        .iter()
        .map(|(name, rest, names)| {
            let mut argv: Vec<String> = name.split('.').map(str::to_owned).collect();
            argv.extend(rest.iter().cloned());
            (argv, names.as_slice())
        })
        .collect();

    let recorded = oracle::answer("generated-arguments", serde_json::json!(asked), || {
        record_arguments(&asked)
    });
    let answers = recorded["answers"].as_array().unwrap();
    let indexes = recorded["indexes"].as_array().unwrap();
    assert_eq!(indexes.len(), cases.len());

    let mut wrong = Vec::new();
    let mut counts = [0usize; 3];
    for ((name, rest, names), index) in cases.iter().zip(indexes) {
        let want = &answers[index.as_u64().unwrap() as usize];
        let mut got = read(&reg, name, rest).unwrap();
        if let Read::Error(message) = &got {
            let options = added.get(name).map_or(&[][..], Vec::as_slice);
            if let Some(rest) = with_the_one_old_option(message, rest, options) {
                got = read(&reg, name, &rest).unwrap();
            }
        }
        let agrees = match &got {
            Read::Parsed(parsed) => {
                counts[0] += 1;
                want.get("ok")
                    .is_some_and(|ok| names.iter().all(|n| same(parsed.get(n), &ok[n])))
            }
            // Only where Python takes the words.
            Read::Error(message) if native_only(message) => want.get("ok").is_some(),
            Read::Error(message) => {
                counts[1] += 1;
                let options = added.get(name).map(Vec::as_slice).unwrap_or_default();
                let message = error_without_added_options(message, options);
                want.get("error").and_then(J::as_str) == Some(message.as_str())
            }
            Read::Help => {
                counts[2] += 1;
                reg.help(&name.replace('.', " ")).is_some_and(|help| {
                    // Check native additions (#776, #1309) before comparing Python help.
                    // Intentional difference (#27): the new `day start --fix` help.
                    let repaired;
                    // #3053: the block of native options is below the page.
                    let help = help
                        .find("\nnative options:\n")
                        .map_or(help, |end| &help[..end]);
                    let help = if *name == "day.start" {
                        repaired = common::recorded_repair_help(help);
                        repaired.as_str()
                    } else if *name == "cards.next" {
                        help.strip_suffix(
                            "  --answer ID    show the answer and any explanation after recall\n",
                        )
                        .unwrap()
                    } else if *name == "exercises.list" {
                        help.strip_suffix(
                            "  --number N    open one exercise without its solution\n",
                        )
                        .unwrap()
                    } else {
                        help
                    };
                    help_matches(
                        help,
                        want,
                        pinned_help.get(name),
                        added.get(name).map_or(&[], Vec::as_slice),
                    )
                })
            }
        };
        if !agrees {
            wrong.push(format!(
                "{name} {rest:?}\n  native {got:?}\n  python {want}"
            ));
        }
    }
    assert!(
        wrong.is_empty(),
        "{} of {} differ:\n{}",
        wrong.len(),
        cases.len(),
        wrong[..wrong.len().min(25)].join("\n")
    );
    assert!(
        counts.iter().all(|count| *count > 500),
        "parsed, errors, help: {counts:?}"
    );
}

/// Many generated inputs show the same help page. Keep each answer once.
fn record_arguments(asked: &[(Vec<String>, &[String])]) -> J {
    let h = parser_home();
    let mut python = Command::new(common::repo().join(".venv/bin/python"));
    common::base(&mut python, &h);
    let mut python = python
        .args(["-P", "-s", "-B", "-c", ORACLE])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let body = serde_json::to_vec(asked).unwrap();
    let mut stdin = python.stdin.take().unwrap();
    let writer = std::thread::spawn(move || stdin.write_all(&body));
    let out = python.wait_with_output().unwrap();
    writer.join().unwrap().unwrap();
    assert!(out.status.success());
    let wanted: Vec<J> = serde_json::from_slice(&out.stdout).unwrap();
    let mut keys = std::collections::HashMap::new();
    let mut answers = Vec::new();
    let indexes: Vec<_> = wanted
        .into_iter()
        .map(|mut answer| {
            // The full help includes platform names. Record its exact bytes
            // as a digest so the portable fixture holds no platform marker.
            if let Some(help) = answer.get("help").and_then(J::as_str) {
                answer["help"] = J::String(sha256_hex(help));
            }
            *keys.entry(answer.to_string()).or_insert_with(|| {
                let index = answers.len();
                answers.push(answer);
                index
            })
        })
        .collect();
    serde_json::json!({"answers": answers, "indexes": indexes})
}

fn parser_home() -> common::Home {
    oracle::prepare_setup(&common::Setup {
        id: "argparse-parity",
        cli: &[],
        files: &[(".plaintext", "")],
    })
}

fn parser_output(command: &mut Command, columns: &str) -> J {
    let out = command.env("COLUMNS", columns).output().unwrap();
    serde_json::json!({
        "code": out.status.code(),
        "stdout": String::from_utf8(out.stdout).unwrap(),
        "stderr": String::from_utf8(out.stderr).unwrap(),
    })
}

fn record_error(h: &common::Home, args: &[&str], columns: &str) -> J {
    parser_output(
        common::python(h, args).env("CAREERBREW_NATIVE", "off"),
        columns,
    )
}

fn native_parser(h: &common::Home, args: &[&str], columns: &str) -> J {
    let mut cmd = Command::new(common::BIN);
    common::base(&mut cmd, h);
    parser_output(
        cmd.args(args)
            .env("CAREERBREW_NATIVE_PYTHON", "/nonexistent/python"),
        columns,
    )
}

fn usage_and_diagnostic(output: &J) -> Option<(&str, &str)> {
    output["stderr"]
        .as_str()?
        .strip_suffix('\n')?
        .rsplit_once('\n')
}

fn wider_usage_matches(actual: &J, pinned: &J, added: &[&str]) -> bool {
    if actual == pinned {
        return true;
    }
    let Some(((usage, diagnostic), (old_usage, old_diagnostic))) =
        usage_and_diagnostic(actual).zip(usage_and_diagnostic(pinned))
    else {
        return false;
    };
    !added.is_empty()
        && actual["code"] == pinned["code"]
        && actual["stdout"] == pinned["stdout"]
        && diagnostic == old_diagnostic
        && usage_without_added_options(usage, added) == usage_without_added_options(old_usage, &[])
}

#[test]
fn an_added_option_keeps_original_flags_help_and_diagnostics() {
    let original = "usage: careerbrew demo [-h] [--old VALUE] item\n\noptions:\n  -h, --help    show help\n  --old VALUE   keep this description\n";
    let expanded = "usage: careerbrew demo [-h]\n       [--old VALUE] [--format [STYLE]] item\n\noptions:\n  -h, --help        show help\n  --old VALUE       keep this description\n  --format [STYLE]  pick a format\n                    with a second line\n";
    let wanted = serde_json::json!({"help": sha256_hex(original)});
    let fingerprints = careerbrew_cli::registry::parse(
        &serde_json::json!({
            "exact": sha256_hex(original),
            "words": sha256_hex(&original.split_ascii_whitespace().collect::<Vec<_>>().join(" "))
        })
        .to_string(),
    )
    .unwrap();
    let added = ["--format"];
    assert!(help_matches(expanded, &wanted, Some(&fingerprints), &added));
    assert!(!help_matches(
        &expanded.replace("[--old VALUE] ", ""),
        &wanted,
        Some(&fingerprints),
        &added
    ));

    let missing_item = "careerbrew demo: error: the following arguments are required: item\n";
    let diagnostic = |usage: &str| {
        serde_json::json!({
            "code": 2,
            "stdout": "",
            "stderr": format!("{}\n{missing_item}", usage.split_once("\n\n").unwrap().0)
        })
    };
    let pinned = diagnostic(original);
    let actual = diagnostic(expanded);
    assert!(wider_usage_matches(&actual, &pinned, &added));
    let missing_flag = diagnostic(&expanded.replace("[--old VALUE] ", ""));
    assert!(!wider_usage_matches(&missing_flag, &pinned, &added));
    let mut wrong = actual;
    wrong["code"] = J::from(64);
    assert!(!wider_usage_matches(&wrong, &pinned, &added));
    wrong["code"] = J::from(2);
    wrong["stderr"] = J::String(
        wrong["stderr"]
            .as_str()
            .unwrap()
            .replace("required: item", "required:  item"),
    );
    assert!(!wider_usage_matches(&wrong, &pinned, &added));
}

/// A parse error reads as argparse words it, at any terminal width.
#[test]
fn parser_errors_match_python_at_other_widths() {
    let h = parser_home();
    let reg = Registry::load().unwrap();
    let inputs = pinned_inputs();
    let added = added_options(&reg, &inputs);
    let rows = inputs.get("rows").unwrap().as_array().unwrap();
    let mut cases = Vec::new();
    for row in rows {
        let name = row.get("name").and_then(|n| n.as_str()).unwrap();
        cases.push((name, Vec::new()));
        for arg in row.get("args").and_then(|a| a.as_array()).unwrap() {
            let kind = arg.get("kind").and_then(|k| k.as_str());
            let flag = arg.get("flag").and_then(|k| k.as_str());
            if let Some(flag) = flag {
                if kind == Some("int") || kind == Some("choice") {
                    cases.push((name, vec![flag, "zz"]));
                }
            }
        }
    }
    // Switch values and a prefix that matches two flags.
    cases.extend([
        ("checkup", vec!["--offline=yes"]),
        ("indie.review", vec!["--json=1"]),
        ("start", vec!["--no-w"]),
    ]);
    // Every command whose one positional lists choices.
    for row in rows {
        let name = row.get("name").and_then(|n| n.as_str()).unwrap();
        let args = row.get("args").and_then(|a| a.as_array()).unwrap();
        let positional: Vec<_> = args.iter().filter(|a| a.get("flag").is_none()).collect();
        if positional.len() == 1 && positional[0].get("choices").is_some() {
            cases.push((name, vec!["zz"]));
        }
    }
    // A missing value and a number outside a list of numbers.
    cases.extend([
        ("indie.review", vec!["--weeks"]),
        ("indie.review", vec!["--weeks", "--json"]),
        ("indie.review", vec!["--weeks", "30"]),
    ]);
    let mut served = 0;
    let mut wrong = Vec::new();
    let inputs: Vec<_> = cases
        .iter()
        .enumerate()
        .map(|(at, (name, rest))| {
            let args = name
                .split('.')
                .chain(rest.iter().copied())
                .collect::<Vec<_>>();
            (args, ["120", "50"][at % 2])
        })
        .collect();
    let parse_errors: Vec<_> = inputs
        .iter()
        .zip(&cases)
        .map(|((args, cols), (name, rest))| {
            // A valid list could launch a handler. Stop at the reader for those.
            let words: Vec<_> = rest.iter().map(|word| (*word).to_owned()).collect();
            if !matches!(read(&reg, name, &words).unwrap(), Read::Error(_)) {
                return J::Null;
            }
            let said = native_parser(&h, args, cols);
            if said["code"] == 2 && said["stderr"].as_str().unwrap().starts_with("usage: ") {
                said
            } else {
                J::Null
            }
        })
        .collect();
    let recorded = oracle::answer("parser-widths", serde_json::json!(inputs), || {
        inputs
            .iter()
            .zip(&parse_errors)
            .map(|((args, cols), said)| {
                if said.is_null() {
                    J::Null
                } else {
                    record_error(&h, args, cols)
                }
            })
            .collect::<J>()
    });
    let answers = recorded.as_array().unwrap();
    assert_eq!(answers.len(), parse_errors.len());
    for ((((args, cols), said), want), (name, _)) in
        inputs.iter().zip(&parse_errors).zip(answers).zip(&cases)
    {
        served += usize::from(!want.is_null());
        if !wider_usage_matches(said, want, added.get(name).map_or(&[], Vec::as_slice)) {
            wrong.push(format!("{args:?} at {cols}:\n{said}\n{want}"));
        }
    }
    assert!(
        wrong.is_empty(),
        "{} of {served}:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
    assert!(served > 30, "only {served} errors served");
}

/// Compare the original diagnostic when a known group gains subcommands.
/// Extra choices can wrap the usage onto another line.
fn group_expansion_matches(help: &str, actual: &J, pinned: &J) -> Option<bool> {
    let live_usage = help.split_once("\n\n")?.0;
    let current = live_usage.split_once('{')?.1.split_once('}')?.0;
    let (old_usage, old_diagnostic) = usage_and_diagnostic(pinned)?;
    let (prefix, choices) = old_diagnostic.split_once(" (choose from ")?;
    let old = choices.strip_suffix(')')?;
    let old_words: Vec<_> = old.split(", ").collect();
    let current_words: Vec<_> = current.split(',').collect();
    if current_words == old_words {
        return Some(actual == pinned);
    }
    let old_in_current: Vec<_> = current_words
        .iter()
        .copied()
        .filter(|word| old_words.contains(word))
        .collect();
    if old_in_current != old_words {
        return Some(false);
    }

    let (actual_usage, actual_diagnostic) = usage_and_diagnostic(actual)?;
    let old_choices = format!("{{{}}}", old_words.join(","));
    let expected_usage = old_usage.replacen(&old_choices, &format!("{{{current}}}"), 1);
    let expected_diagnostic = format!("{prefix} (choose from {})", current_words.join(", "));
    Some(
        actual["code"] == pinned["code"]
            && actual["stdout"] == pinned["stdout"]
            && actual_diagnostic == expected_diagnostic
            && actual_usage
                .split_ascii_whitespace()
                .eq(expected_usage.split_ascii_whitespace()),
    )
}

#[test]
fn an_added_native_subcommand_preserves_the_pinned_group_error() {
    let pinned = serde_json::json!({
        "code": 2, "stdout": "",
        "stderr": "usage: careerbrew demo [-h] {one,two} ...\ncareerbrew demo: error: argument sub: invalid choice: 'zz' (choose from one, two)\n"
    });
    let help = "usage: careerbrew demo [-h] {one,native-only,two} ...\n\nDemo";
    let actual = serde_json::json!({
        "code": 2, "stdout": "",
        "stderr": "usage: careerbrew demo [-h]\n    {one,native-only,two} ...\ncareerbrew demo: error: argument sub: invalid choice: 'zz' (choose from one, native-only, two)\n"
    });
    assert_eq!(group_expansion_matches(help, &actual, &pinned), Some(true));
    assert_eq!(group_expansion_matches(help, &pinned, &pinned), Some(false));
    let mut stale_choices = actual.clone();
    stale_choices["stderr"] = J::String(
        stale_choices["stderr"]
            .as_str()
            .unwrap()
            .replace("one, native-only, two", "one, two"),
    );
    assert_eq!(
        group_expansion_matches(help, &stale_choices, &pinned),
        Some(false)
    );
    let mut wrong = actual;
    wrong["stderr"] = J::String(
        wrong["stderr"]
            .as_str()
            .unwrap()
            .replace("invalid choice", "invalid  choice"),
    );
    assert_eq!(group_expansion_matches(help, &wrong, &pinned), Some(false));
}

/// A word that names no command of a group in the pinned Python parser.
#[test]
fn unknown_commands_match_python() {
    let h = parser_home();
    let reg = Registry::load().unwrap();
    let pinned = pinned_inputs();
    let groups = pinned.get("groups").unwrap().as_array().unwrap();
    let inputs: Vec<_> = groups
        .iter()
        .enumerate()
        .map(|(at, group)| {
            let group = group.as_str().unwrap();
            let mut args: Vec<&str> = group.split_whitespace().collect();
            args.push("zz");
            (args, ["80", "120", "50"][at % 3])
        })
        .collect();
    let recorded = oracle::answer("unknown-commands", serde_json::json!(inputs), || {
        inputs
            .iter()
            .map(|(args, cols)| record_error(&h, args, cols))
            .collect::<J>()
    });
    let answers = recorded.as_array().unwrap();
    assert_eq!(answers.len(), inputs.len());
    let mut wrong = Vec::new();
    for (((args, columns), want), group) in inputs.iter().zip(answers).zip(groups) {
        let said = native_parser(&h, args, columns);
        let agrees = reg
            .help(group.as_str().unwrap())
            .and_then(|help| group_expansion_matches(help, &said, want))
            == Some(true);
        if !agrees {
            wrong.push(format!("{args:?}:\n{said}\n{want}"));
        }
    }
    assert!(
        wrong.is_empty(),
        "{} of {}:\n{}",
        wrong.len(),
        groups.len(),
        wrong.join("\n")
    );
    assert!(groups.len() > 30, "only {} groups", groups.len());
}
