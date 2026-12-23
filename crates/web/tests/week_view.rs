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
    // Last: these two keep a plan.
    "/api/focus/now",
    "/api/focus",
    TODAY,
];

const TODAY: &str = "/api/today";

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
    /// The week, today, `now` and the whole Dashboard, which print offsets,
    /// go to Python; the other blocks answer.
    WeekPython,
    /// Only `now`, and the whole Dashboard that holds it, go to Python.
    NowPython,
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

/// A case file of this name makes `day` a link to a missing folder.
const DAY_LINK: &str = "day.link";
/// Today's saved plan under `PIN`.
const PLAN_FILE: &str = "day/plan-2026-11-20.json";
/// A prep project whose event is the next workday, so its gate is today's.
const GATE: &str =
    "projects:\n  loop:\n    kind: prep\n    event_on: '2026-11-23T14:00'\n    sources: []\n";

/// A saved plan with one block.
fn kept(task: &str, reason: &str) -> String {
    format!(r#"{{"schedule": [{{"task": "{task}", "title": "Synthetic", "reason": "{reason}"}}]}}"#)
}

/// Working hours from midnight, so a pin half an hour in is before a change.
const MIDNIGHT: &str = "timezone: America/Toronto\nwork_start: '00:00'\nwork_end: '05:00'\n\
                        work_days: [0, 1, 2, 3, 4, 5, 6]\n";
/// A calendar source that only Python reads.
const OUTLOOK: &str = "{kind: outlook, token: 'env:SYNTHETIC_OUTLOOK'}";
/// A goal whose block, in `NIGHT` hours, starts at the doubled 01:00.
const GOAL: &str = "queue:\n- {id: g, kind: learn, title: Synthetic graphs, topics: [graphs], \
                    minutes_per_day: 30, date: '2026-11-01'}\n";

/// No goal, so no study block fills the free time.
const NO_GOAL: &str = "queue: []\n";

fn cases() -> Vec<Case> {
    use Want::{NowPython, Python, Same, WeekPython};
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
    let tasks = fs::read_to_string(here().join("home/work/tasks.yaml")).unwrap();
    let linked = "- {id: t900, title: Synthetic link, impact: 5, urgency: 5, estimate_h: 1, \
                  links: ['HTTPS://User@Docs.Example.com:8443/path?x=1#top']}\n";
    let long_label = format!(
        "tasks:\n- {{id: a, title: A, links: [{{label: {}, url: 'https://example.com'}}]}}\n",
        "x".repeat(81)
    );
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
        // The free time left on each change day. With no offset on the pin
        // Python counts wall-clock minutes (270), and the blocks answer. With
        // one it counts elapsed minutes (210 and 330): those are Python's.
        case("march-night", WeekPython)
            .pin("2026-03-08T00:30")
            .file("settings.yaml", MIDNIGHT),
        case("november-night", WeekPython)
            .pin("2026-11-01T00:30")
            .file("settings.yaml", MIDNIGHT),
        case("march-night-offset", Python)
            .pin("2026-03-08T00:30:00-05:00")
            .file("settings.yaml", MIDNIGHT),
        case("november-night-offset", Python)
            .pin("2026-11-01T00:30:00-04:00")
            .file("settings.yaml", MIDNIGHT),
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
        // A pin with the local offset answers. With another offset it names
        // the day and the printed times, so it is Python's.
        case("local-offset-pin", Same).pin("2026-11-20T09:20:00-05:00"),
        case("other-offset-pin", Python).pin("2026-11-20T18:00:00+00:00"),
        // A link with a user, a port, a query and an upper-case scheme has
        // Python's short label.
        case("link-port", Same).file("work/tasks.yaml", tasks + linked),
        // Calendar sources that only Python reads.
        case("outlook-source", Python)
            .file("work/sources.yaml", format!("sources:\n- {OUTLOOK}\n")),
        case("outlook-connector", Python).file(
            "work/connectors.yaml",
            format!("connectors:\n- {OUTLOOK}\n"),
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
        case("long-label", Python).file("work/tasks.yaml", long_label),
        case("missing-calendar", Python).file("day/calendars.yaml", gone),
        // A home with no `work/` folder: a native answer makes it, a
        // handed-over request does not.
        case("bare", Same).bare(),
        case("bare-selected-team", Python)
            .bare()
            .file("settings.yaml", selected),
        team(case("bare-team-plugin", Python).bare()),
        // Refused before the planner reads the gaps, which makes `work/`.
        case("bare-doubled-goal", WeekPython)
            .bare()
            .pin("2026-11-01T00:30")
            .file("settings.yaml", NIGHT)
            .file("goals.yaml", GOAL),
        case("bare-skipped-pin", Python)
            .bare()
            .pin("2026-03-08T02:30"),
        case("bare-extra-knowledge", Python)
            .bare()
            .env("CAREERBREW_EXTRA_KNOWLEDGE", "0"),
        // `day/` is a link to nowhere: nothing is written first.
        case("bare-day-link", Python).bare().file(DAY_LINK, ""),
        // Right now: each thing `next_step` can say.
        case("now-meeting", Same).file("cal.ics", ics(&[timed("20261120", "0900", "1000")])),
        case("now-prepare", Same).file("cal.ics", ics(&[timed("20261120", "0925", "1000")])),
        case("now-after-hours", Same).pin("2026-11-20T18:30"),
        case("now-kept-plan", Same).file(PLAN_FILE, kept("t003", "Synthetic kept")),
        case("now-fallback", Same).file(PLAN_FILE, r#"{"schedule": []}"#),
        case("now-study", Same).file("goals.yaml", GOAL),
        case("now-gate", Same)
            .file("work/tasks.yaml", "tasks: []\n")
            .file("work/projects.yaml", GATE),
        case("now-nothing-fits", Same)
            .file("work/tasks.yaml", "tasks: []\n")
            .file("work/projects.yaml", "projects: {}\n")
            .file("goals.yaml", NO_GOAL),
        // The day's results can ask for a note: Python's.
        case("now-results", NowPython)
            .file("work/tasks.yaml", "tasks: []\n")
            .file("work/projects.yaml", "projects: {}\n")
            .file("goals.yaml", NO_GOAL)
            .file("day/2026-11-20.jsonl", "{\"kind\": \"commit\"}\n"),
        case("now-odd-plan", NowPython).file(PLAN_FILE, r#"{"schedule": [7]}"#),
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
        if *name == DAY_LINK {
            std::os::unix::fs::symlink("missing", data.join("day")).unwrap();
        } else {
            fs::write(path, text).unwrap();
        }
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
    let keeps = |path: &str| matches!(path, "/api/focus/now" | "/api/focus");
    let native = |path: &str| match case.want {
        Want::Same => true,
        Want::Python => false,
        Want::WeekPython => !path.starts_with("/api/week") && path != TODAY && !keeps(path),
        Want::NowPython => !keeps(path),
    };
    let served: Vec<&str> = paths.iter().copied().filter(|p| native(p)).collect();
    let want = if served.is_empty() {
        Vec::new()
    } else {
        python(VIEWS, &vars(case, &theirs), &served)
    };
    let mut want = want.into_iter();
    let state = front(&vars(case, &ours));
    let folders = || ["data/work", "data/day"].map(|dir| ours.join(dir).exists());
    let mut answered = false;
    for path in paths {
        if !native(path) {
            assert_eq!(get(&state, path), None, "{name} {path}");
            // A hand-over writes nothing. A case may hold a file under `day/`.
            if case.bare && !answered {
                assert!(!folders()[0], "{name} {path}: work/");
                if !case.files.iter().any(|(file, _)| file.starts_with("day/")) {
                    assert!(!folders()[1], "{name} {path}: day/");
                }
            }
            continue;
        }
        let (mark, body) =
            get(&state, path).unwrap_or_else(|| panic!("{name} {path} was forwarded"));
        answered = true;
        assert_eq!(mark, "miss", "{name} {path}");
        assert_eq!(Some(&body), want.next().as_ref(), "{name} {path}");
        if *path == TODAY {
            // A new plan file moves the data version, so this may rebuild.
            let again = get(&state, path).map(|(_, body)| body);
            assert_eq!(again, Some(body), "{name} {path}");
            let plan = |top: &Path| {
                let day = &case.pin[..10];
                fs::read_to_string(top.join(format!("data/day/plan-{day}.json"))).ok()
            };
            assert_eq!(plan(&ours), plan(&theirs), "{name}: the saved plan");
            continue;
        }
        // These may keep a plan, which changes the data version.
        let (mark, again) = get(&state, path).unwrap_or_else(|| panic!("{name} {path} again"));
        assert_eq!(again, body, "{name} {path}");
        if !keeps(path) {
            assert_eq!(mark, "hit", "{name} {path}");
        }
    }
    if case.bare && !served.is_empty() {
        for dir in ["data/work", "data/day"] {
            assert!(ours.join(dir).exists(), "{name}: {dir}");
            assert!(theirs.join(dir).exists(), "{name}: Python {dir}");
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

/// The Python server's own path, with one cache: the `day.plan` rows and the
/// body after each `<pin> <path>` argument, where the path `clear` is a POST's
/// cache clear. It grows the log as `grow_log` does.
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
    body = b""
    if path == "clear":
        cache.clear()
    else:
        body = server.respond(cache, urlsplit(path))[0]
    print(rows(), body.decode())
    os.makedirs(os.path.dirname(log), exist_ok=True)
    with open(log, "a") as fh:
        fh.write('{"event": "synthetic.other"}\n')
"#;

/// A POST that changes no file: it asks for hours and clears the caches.
fn post(state: &State) {
    let request = Request {
        method: "POST".into(),
        target: "/api/tasks/none/done".into(),
        headers: vec![
            ("Host".into(), "127.0.0.1:8765".into()),
            ("X-Careerbrew-Token".into(), "synthetic".into()),
            ("Content-Length".into(), "2".into()),
        ],
        http09: false,
    };
    let Outcome::Answer(answer) = state.handle(&request, b"{}") else {
        panic!("the POST was forwarded");
    };
    assert_eq!(answer.status, 400);
}

/// The `day.plan` rows and the bodies of each run of requests are the same as
/// Python's: one minute, two minutes, `tomorrow`, a later second of the same
/// build, and a POST between two requests. The log grows between them.
fn day_plan_rows_match_python() {
    const LATER: &str = "2026-11-20T09:21";
    const SECOND: &str = "2026-11-20T09:20:01";
    let runs: [&[(&str, &str)]; 13] = [
        &[(PIN, TODAY)],
        &[(PIN, TODAY), (LATER, TODAY)],
        &[
            (PIN, "/api/focus/today"),
            (PIN, "/api/focus/week"),
            (PIN, "/api/focus/month"),
        ],
        // `now` keeps a plan, so the next block is another build.
        &[(PIN, "/api/focus/now"), (PIN, "/api/focus/today")],
        &[(PIN, "/api/focus/today"), (PIN, "/api/focus/now")],
        &[(PIN, "/api/focus/now"), (LATER, "/api/focus/now")],
        &[(PIN, "/api/focus/today"), (LATER, "/api/focus/today")],
        &[(PIN, "/api/focus/week"), (LATER, "/api/focus/month")],
        &[(PIN, "/api/focus/tomorrow")],
        // The whole Dashboard has its own build.
        &[(PIN, "/api/focus"), (LATER, "/api/focus")],
        &[(PIN, "/api/focus/today"), (PIN, "/api/focus")],
        &[(PIN, "/api/focus/week"), (SECOND, "/api/focus/today")],
        &[
            (PIN, "/api/focus/today"),
            (PIN, "clear"),
            (PIN, "/api/focus/today"),
        ],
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
        let want: Vec<(usize, String)> = python(ROWS, &env(&theirs), &args)
            .iter()
            .map(|line| {
                let (rows, body) = line.split_once(' ').unwrap();
                (rows.parse().unwrap(), body.to_owned())
            })
            .collect();
        std::env::remove_var("CAREERBREW_EVENTS");
        let state = front(&env(&ours));
        let data = ours.join("data");
        let got: Vec<(usize, String)> = steps
            .iter()
            .map(|(pin, path)| {
                std::env::set_var("CAREERBREW_NOW", pin);
                let body = if *path == "clear" {
                    post(&state);
                    String::new()
                } else {
                    let answer = get(&state, path);
                    answer.unwrap_or_else(|| panic!("{path} was forwarded")).1
                };
                let rows = plan_rows(&data);
                grow_log(&data);
                (rows, body)
            })
            .collect();
        assert_eq!(got, want, "{steps:?}");
    }
}

/// Homes that differ only in what `/api/today` reads: the next step, the
/// day's results and the feed.
fn today_cases() -> Vec<Case> {
    use Want::{Python, Same};
    // No task, gate or study block: nothing to plan.
    let quiet = |mut case: Case| {
        // A case's own file is written later and wins.
        let own = std::mem::take(&mut case.files);
        let mut case = case
            .file("work/tasks.yaml", "tasks: []\n")
            .file("work/projects.yaml", "projects: {}\n")
            .file("goals.yaml", "queue: []\n");
        case.files.extend(own);
        case
    };
    const DAY: &str = "day/2026-11-20.jsonl";
    let shipped = "{\"id\": \"a\", \"kind\": \"commit\", \"title\": \"Synthetic change\", \
                   \"feed_source\": \"tool\"}\n";
    let note = "{\"id\": \"b\", \"kind\": \"note\", \"title\": \"Synthetic note\"}\n";
    let ask = "{\"id\": \"e\", \"triage\": \"act\", \"at\": \"2026-11-20T08:00:00+00:00\", \
               \"title\": \"Synthetic ask\", \"url\": \"https://example.com/1\"}\n";
    let sources = format!("{HOURS}feed_tool_sources: ['synthetic=tool']\n");
    let reviewed = ask.replace(
        "\"act\"",
        "\"fyi\", \"agent_analysis\": {\"summary\": \"Synthetic\", \"project\": \"\", \
         \"needs_user\": true}",
    );
    let hour = "tasks:\n- {id: t001, title: Synthetic hour, impact: 3, estimate_h: 1}\n";
    vec![
        case("meeting", Same).file("cal.ics", ics(&[timed("20261120", "0900", "1000")])),
        case("prepare", Same).file("cal.ics", ics(&[timed("20261120", "0930", "1000")])),
        case("after-hours", Same).pin("2026-11-20T18:00"),
        quiet(case("nothing", Same)),
        quiet(case("study", Same)).file("goals.yaml", GOAL),
        quiet(case("shipped", Same)).file(DAY, shipped),
        quiet(case("noted", Same)).file(DAY, format!("{shipped}{note}")),
        quiet(case("sources", Same))
            .file("settings.yaml", sources)
            .file(DAY, format!("{shipped}{note}")),
        quiet(case("open-ask", Python)).file("work/feed/events.jsonl", ask),
        // An agent's review marks an ask that the triage did not.
        quiet(case("reviewed-ask", Python)).file("work/feed/events.jsonl", reviewed),
        // 65 minutes leave 52 to plan: the hour is outside the plan and still
        // fits the free time.
        quiet(case("outside-plan", Python).pin("2026-11-20T15:55"))
            .file("work/tasks.yaml", hour)
            .file("metrics.jsonl", ""),
        quiet(case("odd-result", Python)).file(DAY, "[1]\n"),
    ]
}

/// A hand-over of today leaves the saved plan and the event log as they were.
fn today_hand_overs_write_nothing() {
    let kept = ["open-ask", "reviewed-ask", "outside-plan"];
    let cases: Vec<Case> = today_cases()
        .into_iter()
        .filter(|case| kept.contains(&case.name))
        .collect();
    assert_eq!(cases.len(), kept.len());
    for case in cases {
        let dir = tempfile::tempdir().unwrap();
        make(&case, dir.path());
        let data = dir.path().join("data");
        let files = ["day/plan-2026-11-20.json", "logs/events.jsonl"].map(|rel| data.join(rel));
        for file in &files {
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, "{\"event\": \"synthetic.other\"}\n").unwrap();
        }
        let before = files.clone().map(|file| fs::read(file).unwrap());
        let mut env = vars(&case, dir.path());
        env.retain(|(key, _)| *key != "CAREERBREW_EVENTS");
        std::env::remove_var("CAREERBREW_EVENTS");
        assert_eq!(get(&front(&env), TODAY), None, "{}", case.name);
        let after = files.map(|file| fs::read(file).unwrap());
        assert_eq!(after, before, "{}", case.name);
    }
}

/// An open review request.
const ASK: &str = "{\"id\": \"e1\", \"source\": \"github\", \"kind\": \"review_request\", \
                   \"at\": \"2026-11-20T12:00:00+00:00\", \"title\": \"Synthetic review\", \
                   \"actor\": \"teammate\", \"triage\": \"act\", \
                   \"url\": \"https://github.example.com/o/r/pull/1\"}\n";

/// Every folder and file of a home, with each file's bytes; `logs/` is read
/// apart, by `plan_rows`.
fn tree(root: &Path, dir: &Path, out: &mut std::collections::BTreeMap<PathBuf, Vec<u8>>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let name = path.strip_prefix(root).unwrap().to_owned();
        if name == Path::new("logs") {
            continue;
        }
        if path.is_dir() {
            out.insert(name, Vec::new());
            tree(root, &path, out);
        } else {
            out.insert(name, fs::read(&path).unwrap());
        }
    }
}

/// A fresh home where no task fits and a review is asked: Python recommends
/// it. The whole Dashboard, asked first, and then `now`, go to Python before
/// they keep a plan, log a row or make a folder. The ask lives in
/// `work/feed/`, so `work/` is there and must not gain anything.
fn an_open_ask_is_forwarded() {
    let fresh = case("now-open-ask", Want::NowPython).bare();
    let asked_case = case("now-open-ask", Want::NowPython)
        .bare()
        .file("work/feed/events.jsonl", ASK);
    let dir = tempfile::tempdir().unwrap();
    let [ours, theirs, control] = ["native", "python", "control"].map(|n| dir.path().join(n));
    make(&asked_case, &ours);
    make(&asked_case, &theirs);
    make(&fresh, &control);
    let want = python(VIEWS, &vars(&asked_case, &theirs), &["/api/focus/now"]);
    assert!(want[0].contains("Synthetic review"), "{want:?}");

    // Without the ask the same home answers, so the ask is why it hands over.
    let state = front(&vars(&fresh, &control));
    assert!(get(&state, "/api/focus").is_some());

    let mut env = vars(&asked_case, &ours);
    env.retain(|(key, _)| *key != "CAREERBREW_EVENTS");
    std::env::remove_var("CAREERBREW_EVENTS");
    let state = front(&env);
    let data = ours.join("data");
    let mut before = std::collections::BTreeMap::new();
    tree(&data, &data, &mut before);
    for path in ["/api/focus", "/api/focus/now"] {
        assert_eq!(get(&state, path), None, "{path}");
        assert!(!data.join(PLAN_FILE).exists(), "{path}: a plan was kept");
        assert_eq!(plan_rows(&data), 0, "{path}");
        let mut after = std::collections::BTreeMap::new();
        tree(&data, &data, &mut after);
        assert_eq!(after, before, "{path}");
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
    for case in today_cases() {
        check(&case, &[TODAY]);
    }
    day_plan_rows_match_python();
    today_hand_overs_write_nothing();
    an_open_ask_is_forwarded();
}
