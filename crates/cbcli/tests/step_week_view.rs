//! The planner views answer with Python's bytes, or hand over (#1256). Each case
//! is a made-up home. No expected answer is written by hand: the pinned recorder
//! runs Python on a second copy of the home and keeps a digest of each answer
//! (#2463). Synthetic data only.

mod common;
#[path = "common/oracle.rs"]
mod oracle;

use careerbrew_day::sha256_hex;
use careerbrew_vault::transfer::Context;
use careerbrew_web::http::Request;
use careerbrew_web::server::{Outcome, State};
use serde_json::{json, Value};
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
    "/api/week?days=%35",
    "/api/week?days=+5",
    "/api/week?%64ays=1_0",
    "/api/week?days=9223372036854775808",
];

const HOURS: &str = "timezone: America/Toronto\nwork_start: '09:00'\nwork_end: '17:00'\n";
/// Working hours across the hour that a clock change skips or doubles.
const NIGHT: &str = "timezone: America/Toronto\nwork_start: '01:00'\nwork_end: '05:00'\n\
                     work_days: [0, 1, 2, 3, 4, 5, 6]\n";
const LOCK: &str = r#"{"plugins":{"demo":{"name":"demo","version":"1","origin":"plugin:demo"}}}"#;
const MANIFEST: &str = "plugins/demo/careerbrew-plugin.yaml";

#[derive(PartialEq)]
enum Want {
    /// Every route answers natively with Python's bytes.
    Same,
    /// Every route goes to Python.
    Python,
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
/// An Outlook source using a synthetic token reference.
const OUTLOOK: &str = "{kind: outlook, token: 'env:SYNTHETIC_OUTLOOK'}";
/// A goal whose block, in `NIGHT` hours, starts at the doubled 01:00.
const GOAL: &str = "queue:\n- {id: g, kind: learn, title: Synthetic graphs, topics: [graphs], \
                    minutes_per_day: 30, date: '2026-11-01'}\n";

/// No goal, so no study block fills the free time.
const NO_GOAL: &str = "queue: []\n";

fn with_recorded_calendar(case: Case) -> Case {
    case.file(
        "http/graph.microsoft.com/v1.0_me_calendarView.json",
        r#"{"value":[{"id":"test-event","subject":"Synthetic calendar review",
                    "start":{"dateTime":"2026-11-20T14:30:00.0000000"},
                    "end":{"dateTime":"2026-11-20T15:00:00.0000000"},"showAs":"busy"},
                    {"id":"test-free","subject":"Synthetic free time",
                    "start":{"dateTime":"2026-11-20T15:00:00.0000000"},
                    "end":{"dateTime":"2026-11-20T15:30:00.0000000"},"showAs":"free"}]}"#,
    )
    .env("SYNTHETIC_OUTLOOK", "synthetic")
}

// The receipt uses the store's indented JSON so a refresh with the same
// value leaves the file version and the response cache key alone.
const OUTLOOK_CONNECTED: &str = "{\n  \"reconnect\": false\n}";
const OUTLOOK_EXPIRED: &str = "{\n  \"reconnect\": true\n}";

fn outlook_device_case() -> Case {
    with_recorded_calendar(case("outlook-device", Want::Same))
        .file("work/connectors.yaml", "connectors:\n- {kind: outlook, auth: device, client_id: synthetic-client, token: 'env:SYNTHETIC_OUTLOOK'}\n")
        .file("work/outlook-auth.json", OUTLOOK_CONNECTED)
        .file(
            "http/login.microsoftonline.com/organizations_oauth2_v2.0_token.json",
            r#"{"access_token":"synthetic-outlook","expires_in":3600}"#,
        )
}

fn cases() -> Vec<Case> {
    use Want::{NowPython, Python, Same};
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
        case("skipped-block", Same)
            .pin("2026-03-08T00:30")
            .file("settings.yaml", NIGHT),
        case("doubled-block", Same)
            .pin("2026-11-01T00:30")
            .file("settings.yaml", NIGHT),
        // The free time left on each change day. With no offset on the pin
        // Python counts wall-clock minutes (270), and the blocks answer. With
        // one it counts elapsed minutes (210 and 330): those are Python's.
        case("march-night", Same)
            .pin("2026-03-08T00:30")
            .file("settings.yaml", MIDNIGHT),
        case("november-night", Same)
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
        case("ranked-project", Same)
            .file("settings.yaml", format!("{HOURS}project_priority: ['synthetic=sync**']\n"))
            .file(
                "work/tasks.yaml",
                concat!(
                    "tasks:\n",
                    "- {id: t001, title: Ordinary follow-up, impact: 3, urgency: 3, estimate_h: 1}\n",
                    "- {id: t002, title: Sync queue follow-up, impact: 3, urgency: 3, estimate_h: 1}\n",
                ),
            ),
        with_recorded_calendar(case("outlook-recorded", Same)
            .file("work/sources.yaml", format!("sources:\n- {OUTLOOK}\n"))),
        // A weekly and an all-day local event merge with the Graph events.
        with_recorded_calendar(case("outlook-recurring", Same)
            .file("work/sources.yaml", format!("sources:\n- {OUTLOOK}\n"))
            .file(
                "cal.ics",
                ics(&[
                    format!("{}\nRRULE:FREQ=WEEKLY;COUNT=4", timed("20261113", "0900", "0930")),
                    "DTSTART;VALUE=DATE:20261123\nDTEND;VALUE=DATE:20261124".to_owned(),
                ]),
            )),
        outlook_device_case(),
        // A source with no token value still hands over for Python's error.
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
        // With one work day, tomorrow is the eighth day.
        case("one-work-day", Same).file("settings.yaml", format!("{HOURS}work_days: [4]\n")),
        // Plugins and added knowledge.
        team(case("team-plugin", Same)),
        case("ladder-plugin", Same)
            .file("plugins.lock.json", LOCK)
            .file(
                MANIFEST,
                "name: demo\nversion: '1'\nprovides: {ladders: [ladders]}\n",
            )
            .file("plugins/demo/ladders/generic-swe.yaml", ladder.replace("Delivery and execution", "Synthetic team delivery")),
        // `0` reads only the base knowledge set, as Python does (#2165). Any
        // other value is still Python's.
        case("extra-knowledge", Same).env("CAREERBREW_EXTRA_KNOWLEDGE", "0"),
        case("extra-knowledge-named", Python).env("CAREERBREW_EXTRA_KNOWLEDGE", "1"),
        // Other inputs that the port does not serve.
        case("selected-team", Same).file("settings.yaml", selected.clone()),
        case("missing-ladder", Same).file("settings.yaml", format!("{HOURS}ladder: missing\n")),
        case("bad-link", Python).file(
            "work/tasks.yaml",
            "tasks:\n- {id: a, title: A, links: [1]}\n",
        ),
        case("missing-calendar", Python).file("day/calendars.yaml", gone),
        // A home with no `work/` folder: a native answer makes it, a
        // handed-over request does not.
        case("bare", Same).bare(),
        case("bare-selected-team", Same)
            .bare()
            .file("settings.yaml", selected),
        team(case("bare-team-plugin", Same).bare()),
        // A typed goal can be scheduled in the repeated hour.
        case("bare-doubled-goal", Same)
            .bare()
            .pin("2026-11-01T00:30")
            .file("settings.yaml", NIGHT)
            .file("goals.yaml", GOAL),
        case("bare-skipped-pin", Python)
            .bare()
            .pin("2026-03-08T02:30"),
        case("bare-extra-knowledge", Same)
            .bare()
            .env("CAREERBREW_EXTRA_KNOWLEDGE", "0"),
        case("bare-extra-knowledge-named", Python)
            .bare()
            .env("CAREERBREW_EXTRA_KNOWLEDGE", "1"),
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
        // The day's results can ask for a review note.
        case("now-results", Same)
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
    repo().join("crates/web/tests/week_view")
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
        (
            "CAREERBREW_HOME",
            careerbrew_vault::test_home::marked(at("data")),
        ),
        ("CAREERBREW_KEY_FILE", at("absent")),
        ("CAREERBREW_HTTP_FIXTURES", at("data/http")),
        ("CAREERBREW_NOW", case.pin.to_owned()),
        ("CAREERBREW_EVENTS", "off".to_owned()),
        ("TZ", "UTC".to_owned()),
        ("DO_NOT_TRACK", "1".to_owned()),
    ];
    vars.extend(case.env.map(|(key, value)| (key, value.to_owned())));
    vars
}

/// Runs `script` with `args` in the recorder's Python; the printed lines.
fn python(script: &str, vars: &[(&str, String)], args: &[&str]) -> Vec<String> {
    // The recorder's frozen Python tree; `repo` is the tree under test.
    let pinned = common::repo();
    let output = Command::new(pinned.join(".venv/bin/python"))
        .current_dir(&pinned)
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap())
        .envs(vars.iter().map(|(key, value)| (key, value)))
        .env("CAREERBREW_NATIVE", "off")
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

// #816: only the export and pairing tasks have inferred bonuses.
// The synthetic review carries an explicit design tag.
fn recorded_digest(text: &str) -> String {
    sha256_hex(
        &text
            .replace("closes promotion gap delivery;", "closes promotion gap ;")
            .replace("closes promotion gap ownership;", "closes promotion gap ;"),
    )
}

/// The plan that `case` saved under `top`, as a digest.
fn plan(case: &Case, top: &Path) -> Option<String> {
    let day = &case.pin[..10];
    let text = fs::read_to_string(top.join(format!("data/day/plan-{day}.json")));
    text.ok()
        .map(|text| recorded_digest(&legacy_study(case, text)))
}

// Intentional difference #3364. Only the refused sign-in adds this qualifier.
fn legacy_study(case: &Case, text: String) -> String {
    if case.name == "outlook-expired" {
        text.replace(" (study time not confirmed)", "")
    } else {
        text
    }
}

/// The made-up home that every case starts from, as signed input.
fn home_files(dir: &Path, out: &mut Vec<(String, String)>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            home_files(&path, out);
        } else {
            let name = path.strip_prefix(here()).unwrap().display().to_string();
            out.push((name, sha256_hex(&fs::read_to_string(path).unwrap())));
        }
    }
    out.sort();
}

/// What Python did with `script` on its own copy of the case's home. Only the
/// recorder runs it. `events` leaves the event log on.
fn theirs(key: &str, case: &Case, events: bool, script: &str, args: &[&str]) -> Value {
    let env = |top: &Path| {
        let mut env = vars(case, top);
        env.retain(|(name, _)| !events || *name != "CAREERBREW_EVENTS");
        env
    };
    let mut home = Vec::new();
    home_files(&here().join("home"), &mut home);
    let calendar = fs::read_to_string(here().join("cal.ics")).unwrap();
    let inputs = json!([
        script,
        args,
        env(Path::new("<root>")),
        case.bare,
        case.files,
        home,
        sha256_hex(&calendar),
    ]);
    oracle::answer(key, inputs, || {
        let dir = tempfile::tempdir().unwrap();
        let top = dir.path();
        make(case, top);
        let out: Vec<String> = python(script, &env(top), args)
            .iter()
            .map(|line| match script == ROWS {
                true => {
                    let (rows, body) = line.split_once(' ').unwrap();
                    format!("{rows} {}", sha256_hex(body))
                }
                false => sha256_hex(line),
            })
            .collect();
        let receipt = fs::read_to_string(top.join("data/work/outlook-auth.json"))
            .ok()
            .map(|text| serde_json::from_str::<Value>(&text).unwrap());
        let folders = ["data/work", "data/day"].map(|dir| top.join(dir).exists());
        json!({
            "out": out,
            "plan": plan(case, top),
            "folders": folders,
            "receipt": receipt,
        })
    })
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
    std::env::remove_var("SYNTHETIC_OUTLOOK");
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

// Intentional difference #1562. Python's recorded hashes have blank names
// for the untagged export and alerts tasks. Keep the explicit design tag.
fn recorded_body_hash(body: &str) -> String {
    assert!(
        !body.contains(" for ) / sqrt("),
        "missing bonus name: {body}"
    );
    let legacy = body
        .replace(
            "promotion bonus 3 for delivery) / sqrt(3h)",
            "promotion bonus 3 for ) / sqrt(3h)",
        )
        .replace(
            "promotion bonus 1 for ownership) / sqrt(0.5h)",
            "promotion bonus 1 for ) / sqrt(0.5h)",
        );
    recorded_digest(&legacy)
}

fn check(case: &Case, paths: &[&str]) {
    let name = case.name;
    let dir = tempfile::tempdir().unwrap();
    let ours = dir.path().join("native");
    make(case, &ours);
    // A case can override the initial task file. Compare the bytes that
    // were actually present when the requests began.
    let path = ours.join("data/work/tasks.yaml");
    let tasks = || path.try_exists().unwrap().then(|| fs::read(&path).unwrap());
    let before = tasks();
    let keeps = |path: &str| matches!(path, "/api/focus/now" | "/api/focus");
    let native = |path: &str| match case.want {
        Want::Same => true,
        Want::Python => false,
        Want::NowPython => !keeps(path),
    };
    let served: Vec<&str> = paths.iter().copied().filter(|p| native(p)).collect();
    let python = match served.is_empty() {
        true => Value::Null,
        false => theirs(name, case, false, VIEWS, &served),
    };
    let mut want = python["out"].as_array().into_iter().flatten();
    // #815: with Friday as the one work day, the Thursday plan no longer
    // carries. Date it last Friday so the recorded digests still hold.
    if name == "one-work-day" && !oracle::recording() {
        let day = ours.join("data/day");
        let friday = day.join("plan-2026-11-13.json");
        fs::rename(day.join("plan-2026-11-19.json"), friday).unwrap();
    }
    // #3364: Python computed the same limits as the local calendar alone.
    // Recover those bytes for the digest without changing the recording.
    let local_week = (name == "outlook-expired").then(|| {
        let local = self::case("base", Want::Same);
        let top = dir.path().join("local");
        make(&local, &top);
        get(&front(&vars(&local, &top)), "/api/week").unwrap().1
    });
    let state = front(&vars(case, &ours));
    let folders = || ["data/work", "data/day"].map(|dir| ours.join(dir).exists());
    let mut answered = false;
    for path in paths {
        // Intentional difference #3342: week readers can now explain an
        // unreadable file or missing token instead of forwarding the request.
        if matches!(
            name,
            "missing-calendar" | "bare-missing-calendar" | "outlook-source" | "outlook-connector"
        ) && matches!(*path, "/api/week" | "/api/focus/week" | "/api/focus")
        {
            let (_, body) = get(&state, path).expect("the week keeps the calendar error");
            let view: Value = serde_json::from_str(&body).unwrap();
            let row = match *path {
                "/api/focus/week" => &view["horizon"],
                "/api/focus" => &view["horizons"][2],
                _ => &view,
            };
            let source = if name.starts_with("outlook") {
                "graph"
            } else {
                "ics"
            };
            let repair = format!("Calendar {source} could not be read. Run `careerbrew data edit day/calendars.yaml` in your terminal.");
            let expected = if *path == "/api/week" {
                json!([repair, CAPACITY])
            } else {
                json!([repair])
            };
            assert_eq!(row["calendar_errors"], expected);
            answered = true;
            continue;
        }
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
        let want = want.next().and_then(Value::as_str);
        // Intentional difference #3342: this recording has a readable
        // local calendar and a refused Outlook refresh. Check the new
        // fields, then compare every other byte with the recording.
        let mut recorded = legacy_study(case, body.clone());
        if name == "outlook-expired" && *path == TODAY {
            // US-81 adds one reminder to Today. Keep every recorded plan byte.
            let today: Value = serde_json::from_str(&body).unwrap();
            assert_eq!(today["outlook_reconnect"], true);
            recorded = recorded.replacen(", \"outlook_reconnect\": true", "", 1);
        }
        if name == "outlook-expired" && *path == "/api/week" {
            let week: Value = serde_json::from_str(&body).unwrap();
            // Intentional difference #3406: explain the missing task limits once.
            assert_eq!(week["calendar_errors"], json!([REPAIR, CAPACITY]));
            let days = week["days"].as_array().unwrap();
            assert!(days
                .iter()
                .all(|d| d["free_minutes_at_most"] == true && d["free_minutes"].is_number()));
            assert!(days
                .iter()
                .any(|d| !d["meetings"].as_array().unwrap().is_empty()));
            recorded = recorded
                .replace(", \"free_minutes_at_most\": true", "")
                .replace(
                    &format!(", \"calendar_errors\": [\"{REPAIR}\", \"{CAPACITY}\"]"),
                    "",
                );
            let last = days.last().unwrap();
            assert!(last.get("day_focus_minutes").is_none());
            assert!(last.get("too_big").is_none());
            assert_eq!(last["unplaced"], json!([]));
            assert_eq!(last["unplaced_titles"], json!([]));
            let key = "\"unplaced\": ";
            let (before, _) = recorded.rsplit_once(key).unwrap();
            let (_, old) = local_week.as_ref().unwrap().rsplit_once(key).unwrap();
            recorded = format!("{before}{key}{old}");
        }
        if name == "outlook-expired" && matches!(*path, "/api/focus/week" | "/api/focus") {
            let focus: Value = serde_json::from_str(&body).unwrap();
            let horizon = if *path == "/api/focus" {
                &focus["horizons"][2]
            } else {
                &focus["horizon"]
            };
            assert_eq!(horizon["calendar_errors"], json!([REPAIR]));
            recorded = recorded.replace(&format!(", \"calendar_errors\": [\"{REPAIR}\"]"), "");
        }
        assert_eq!(
            Some(recorded_body_hash(&recorded).as_str()),
            want,
            "{name} {path}: {body}"
        );
        if *path == TODAY {
            // A new plan file moves the data version, so this may rebuild.
            let again = get(&state, path).map(|(_, body)| body);
            assert_eq!(again, Some(body), "{name} {path}");
            assert_eq!(
                plan(case, &ours).as_deref(),
                python["plan"].as_str(),
                "{name}: the saved plan"
            );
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
        assert_eq!(folders(), [true, true], "{name}");
        assert_eq!(python["folders"], json!([true, true]), "{name}: Python");
    }
    assert_eq!(tasks(), before, "{name}: saved tasks");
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
    for (run, steps) in runs.into_iter().enumerate() {
        let case = case("events", Want::Same);
        let dir = tempfile::tempdir().unwrap();
        let ours = dir.path().join("native");
        make(&case, &ours);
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
        let python = theirs(&format!("events-{run}"), &case, true, ROWS, &args);
        let want: Vec<String> = serde_json::from_value(python["out"].clone()).unwrap();
        std::env::remove_var("CAREERBREW_EVENTS");
        let state = front(&env(&ours));
        let data = ours.join("data");
        let got: Vec<String> = steps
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
                format!("{rows} {}", recorded_body_hash(&body))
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
        quiet(case("open-ask", Same)).file("work/feed/events.jsonl", ask),
        // An agent's review marks an ask that the triage did not.
        quiet(case("reviewed-ask", Same)).file("work/feed/events.jsonl", reviewed),
        // 65 minutes leave 52 to plan: the hour is outside the plan and still
        // fits the free time.
        quiet(case("outside-plan", Same).pin("2026-11-20T15:55"))
            .file("work/tasks.yaml", hour)
            .file("metrics.jsonl", ""),
        quiet(case("odd-result", Python)).file(DAY, "[1]\n"),
    ]
}

/// A hand-over of today leaves the saved plan and the event log as they were.
fn today_hand_overs_write_nothing() {
    let kept = ["odd-result"];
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

/// The full Dashboard and its Right now block use a current open ask.
fn an_open_ask_stays_native() {
    let asked_case = case("now-open-ask", Want::Same)
        .bare()
        .file("work/feed/events.jsonl", ASK);
    check(&asked_case, &["/api/focus", "/api/focus/now"]);
}

const CAPACITY: &str = "careerbrew could not read a calendar, so it cannot say which tasks fit.";
const REPAIR: &str =
    "Calendar Outlook could not be read. Run `careerbrew connect outlook` in your terminal.";

fn outlook_expired_sign_in_matches_python() {
    let mut case = outlook_device_case()
        .file("work/outlook-auth.json", OUTLOOK_EXPIRED)
        .file(
            "http/login.microsoftonline.com/organizations_oauth2_v2.0_token.json",
            r#"{"error":"invalid_grant"}"#,
        );
    case.name = "outlook-expired";
    check(&case, ROUTES);

    // No successful source, including on days with a saved plan.
    let only = case.file("day/calendars.yaml", "calendars: []\n");
    let week = |case: &Case| {
        let dir = tempfile::tempdir().unwrap();
        make(case, dir.path());
        let (_, body) = get(&front(&vars(case, dir.path())), "/api/week").unwrap();
        serde_json::from_str::<Value>(&body).unwrap()
    };
    let failed = week(&only);
    let limits = |week: &Value| week["days"].as_array().unwrap().last().unwrap().clone();
    let last = limits(&failed);
    assert!(last.get("day_focus_minutes").is_none());
    assert!(last.get("too_big").is_none());
    assert_eq!(last["unplaced"], json!([]));
    assert_eq!(last["unplaced_titles"], json!([]));
    let empty = week(&self::case("empty-calendar", Want::Same).file("cal.ics", ics(&[])));
    assert!(empty.get("calendar_errors").is_none());
    assert!(limits(&empty)["day_focus_minutes"].is_number());
    assert!(limits(&empty)["too_big"]
        .as_array()
        .unwrap()
        .iter()
        .any(|task| task["task"] == "t002"));
    assert!(limits(&empty)["unplaced"].is_array());
    assert!(empty["days"]
        .as_array()
        .unwrap()
        .iter()
        .all(|day| day["calendar_connected"] == true
            && day["meetings"] == json!([])
            && day["free_minutes"].is_number()));
    assert_eq!(failed["calendar_errors"], json!([REPAIR, CAPACITY]));
    for day in failed["days"].as_array().unwrap() {
        assert_eq!(day["calendar_connected"], true);
        assert_eq!(day.get("free_minutes"), Some(&Value::Null));
        assert!(day.get("free_minutes_at_most").is_none());
        if day["workday"] == true {
            assert_eq!(day["work_hours"], "09:00–17:00");
        }
    }
    let absent = week(&self::case("no-calendar", Want::Same).bare());
    assert!(absent.get("calendar_errors").is_none());
    assert!(limits(&absent)["day_focus_minutes"].is_number());
    assert_eq!(limits(&absent)["too_big"], json!([]));
    assert_eq!(limits(&absent)["unplaced"], json!([]));
    for day in absent["days"].as_array().unwrap() {
        assert_eq!(day["calendar_connected"], false);
        assert!(day["free_minutes"].is_number());
        assert!(day.get("free_minutes_at_most").is_none());
    }
}

fn outlook_proxy_hands_over_before_refresh() {
    let case = outlook_device_case().file("work/outlook-auth.json", OUTLOOK_EXPIRED);
    let dir = tempfile::tempdir().unwrap();
    make(&case, dir.path());
    let mut env = vars(&case, dir.path());
    env.extend([
        ("CAREERBREW_HTTP_FIXTURES", String::new()),
        ("https_proxy", "http://127.0.0.1:9".to_owned()),
        ("no_proxy", String::new()),
        ("NO_PROXY", String::new()),
    ]);
    let previous: Vec<_> = env
        .iter()
        .map(|(key, _)| (*key, std::env::var_os(key)))
        .collect();
    let state = front(&env);
    for path in ROUTES {
        assert_eq!(get(&state, path), None, "{path}");
    }
    for (key, value) in previous {
        if let Some(value) = value {
            std::env::set_var(key, value);
        } else {
            std::env::remove_var(key);
        }
    }
    let data = dir.path().join("data");
    assert!(!data.join("day/plan-2026-11-20.json").exists());
    assert_eq!(
        fs::read_to_string(data.join("work/outlook-auth.json")).unwrap(),
        OUTLOOK_EXPIRED
    );
}

fn outlook_refresh_clears_the_saved_reconnect_flag() {
    let case = outlook_device_case().file("work/outlook-auth.json", OUTLOOK_EXPIRED);
    let dir = tempfile::tempdir().unwrap();
    let ours = dir.path().join("native");
    make(&case, &ours);
    let state = front(&vars(&case, &ours));
    let python = theirs("outlook-refresh", &case, false, VIEWS, &[TODAY]);
    let (_, actual) = get(&state, TODAY).expect("the device refresh stays native");
    assert_eq!(python["out"], json!([recorded_digest(&actual)]), "{actual}");
    let receipt = serde_json::from_str::<Value>(
        &fs::read_to_string(ours.join("data/work/outlook-auth.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(receipt, python["receipt"]);
    assert_eq!(receipt["reconnect"], false);
}

/// One test: the views read the data folder from the process environment.
#[test]
fn the_planner_views_answer_as_python_or_hand_over() {
    let due_case = case("typed-due", Want::Same).bare().file(
        "work/tasks.yaml",
        "tasks:
- {id: t001, title: Byte label, estimate_h: 0.25, due: !!binary YScKAP8=}
- {id: t002, title: Set label, estimate_h: 0.25, due: !!set {3: null, 1: null}}
- {id: t003, title: Calendar list, estimate_h: 0.25, due: [2026-11-20, 2026-11-21T09:02:00Z]}
- {id: t004, title: Calendar map, estimate_h: 0.25, due: {2026-11-21: [2026-11-23T08:30:42.123-04:00]}}
- {id: t005, title: Joined keys, estimate_h: 0.25, due: {true: first, other: next, 1: second, 1.0: last}}
- {id: t006, title: Empty set, estimate_h: 0.25, due: !!set {}}
- {id: t007, title: Empty bytes, estimate_h: 0.25, due: !!binary ''}
",
    );
    check(&due_case, &["/api/week", TODAY]);
    // An empty schedule keeps meetings, but there is no next workday.
    let empty =
        case("no-work-days", Want::Python).file("settings.yaml", format!("{HOURS}work_days: []\n"));
    let dir = tempfile::tempdir().unwrap();
    make(&empty, dir.path());
    let tasks = dir.path().join("data/work/tasks.yaml");
    let before = fs::read(&tasks).unwrap();
    let state = front(&vars(&empty, dir.path()));
    for &path in ROUTES {
        if matches!(path, "/api/focus/tomorrow" | "/api/focus") {
            assert_eq!(get(&state, path), None, "{path}");
            continue;
        }
        let (_, body) = get(&state, path).unwrap_or_else(|| panic!("missing {path}"));
        let view: Value = serde_json::from_str(&body).unwrap();
        if path == "/api/week" {
            let days = view["days"].as_array().unwrap();
            assert!(!days.is_empty() && days.iter().all(|day| day["workday"] == false));
            assert!(days
                .iter()
                .any(|day| !day["meetings"].as_array().unwrap().is_empty()));
        }
        assert_eq!(get(&state, path).unwrap().1, body);
    }
    assert_eq!(fs::read(tasks).unwrap(), before);
    for case in cases() {
        let mut paths = ROUTES.to_vec();
        if case.name == "base" {
            paths.extend(EXTRA);
        }
        check(&case, &paths);
    }
    for case in today_cases() {
        check(&case, &[TODAY]);
    }
    outlook_refresh_clears_the_saved_reconnect_flag();
    outlook_expired_sign_in_matches_python();
    outlook_proxy_hands_over_before_refresh();
    day_plan_rows_match_python();
    today_hand_overs_write_nothing();
    an_open_ask_stays_native();
}
