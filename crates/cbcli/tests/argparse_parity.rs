//! The native argument reader against Python's parser, on generated argument
//! lists for every command (#1835). Python parses; nothing runs.
use careerbrew_cli::args::{read, Read, Value};
use careerbrew_cli::registry::{Json, Registry};
use serde_json::Value as J;
use std::io::Write;
use std::process::{Command, Stdio};

mod common;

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
fn every_command_reads_its_arguments_as_argparse_does() {
    let reg = Registry::load().unwrap();
    let mut rng = Rng(1835);
    let mut cases = Vec::new();
    for row in &reg.rows {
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
            (argv, names)
        })
        .collect();

    let home = tempfile::tempdir().unwrap();
    let mut python = Command::new(common::repo().join(".venv/bin/python"))
        .args(["-c", ORACLE])
        .env("CAREERBREW_HOME", home.path())
        .env("COLUMNS", "80")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let body = serde_json::to_vec(&asked).unwrap();
    let mut stdin = python.stdin.take().unwrap();
    let writer = std::thread::spawn(move || stdin.write_all(&body));
    let out = python.wait_with_output().unwrap();
    writer.join().unwrap().unwrap();
    assert!(out.status.success());
    let wanted: Vec<J> = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(wanted.len(), cases.len());

    let mut wrong = Vec::new();
    let mut counts = [0usize; 3];
    for ((name, rest, names), want) in cases.iter().zip(&wanted) {
        let got = read(&reg, name, rest).unwrap();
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
                want.get("error").and_then(J::as_str) == Some(message)
            }
            Read::Help => {
                counts[2] += 1;
                want.get("help").and_then(J::as_str) == reg.help(&name.replace('.', " "))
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

/// A parse error reads as argparse words it, at any terminal width.
#[test]
fn parser_errors_match_python_at_other_widths() {
    let h = common::prepare_setup(&common::Setup {
        id: "handover-parser",
        cli: &[],
        files: &[(".plaintext", "")],
    });
    let reg = careerbrew_cli::registry::Registry::load().unwrap();
    let mut cases: Vec<Vec<String>> = Vec::new();
    for row in &reg.rows {
        let name = row.get("name").and_then(|n| n.as_str()).unwrap();
        let words: Vec<String> = name.split('.').map(str::to_owned).collect();
        cases.push(words.clone());
        for arg in row.get("args").and_then(|a| a.as_array()).unwrap() {
            let kind = arg.get("kind").and_then(|k| k.as_str());
            let flag = arg.get("flag").and_then(|k| k.as_str());
            if let Some(flag) = flag {
                if kind == Some("int") || kind == Some("choice") {
                    let mut case = words.clone();
                    case.extend([flag.to_owned(), "zz".to_owned()]);
                    cases.push(case);
                }
            }
        }
    }
    // A switch with a value, a prefix of two flags, a wrong positional.
    cases.push(["checkup", "--offline=yes"].map(str::to_owned).to_vec());
    cases.push(["indie", "review", "--json=1"].map(str::to_owned).to_vec());
    cases.push(["start", "--no-w"].map(str::to_owned).to_vec());
    // Every command whose one positional lists choices.
    for row in &reg.rows {
        let name = row.get("name").and_then(|n| n.as_str()).unwrap();
        let args = row.get("args").and_then(|a| a.as_array()).unwrap();
        let positional: Vec<_> = args.iter().filter(|a| a.get("flag").is_none()).collect();
        if positional.len() == 1 && positional[0].get("choices").is_some() {
            let mut case: Vec<String> = name.split('.').map(str::to_owned).collect();
            case.push("zz".to_owned());
            cases.push(case);
        }
    }
    // A flag with no value after it.
    cases.push(["indie", "review", "--weeks"].map(str::to_owned).to_vec());
    cases.push(
        ["indie", "review", "--weeks", "--json"]
            .map(str::to_owned)
            .to_vec(),
    );
    // A number outside a list of numbers.
    cases.push(
        ["indie", "review", "--weeks", "30"]
            .map(str::to_owned)
            .to_vec(),
    );
    let mut served = 0;
    let mut wrong = Vec::new();
    for (at, case) in cases.iter().enumerate() {
        let columns = ["120", "50"][at % 2];
        let mut native = Command::new(common::BIN);
        native.args(case);
        common::base(&mut native, &h);
        let native = native.env("COLUMNS", columns).output().unwrap();
        // Only a parse error is compared: a command that runs is another test.
        let said = String::from_utf8_lossy(&native.stderr).into_owned();
        if native.status.code() != Some(2) || !said.starts_with("usage: ") {
            continue;
        }
        let args: Vec<&str> = case.iter().map(String::as_str).collect();
        let want = common::python(&h, &args)
            .env("COLUMNS", columns)
            .env("CAREERBREW_NATIVE", "off")
            .output()
            .unwrap();
        let want = String::from_utf8_lossy(&want.stderr).into_owned();
        served += 1;
        if said != want {
            wrong.push(format!("{case:?} at {columns}:\n{said}---\n{want}"));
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

/// A word that names no command of its group, at every group.
#[test]
fn unknown_commands_match_python() {
    let h = common::prepare_setup(&common::Setup {
        id: "handover-unknown-command",
        cli: &[],
        files: &[(".plaintext", "")],
    });
    let reg = careerbrew_cli::registry::Registry::load().unwrap();
    let mut groups: Vec<String> = Vec::new();
    for row in &reg.rows {
        let name = row.get("name").and_then(|n| n.as_str()).unwrap();
        let words: Vec<&str> = name.split('.').collect();
        for taken in 1..=words.len() {
            let path = words[..taken].join(" ");
            let group = reg
                .help(&path)
                .is_some_and(|page| page.split("\n\n").next().unwrap().contains("} ..."));
            if group && !groups.contains(&path) {
                groups.push(path);
            }
        }
    }
    let mut wrong = Vec::new();
    for (at, group) in groups.iter().enumerate() {
        let columns = ["80", "120", "50"][at % 3];
        let mut args: Vec<&str> = group.split_whitespace().collect();
        args.push("zz");
        let mut native = Command::new(common::BIN);
        native.args(&args);
        common::base(&mut native, &h);
        native
            .env("CAREERBREW_NATIVE_PYTHON", "/nonexistent/python")
            .env("COLUMNS", columns);
        let native = native.output().unwrap();
        let mut want = common::python(&h, &args);
        want.env("CAREERBREW_NATIVE", "off").env("COLUMNS", columns);
        let want = want.output().unwrap();
        let said = String::from_utf8_lossy(&native.stderr).into_owned();
        let want_said = String::from_utf8_lossy(&want.stderr).into_owned();
        if said != want_said || native.status.code() != want.status.code() {
            wrong.push(format!("{args:?}:\n{said}---\n{want_said}"));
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

/// Runs a command on a new terminal and types `argv[1]` at the question.
const ANSWER_PTY: &str = "import os, pty, sys\npid, fd = pty.fork()\nif pid == 0:\n    os.execv(sys.argv[2], sys.argv[2:])\nout = b''\nsent = False\nwhile True:\n    try:\n        chunk = os.read(fd, 65536)\n    except OSError:\n        break\n    if not chunk:\n        break\n    out += chunk\n    if not sent and b'[y/n] ' in out:\n        os.write(fd, (sys.argv[1] + '\\n').encode())\n        sent = True\n_, status = os.waitpid(pid, 0)\nsys.stdout.write(out.decode().replace('\\r\\n', '\\n'))\nsys.exit(os.waitstatus_to_exitcode(status))\n";

/// Python's half of the case in `ported_inputs`: a save that fails at the
/// telemetry question names the file to check.
#[test]
fn python_names_the_file_when_a_save_fails_at_the_question() {
    let args = ["start", "--no-watch", "--no-web", "--no-refresh"];
    // `ANSWER_PTY`, which damages `argv[2]` before it types the answer.
    let damage = "        p, k = sys.argv[2], sys.argv[3]\n        if k == 'folder':\n            os.path.exists(p) and os.remove(p)\n            os.mkdir(p)\n        else:\n            open(p, 'w').write('{')\n        os.write(fd,";
    let script = ANSWER_PTY
        .replace("sys.argv[2], sys.argv[2:]", "sys.argv[4], sys.argv[4:]")
        .replace("        os.write(fd,", damage);
    let mut wrong = Vec::new();
    let answer_lost = "error: could not save the answer; check telemetry.json, then retry";
    let time_lost =
        "error: saved the answer, but not the consent time; check telemetry.json, then retry";
    let settings_lost =
        "error: could not save settings.yaml; check the settings file and local data key, then retry";
    let cases = [
        ("y", "telemetry.json", "text", answer_lost),
        ("n", "telemetry.json", "text", time_lost),
        ("y", "telemetry.json", "folder", answer_lost),
        ("n", "telemetry.json", "folder", time_lost),
        ("y", "settings.yaml", "text", settings_lost),
        ("n", "settings.yaml", "text", settings_lost),
        ("y", "settings.yaml", "folder", settings_lost),
        ("n", "settings.yaml", "folder", settings_lost),
    ];
    for (answer, file, kind, expected) in cases {
        let h = common::prepare_setup(&common::Setup {
            id: "handover-start-question-failed",
            cli: &[],
            files: &[(".plaintext", "")],
        });
        let venv = common::repo().join(".venv/bin/python");
        {
            common::restore(&h);
            let mut cmd = Command::new(&venv);
            cmd.arg("-c")
                .arg(&script)
                .arg(answer)
                .arg(h.data.join(file))
                .arg(kind);
            cmd.arg(&venv).args(["-m", "careerbrew"]).args(args);
            common::base(&mut cmd, &h);
            cmd.env_remove("DO_NOT_TRACK")
                .env("CAREERBREW_POSTHOG_KEY", "phc_canary")
                .env("CAREERBREW_TELEMETRY_URL", "http://127.0.0.1:9");
            cmd.env("CAREERBREW_NATIVE", "off");
            let out = cmd.output().unwrap();
            let text = String::from_utf8_lossy(&out.stdout);
            let case = format!("{answer}, {file} {kind}");
            assert!(text.contains("careerbrew: share"), "{case}: {text}");
            // The question may share its line with the error.
            let said = text
                .lines()
                .find_map(|line| line.find("error: ").map(|at| &line[at..]));
            if said != Some(expected) {
                wrong.push(format!("{case}: said {said:?}"));
            }
            // Python's `start` reads the settings again after the question
            // and stops there.
            let stops = file == "settings.yaml";
            if !stops && out.status.code() != Some(0) {
                wrong.push(format!("{case}: exit {:?}", out.status.code()));
            }
            let settings = std::fs::read_to_string(h.data.join("settings.yaml"));
            if settings.is_ok_and(|text| text.contains("telemetry_consent: 'yes'")) {
                wrong.push(format!("{case}: saved a yes"));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
