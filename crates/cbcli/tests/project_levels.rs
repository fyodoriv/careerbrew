//! Project levels (#20) and the window before a meeting (#21). All data is made
//! up. No Python runs.

mod port_home;

use port_home::Home;
use serde_json::{json, Value};

/// A Monday.
const MONDAY: &str = "2026-11-02T09:00:00+00:00";

fn home() -> Home {
    let home = Home::new(&[]);
    home.ok(MONDAY, &["init"]);
    for name in ["alpha", "beta", "gamma"] {
        home.ok(MONDAY, &["work", "project", "add", name]);
    }
    home
}

fn set(home: &Home, project: &str, rest: &[&str]) -> String {
    let mut args = vec!["work", "project", "set", project];
    args.extend(rest);
    home.ok(MONDAY, &args)
}

fn json_out(home: &Home, now: &str, args: &[&str]) -> Value {
    let out = home.ok(now, args);
    serde_json::from_str(&out).unwrap_or_else(|_| panic!("{out}"))
}

/// The first word of each line.
fn heads(text: &str) -> Vec<&str> {
    text.lines()
        .filter_map(|line| line.split_whitespace().next())
        .collect()
}

#[test]
fn focus_projects_lead_the_list_and_background_ones_share_a_line() {
    let home = home();
    let before = home.ok(MONDAY, &["work", "project", "list"]);
    let said = set(&home, "gamma", &["--focus", "focus"]);
    assert!(said.contains("level focus"), "{said}");
    set(&home, "beta", &["--focus", "background"]);

    let text = home.ok(MONDAY, &["work", "project", "list"]);
    assert_eq!(heads(&text), ["gamma", "alpha", "background"], "{text}");
    assert!(text.ends_with("background (1): beta\n"), "{text}");

    let rows = json_out(&home, MONDAY, &["work", "project", "list", "--json"]);
    let shown: Vec<_> = rows
        .as_array()
        .unwrap()
        .iter()
        .map(|row| (row["name"].as_str().unwrap(), row.get("focus").cloned()))
        .collect();
    assert_eq!(
        shown,
        [
            ("gamma", Some(json!("focus"))),
            ("alpha", None),
            ("beta", Some(json!("background"))),
        ]
    );

    // Off by default: with no level set, the list is what it was.
    set(&home, "gamma", &["--focus", "none"]);
    set(&home, "beta", &["--focus", "none"]);
    assert_eq!(home.ok(MONDAY, &["work", "project", "list"]), before);
}

#[test]
fn an_unknown_level_is_refused_and_saves_nothing() {
    let home = home();
    let before = home.read("work/projects.yaml");
    let (code, out, err) = home.run_with(
        MONDAY,
        &[],
        &["work", "project", "set", "alpha", "--focus", "urgent"],
    );
    assert_eq!(code, 1, "{out}{err}");
    assert!(err.contains("use focus or background"), "{err}");
    assert_eq!(home.read("work/projects.yaml"), before);
}

#[test]
fn the_session_list_and_the_day_brief_put_focus_first() {
    let home = home();
    let brief = json_out(&home, MONDAY, &["day", "run", "--json"]);
    assert!(brief.get("projects").is_none(), "{brief}");

    home.ok(
        MONDAY,
        &["work", "session", "open", "beta", "--id", "s-beta"],
    );
    home.ok(
        MONDAY,
        &["work", "session", "open", "gamma", "--id", "s-gamma"],
    );
    set(&home, "gamma", &["--focus", "focus"]);
    set(&home, "beta", &["--focus", "background"]);

    let rows = json_out(&home, MONDAY, &["work", "session", "list", "--json"]);
    assert_eq!(
        port_home::column(&rows["sessions"], "project"),
        ["gamma", "beta"]
    );
    let (_, text) = home.tty(MONDAY, &[], &["work", "session", "list"]);
    let background: Vec<_> = text
        .lines()
        .filter(|line| line.starts_with("background"))
        .collect();
    assert_eq!(background.len(), 1, "{text}");
    assert!(background[0].contains("beta (s-beta)"), "{text}");
    assert!(text.find("gamma") < text.find("background"), "{text}");

    let brief = json_out(&home, MONDAY, &["day", "run", "--json"]);
    assert_eq!(brief["projects"]["focus"], json!(["gamma"]), "{brief}");
    assert_eq!(brief["projects"]["background"], "beta", "{brief}");
    let plan = home.ok(MONDAY, &["day", "plan"]);
    assert!(plan.contains("focus projects: gamma\n"), "{plan}");
    assert!(plan.contains("background projects: beta\n"), "{plan}");
}

/// The registry gives the web form and the command line the same options.
#[test]
fn the_web_form_and_the_command_line_take_the_same_options() {
    let home = home();
    let row = json_out(&home, MONDAY, &["actions", "work.project.set", "--json"]);
    let row = row.as_array().map_or(&row, |rows| &rows[0]);
    assert_eq!(row["ui"], true);
    let flags: Vec<_> = row["args"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|arg| arg["flag"].as_str())
        .collect();
    for flag in ["--focus", "--window-before", "--window-days"] {
        assert!(flags.contains(&flag), "{flags:?}");
    }
}

/// A meeting on Thursday 5 November 2026.
fn with_meeting(home: &Home) {
    let feed = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:one@example.com\r\nDTSTART:20261105T150000Z\r\nDTEND:20261105T160000Z\r\nSUMMARY:Planning review\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
    let path = home.base.join("team.ics");
    std::fs::write(&path, feed).unwrap();
    home.write(
        "day/calendars.yaml",
        &format!("calendars:\n- {{kind: ics, path: '{}'}}\n", path.display()),
    );
}

#[test]
fn outside_its_window_no_session_opens_and_the_brief_names_the_next_one() {
    let home = home();
    with_meeting(&home);
    set(
        &home,
        "alpha",
        &["--window-before", "planning review", "--window-days", "2"],
    );
    let open = ["work", "session", "open", "alpha", "--id", "s-alpha"];

    // Monday: the window starts two workdays before Thursday, on Tuesday.
    let (code, out, err) = home.run_with(MONDAY, &[], &open);
    assert_eq!(code, 1, "{out}{err}");
    assert!(err.contains("2026-11-03"), "{err}");
    let brief = json_out(&home, MONDAY, &["day", "run", "--json"]);
    assert_eq!(
        brief["projects"]["waiting"],
        json!([{"project": "alpha", "next_window": "2026-11-03"}]),
        "{brief}"
    );
    let plan = home.ok(MONDAY, &["day", "plan"]);
    assert!(
        plan.contains("alpha: next window starts 2026-11-03\n"),
        "{plan}"
    );

    home.ok("2026-11-03T09:00:00+00:00", &open);
    home.ok("2026-11-05T09:00:00+00:00", &open);

    // The day after the meeting, with no next one in the calendar.
    let (code, _, err) = home.run_with("2026-11-06T09:00:00+00:00", &[], &open);
    assert_eq!(code, 1, "{err}");
    assert!(err.contains("no \"planning review\" meeting"), "{err}");

    set(&home, "alpha", &["--window-before", "none"]);
    home.ok("2026-11-06T09:00:00+00:00", &open);
}

#[test]
fn a_window_with_no_readable_calendar_blocks_nothing() {
    let home = home();
    set(&home, "alpha", &["--window-before", "planning review"]);
    home.ok(
        MONDAY,
        &["work", "session", "open", "alpha", "--id", "s-alpha"],
    );
    let brief = json_out(&home, MONDAY, &["day", "run", "--json"]);
    assert_eq!(brief["projects"]["unchecked"], json!(["alpha"]), "{brief}");
}
