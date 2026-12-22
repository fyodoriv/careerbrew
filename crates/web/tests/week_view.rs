//! The planner views answer with Python's bytes, or hand over (#1256). Each case
//! is a made-up home. Python (`.venv`) runs beside the native front on a second
//! copy of it, so no expected answer is written by hand. Synthetic data only.

use careerbrew_vault::transfer::Context;
use careerbrew_web::http::Request;
use careerbrew_web::server::{Outcome, State};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

/// A Friday, so the week covers a weekend and the Monday after it.
const PIN: &str = "2026-11-20T09:20";

/// The routes that every case asks for.
const ROUTES: &[&str] = &[
    "/api/week",
    "/api/focus/today",
    "/api/focus/week",
    "/api/focus/month",
    "/api/focus/tomorrow",
];

/// More requests for the first case.
const EXTRA: &[&str] = &[
    "/api/week?days=1",
    "/api/week?days=5",
    "/api/week?days=14",
    "/api/week?days=99&x=1",
    "/api/week?days=-3",
];

const HOURS: &str = "timezone: America/Toronto\nwork_start: '09:00'\nwork_end: '17:00'\n";
/// Working hours across the hour that a clock change skips or doubles.
const NIGHT: &str = "timezone: America/Toronto\nwork_start: '01:00'\nwork_end: '05:00'\n\
                     work_days: [0, 1, 2, 3, 4, 5, 6]\n";
const LOCK: &str = r#"{"plugins":{"demo":{"origin":"plugin:demo"}}}"#;
const MANIFEST: &str = "plugins/demo/careerbrew-plugin.yaml";

#[derive(PartialEq)]
enum Want {
    /// Every route answers natively with Python's bytes.
    Same,
    /// Every route goes to Python.
    Python,
    /// The week goes to Python; the blocks, which print no offsets, answer.
    WeekPython,
}

struct Case {
    name: &'static str,
    pin: &'static str,
    /// Only `settings.yaml`: no `work/` folder yet.
    bare: bool,
    /// Files written over the home; `cal.ics` is the calendar.
    files: Vec<(&'static str, String)>,
    env: Option<(&'static str, &'static str)>,
    want: Want,
}

fn case(name: &'static str, want: Want) -> Case {
    Case {
        name,
        pin: PIN,
        bare: false,
        files: Vec::new(),
        env: None,
        want,
    }
}

impl Case {
    fn pin(mut self, pin: &'static str) -> Self {
        self.pin = pin;
        self
    }
    fn bare(mut self) -> Self {
        self.bare = true;
        self
    }
    fn file(mut self, name: &'static str, text: impl Into<String>) -> Self {
        self.files.push((name, text.into()));
        self
    }
    fn env(mut self, key: &'static str, value: &'static str) -> Self {
        self.env = Some((key, value));
        self
    }
}

/// A calendar with one event for each set of property lines.
fn ics(events: &[String]) -> String {
    let body: String = events
        .iter()
        .enumerate()
        .map(|(i, lines)| {
            format!("BEGIN:VEVENT\nUID:s{i}\n{lines}\nSUMMARY:Synthetic {i}\nEND:VEVENT\n")
        })
        .collect();
    format!("BEGIN:VCALENDAR\nVERSION:2.0\n{body}END:VCALENDAR\n")
}

/// A timed event in Toronto: `day` as yyyymmdd, the times as hhmm.
fn timed(day: &str, start: &str, end: &str) -> String {
    format!(
        "DTSTART;TZID=America/Toronto:{day}T{start}00\nDTEND;TZID=America/Toronto:{day}T{end}00"
    )
}

fn cases() -> Vec<Case> {
    use Want::{Python, Same, WeekPython};
    let team = |case: Case| {
        case.file("plugins.lock.json", LOCK)
            .file(
                MANIFEST,
                "name: demo\nversion: '1'\nteam_settings: teams.yaml\n",
            )
            .file("plugins/demo/teams.yaml", "team-a: {}\n")
    };
    let ladder =
        fs::read_to_string(repo().join("knowledge/ladders/generic-swe.yaml")).expect("base ladder");
    let metrics = fs::read_to_string(here().join("home/metrics.jsonl")).unwrap();
    let selected = format!("{HOURS}selected_team: synthetic\n");
    let gone = "calendars:\n- {kind: ics, path: '~/none.ics'}\n";
    vec![
        case("base", Same),
        // Dates: before the March clock change, a window into the next year,
        // and a far date.
        case("march", Same).pin("2026-03-06T09:20").file(
            "cal.ics",
            ics(&[
                timed("20260306", "1000", "1100"),
                timed("20260309", "0900", "1200"),
            ]),
        ),
        case("new-year", Same).pin("2026-12-28T09:20").file(
            "cal.ics",
            ics(&[
                timed("20261231", "0900", "1200"),
                timed("20270104", "1000", "1100"),
            ]),
        ),
        case("far", Same)
            .pin("2031-07-15T09:20")
            .file("cal.ics", ics(&[timed("20310716", "1000", "1100")])),
        // A pinned time that the clock skips goes to Python. A doubled one is
        // the first of the two, in Python (`fold=0`) and here.
        case("skipped-pin", Python).pin("2026-03-08T02:30"),
        case("doubled-pin", Same).pin("2026-11-01T01:30"),
        // A schedule time that is skipped or doubled.
        case("skipped-block", WeekPython)
            .pin("2026-03-08T00:30")
            .file("settings.yaml", NIGHT),
        case("doubled-block", WeekPython)
            .pin("2026-11-01T00:30")
            .file("settings.yaml", NIGHT),
        // Calendar shapes.
        case("all-day", Same).file(
            "cal.ics",
            ics(&["DTSTART;VALUE=DATE:20261123\nDTEND;VALUE=DATE:20261124".into()]),
        ),
        case("transparent", Same).file(
            "cal.ics",
            ics(&[timed("20261120", "1000", "1600") + "\nTRANSP:TRANSPARENT"]),
        ),
        case("overlap", Same).file(
            "cal.ics",
            ics(&[
                timed("20261120", "1000", "1200"),
                timed("20261120", "1100", "1400"),
            ]),
        ),
        // Broken rows.
        case("plan-row", Python).file(
            "day/plan-2026-11-19.json",
            r#"{"schedule": [{"task": "t003"}, {"odd": 1}, 7]}"#,
        ),
        case("metrics-row", Python).file("metrics.jsonl", metrics + "{[\n"),
        // Work days: none, and one, so that tomorrow is the eighth day.
        case("no-work-days", Python).file("settings.yaml", format!("{HOURS}work_days: []\n")),
        case("one-work-day", Same).file("settings.yaml", format!("{HOURS}work_days: [4]\n")),
        // Plugins and added knowledge.
        team(case("team-plugin", Python)),
        case("ladder-plugin", Python)
            .file("plugins.lock.json", LOCK)
            .file(
                MANIFEST,
                "name: demo\nversion: '1'\nprovides: {ladders: [ladders]}\n",
            )
            .file("plugins/demo/ladders/generic-swe.yaml", ladder),
        case("extra-knowledge", Python).env("CAREERBREW_EXTRA_KNOWLEDGE", "0"),
        // Other inputs that the port does not serve.
        case("selected-team", Python).file("settings.yaml", selected.clone()),
        case("missing-ladder", Python).file("settings.yaml", format!("{HOURS}ladder: missing\n")),
        case("bad-link", Python).file(
            "work/tasks.yaml",
            "tasks:\n- {id: a, title: A, links: [1]}\n",
        ),
        case("missing-calendar", Python).file("day/calendars.yaml", gone),
        // A home with no `work/` folder: a native answer makes it, a
        // handed-over request does not.
        case("bare", Same).bare(),
        case("bare-selected-team", Python)
            .bare()
            .file("settings.yaml", selected),
        team(case("bare-team-plugin", Python).bare()),
        case("bare-skipped-pin", Python)
            .bare()
            .pin("2026-03-08T02:30"),
        case("bare-extra-knowledge", Python)
            .bare()
            .env("CAREERBREW_EXTRA_KNOWLEDGE", "0"),
        // Refused late, after the planner reads the home.
        case("bare-missing-calendar", Python)
            .bare()
            .file("day/calendars.yaml", gone),
    ]
}

fn here() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/week_view")
}

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn copy(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

/// One copy of the case's home: `data/` and `home/cal.ics` under `top`.
fn make(case: &Case, top: &Path) {
    let data = top.join("data");
    if case.bare {
        fs::create_dir_all(&data).unwrap();
        fs::write(data.join(".plaintext"), "").unwrap();
        fs::write(data.join("settings.yaml"), HOURS).unwrap();
    } else {
        copy(&here().join("home"), &data);
    }
    fs::create_dir_all(top.join("home")).unwrap();
    fs::copy(here().join("cal.ics"), top.join("home/cal.ics")).unwrap();
    for (name, text) in &case.files {
        let path = match *name {
            "cal.ics" => top.join("home/cal.ics"),
            _ => data.join(name),
        };
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
}

/// The variables of one run, for both languages.
fn vars(case: &Case, top: &Path) -> Vec<(&'static str, String)> {
    let at = |rel: &str| top.join(rel).display().to_string();
    let mut vars = vec![
        ("HOME", at("home")),
        ("CAREERBREW_HOME", at("data")),
        ("CAREERBREW_KEY_FILE", at("absent")),
        ("CAREERBREW_NOW", case.pin.to_owned()),
        ("CAREERBREW_EVENTS", "off".to_owned()),
        ("TZ", "UTC".to_owned()),
        ("DO_NOT_TRACK", "1".to_owned()),
    ];
    vars.extend(case.env.map(|(key, value)| (key, value.to_owned())));
    vars
}

/// Runs `script` with `args` in the repo's Python; the printed lines.
fn python(script: &str, vars: &[(&str, String)], args: &[&str]) -> Vec<String> {
    let output = Command::new(repo().join(".venv/bin/python"))
        .current_dir(repo())
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap())
        .envs(vars.iter().map(|(key, value)| (key, value)))
        .arg("-c")
        .arg(script)
        .args(args)
        .output()
        .expect("run .venv/bin/python (uv sync)");
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let text = String::from_utf8(output.stdout).unwrap();
    text.lines().map(str::to_owned).collect()
}

/// What `server.view` answers for each path.
const VIEWS: &str = "
import sys
from urllib.parse import urlsplit
from careerbrew import server
for path in sys.argv[1:]:
    print(server._encode(server.view(urlsplit(path))).decode())
";

/// Sets the variables of one run in this process, and makes its front.
fn front(vars: &[(&str, String)]) -> State {
    std::env::remove_var("CAREERBREW_EXTRA_KNOWLEDGE");
    std::env::remove_var("CAREERBREW_NATIVE_REPO");
    for (key, value) in vars {
        std::env::set_var(key, value);
    }
    let dist = repo().join("web/dist");
    State::new(
        Context::from_env().unwrap(),
        8765,
        Some("synthetic".into()),
        dist,
    )
}

/// One GET through the front, as the browser sends it; None when forwarded.
fn get(state: &State, target: &str) -> Option<(String, String)> {
    let request = Request {
        method: "GET".into(),
        target: target.into(),
        headers: vec![
            ("Host".into(), "127.0.0.1:8765".into()),
            ("X-Careerbrew-Token".into(), "synthetic".into()),
        ],
        http09: false,
    };
    match state.handle(&request, b"") {
        Outcome::Answer(answer) => {
            assert_eq!(answer.status, 200, "{target}");
            let mark = answer.header("X-Careerbrew-Cache").unwrap().to_owned();
            Some((mark, String::from_utf8(answer.body).unwrap()))
        }
        Outcome::Forward(step) => {
            assert!(["rust-17", "rust-09"].contains(&step), "{target}");
            None
        }
    }
}

fn check(case: &Case, paths: &[&str]) {
    let name = case.name;
    let dir = tempfile::tempdir().unwrap();
    let (ours, theirs) = (dir.path().join("native"), dir.path().join("python"));
    make(case, &ours);
    make(case, &theirs);
    let native = |path: &str| match case.want {
        Want::Same => true,
        Want::Python => false,
        Want::WeekPython => !path.starts_with("/api/week"),
    };
    let served: Vec<&str> = paths.iter().copied().filter(|p| native(p)).collect();
    let want = if served.is_empty() {
        Vec::new()
    } else {
        python(VIEWS, &vars(case, &theirs), &served)
    };
    let mut want = want.into_iter();
    let state = front(&vars(case, &ours));
    for path in paths {
        if !native(path) {
            assert_eq!(get(&state, path), None, "{name} {path}");
            continue;
        }
        let (mark, body) =
            get(&state, path).unwrap_or_else(|| panic!("{name} {path} was forwarded"));
        assert_eq!(mark, "miss", "{name} {path}");
        assert_eq!(Some(&body), want.next().as_ref(), "{name} {path}");
        assert_eq!(
            get(&state, path),
            Some(("hit".into(), body)),
            "{name} {path}"
        );
    }
    if case.bare {
        let made = ours.join("data/work").exists();
        assert_eq!(made, !served.is_empty(), "{name}: work/");
        if !served.is_empty() {
            assert!(theirs.join("data/work").exists(), "{name}: Python work/");
        }
    }
}

/// The `day.plan` rows in the home's event log.
fn plan_rows(data: &Path) -> usize {
    let text = fs::read_to_string(data.join("logs/events.jsonl")).unwrap_or_default();
    text.lines()
        .filter(|line| {
            serde_json::from_str::<serde_json::Value>(line).unwrap()["event"] == "day.plan"
        })
        .count()
}

/// A row from another writer, so that the log grows between two requests.
fn grow_log(data: &Path) {
    let log = data.join("logs/events.jsonl");
    fs::create_dir_all(log.parent().unwrap()).unwrap();
    let mut file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log)
        .unwrap();
    writeln!(file, r#"{{"event": "synthetic.other"}}"#).unwrap();
}

/// The Python server's own path, with one cache: the `day.plan` rows after
/// each `<pin> <path>` argument. It grows the log as `grow_log` does.
const ROWS: &str = r#"
import json, os, sys
from urllib.parse import urlsplit
from careerbrew import server
cache = server.ResponseCache()
log = os.path.join(os.environ["CAREERBREW_HOME"], "logs", "events.jsonl")
def rows():
    if not os.path.exists(log):
        return 0
    with open(log) as fh:
        return sum(json.loads(line)["event"] == "day.plan" for line in fh)
for step in sys.argv[1:]:
    pin, path = step.split(" ")
    os.environ["CAREERBREW_NOW"] = pin
    server.respond(cache, urlsplit(path))
    print(rows())
    os.makedirs(os.path.dirname(log), exist_ok=True)
    with open(log, "a") as fh:
        fh.write('{"event": "synthetic.other"}\n')
"#;

/// The `day.plan` rows of each run of requests are the same as Python's: one
/// minute, two minutes, and `tomorrow`. The log grows between the requests.
fn day_plan_rows_match_python() {
    const LATER: &str = "2026-11-20T09:21";
    let runs: [&[(&str, &str)]; 4] = [
        &[
            (PIN, "/api/focus/today"),
            (PIN, "/api/focus/week"),
            (PIN, "/api/focus/month"),
        ],
        &[(PIN, "/api/focus/today"), (LATER, "/api/focus/today")],
        &[(PIN, "/api/focus/week"), (LATER, "/api/focus/month")],
        &[(PIN, "/api/focus/tomorrow")],
    ];
    for steps in runs {
        let case = case("events", Want::Same);
        let dir = tempfile::tempdir().unwrap();
        let (ours, theirs) = (dir.path().join("native"), dir.path().join("python"));
        make(&case, &ours);
        make(&case, &theirs);
        let env = |top: &Path| {
            let mut env = vars(&case, top);
            env.retain(|(key, _)| *key != "CAREERBREW_EVENTS");
            env
        };
        let args: Vec<String> = steps
            .iter()
            .map(|(pin, path)| format!("{pin} {path}"))
            .collect();
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let want: Vec<usize> = python(ROWS, &env(&theirs), &args)
            .iter()
            .map(|line| line.parse().unwrap())
            .collect();
        std::env::remove_var("CAREERBREW_EVENTS");
        let state = front(&env(&ours));
        let data = ours.join("data");
        let got: Vec<usize> = steps
            .iter()
            .map(|(pin, path)| {
                std::env::set_var("CAREERBREW_NOW", pin);
                assert!(get(&state, path).is_some(), "{path} was forwarded");
                let rows = plan_rows(&data);
                grow_log(&data);
                rows
            })
            .collect();
        assert_eq!(got, want, "{steps:?}");
    }
}

/// One test: the views read the data folder from the process environment.
#[test]
fn the_planner_views_answer_as_python_or_hand_over() {
    for case in cases() {
        let mut paths = ROUTES.to_vec();
        if case.name == "base" {
            paths.extend(EXTRA);
            // Forms that Python reads or rejects itself.
            let dir = tempfile::tempdir().unwrap();
            make(&case, dir.path());
            let state = front(&vars(&case, dir.path()));
            for path in [
                "/api/week?days=x",
                "/api/week?days=%35",
                "/api/week?days=+5",
            ] {
                assert_eq!(get(&state, path), None, "{path}");
            }
        }
        check(&case, &paths);
    }
    day_plan_rows_match_python();
}
