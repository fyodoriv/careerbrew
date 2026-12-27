//! `work focus`, `day pm-grade` and `day send` on saved files of an odd shape
//! (#2073): where Python reads the file, native gives the same page; where
//! Python stops, native names the file and writes nothing.
mod common;
#[path = "python_need/home.rs"]
mod home;
#[path = "common/oracle.rs"]
mod oracle;
#[path = "python_need/used.rs"]
mod used;

use common::*;

const NOW: &str = "2026-12-03T10:00:00";
/// After the end of work, when Python's focus page reads no saved plan.
const LATE: &str = "2026-12-03T22:00:00";

fn put(h: &Home, rel: &str, text: Option<&str>) {
    restore(h);
    let at = h.data.join(rel);
    match text {
        None => {
            let _ = std::fs::remove_file(&at);
            std::fs::create_dir_all(&at).unwrap();
        }
        Some(text) => {
            let keys =
                |create| careerbrew_vault::synthetic::key_for_data(&h.data, h.key.as_ref(), create);
            careerbrew_vault::store::Store::new(&h.data, true, &keys)
                .write_text(&at, text)
                .unwrap();
        }
    }
}

/// The used home at `now`, with a snapshot that each case restores.
fn saved_home(now: &str) -> Home {
    strict(now);
    let h = home::snapshot(false);
    used::fill(&h);
    restore(&h);
    // The provisioning events carry wall time and are not inputs to a day page.
    std::fs::remove_file(h.data.join("logs/events.jsonl")).unwrap();
    let live = h.home.parent().unwrap();
    let snap = live.with_file_name("snap");
    // The sample repo's `git commit` can leave maintenance running, and its
    // lock must not vanish during the copy.
    let lock = live.join("home/sample-repo/.git/objects/maintenance.lock");
    for _ in 0..200 {
        if !lock.exists() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    std::fs::remove_dir_all(&snap).unwrap();
    copy_tree(live, &snap);
    h
}

fn probe(args: &[&str], chunk: usize) {
    probe_at(NOW, args, chunk);
}

const BAD_OWNER: &str = "error: day/calendars.yaml, item 1, key me: key me needs addresses (fix: write me as a list of email addresses). Nothing was changed.";

fn repair(rel: &str, case: &str, args: &[&str]) -> String {
    let key = match rel {
        "goals.yaml" => "long_term",
        "day/calendars.yaml" if args[1] == "focus" => return BAD_OWNER.into(),
        "day/calendars.yaml" => "me",
        "work/projects.yaml" if case.starts_with("promise") => "promise",
        "work/projects.yaml" => "sources",
        "work/tasks.yaml" if case.starts_with("folder") => "tasks",
        "work/tasks.yaml" => "links",
        "work/evidence.jsonl" => case.split_whitespace().next().unwrap(),
        "day/work-2026-12-03.json" => "work",
        "day/plan-2026-12-03.json" if case.starts_with("goal") => "title",
        "day/plan-2026-12-03.json" => "schedule",
        _ => panic!("unexpected damaged file: {rel}"),
    };
    format!("error: {rel}, item 1, key {key}: invalid {key} (fix: restore it from a backup). Nothing was changed.")
}

fn probe_at(now: &str, args: &[&str], chunk: usize) {
    let h = saved_home(now);
    let files = used::files();
    let mut cases: Vec<(String, &str, Option<String>)> = vec![(
        "base".into(),
        "goals.yaml",
        Some(files["goals.yaml"].clone()),
    )];
    for v in [
        "null", "7", "true", "x", "\"\"", "{}", "{a: 1}", "[x]", "[7]",
    ] {
        cases.push((
            format!("long_term {v}"),
            "goals.yaml",
            Some(files["goals.yaml"].replace("long_term: []", &format!("long_term: {v}"))),
        ));
    }
    for v in [
        "7",
        "true",
        "0",
        "x",
        "sample@example.invalid",
        "{a: 1}",
        "[7]",
        "[{}]",
    ] {
        cases.push((
            format!("me {v}"),
            "day/calendars.yaml",
            Some(format!(
                "calendars:\n- {{kind: ics, path: ~/sample.ics, me: {v}}}\n"
            )),
        ));
    }
    let project = |body: &str| {
        format!("projects:\n  alpha:\n    created_at: '2026-12-01T10:00:00+00:00'\n{body}")
    };
    for v in ["null", "7", "x", "\"\"", "{}", "{a: 1}"] {
        cases.push((
            format!("sources {v}"),
            "work/projects.yaml",
            Some(project(&format!("    sources: {v}\n"))),
        ));
    }
    cases.push((
        "sources missing".into(),
        "work/projects.yaml",
        Some(project("    memory: ''\n")),
    ));
    for v in ["7", "x", "[1]", "{}", "0"] {
        cases.push((
            format!("promise {v}"),
            "work/projects.yaml",
            Some(project(&format!("    sources: []\n    promise: {v}\n"))),
        ));
    }
    let task = |links: &str| {
        format!("tasks:\n- id: t001\n  title: Write the sample notes\n  impact: 3\n  urgency: 3\n  estimate_h: 2.0\n  status: open\n  added_at: '2026-12-02T10:00:00-05:00'\n  links: {links}\n")
    };
    for v in [
        "null",
        "0",
        "false",
        "\"\"",
        "{}",
        "7",
        "true",
        "https://example.invalid/s",
        "{url: https://example.invalid/m}",
        "[7]",
        "[[]]",
    ] {
        cases.push((format!("links {v}"), "work/tasks.yaml", Some(task(v))));
    }
    let note = |fields: &str| {
        format!("{{\"id\": \"note:1\", \"kind\": \"note\", \"origin\": \"user\", \"impact\": \"\", {fields}}}\n")
    };
    let (at, title, tags) = (
        "\"at\": \"2026-12-02T10:00:00-05:00\"",
        "\"title\": \"Shipped a sample change\"",
        "\"tags\": []",
    );
    for v in ["null", "7", "\"2026-12-01\"", "\"sample\""] {
        cases.push((
            format!("at {v}"),
            "work/evidence.jsonl",
            Some(note(&format!("\"at\": {v}, {title}, {tags}"))),
        ));
    }
    for v in ["null", "7", "[]"] {
        cases.push((
            format!("title {v}"),
            "work/evidence.jsonl",
            Some(note(&format!("{at}, \"title\": {v}, {tags}"))),
        ));
    }
    for v in ["null", "7", "\"x\"", "[7]", "[[]]", "{}"] {
        cases.push((
            format!("tags {v}"),
            "work/evidence.jsonl",
            Some(note(&format!("{at}, {title}, \"tags\": {v}"))),
        ));
    }
    let plan = &files["day/plan-2026-12-03.json"];
    let exercise = "\"Coding: 1 exercise(s) in arrays and hashing\"";
    assert!(plan.contains(exercise));
    cases.push((
        "goal title 7".into(),
        "day/plan-2026-12-03.json",
        Some(plan.replace(exercise, "7")),
    ));
    cases.push((
        "goal title gone".into(),
        "day/plan-2026-12-03.json",
        Some(plan.replace(&format!("\"title\": {exercise}"), "\"x\": 1")),
    ));
    for v in ["7", "\"\"", "{}"] {
        cases.push((
            format!("schedule {v}"),
            "day/plan-2026-12-03.json",
            Some(format!("{{\"day\": \"2026-12-03\", \"schedule\": {v}}}")),
        ));
    }
    cases.push((
        "done task links 7".into(),
        "work/tasks.yaml",
        Some(task("7").replace("status: open", "status: done")),
    ));
    cases.push((
        "schedule text".into(),
        "day/plan-2026-12-03.json",
        Some("{\"day\": \"2026-12-03\", \"schedule\": \"x\"}".into()),
    ));
    for (name, from, to) in [
        (
            "higher level",
            "target_level: senior",
            "target_level: staff",
        ),
        (
            "unknown level",
            "target_level: senior",
            "target_level: sample",
        ),
        ("unknown ladder", "ladder: generic-swe", "ladder: sample"),
    ] {
        let settings = files["settings.yaml"].replace(from, to);
        cases.push((name.into(), "settings.yaml", Some(settings)));
    }
    for rel in [
        "work/tasks.yaml",
        "metrics.jsonl",
        "day/plan-2026-12-03.json",
        "day/work-2026-12-03.json",
    ] {
        cases.push((format!("folder {rel}"), rel, None));
    }

    for (name, rel, text) in cases.iter().skip(chunk).step_by(4) {
        // Python grades a saved plan whose step lost its title and saves it
        // again in its own way; only the focus page stops on it.
        if name == "goal title gone" && args[1] != "focus" {
            continue;
        }
        put(&h, rel, text.as_deref());
        let reference = oracle::reference_current(
            &h,
            args,
            serde_json::json!([oracle::start(&h, args), name, rel, text]),
        );
        put(&h, rel, text.as_deref());
        if matches!(
            name.as_str(),
            "long_term null"
                | "long_term 7"
                | "long_term true"
                | "long_term x"
                | "done task links 7"
        ) {
            assert_eq!(reference.code, Some(1), "{name} {args:?}");
            assert_damage(&h, args, &repair(rel, name, args));
            continue;
        }
        let before = data(&h);
        let original = data_tree(&h.data);
        let native = observe_current(&h, args, &Side::Native);
        let said = format!("{args:?} {name}: {:?} {}", native.code, native.stdout);
        if native.code == Some(64) {
            assert_eq!(data(&h), before, "{said}: a hand-over wrote");
            continue;
        }
        if native.code == Some(1) && native.stdout.is_empty() {
            assert_ne!(reference.code, Some(0), "reference reads {said}");
            assert_eq!(data_tree(&h.data), original, "{said}");
            assert_damage(&h, args, &repair(rel, name, args));
            continue;
        }
        assert_eq!(native.code, reference.code, "{said}");
        if reference.code == Some(0) || matches!(name.as_str(), "unknown ladder" | "unknown level")
        {
            let native = oracle::observed(oracle::result(&native));
            assert_eq!(native.stdout, reference.stdout, "{said}");
            assert_eq!(native.files, reference.files, "{said}");
        } else {
            assert!(native.stdout.contains("cannot read "), "{said}");
            assert_eq!(data(&h), before, "{said}: a stop wrote");
        }
    }
}

/// The data files, without the event log and the empty lock files a read takes.
fn data(h: &Home) -> Vec<String> {
    let mut rows = Vec::new();
    walk(&h.data, &h.data, &mut rows);
    rows.retain(|row| !row.starts_with("logs/") && !row.contains(".lock "));
    rows.sort();
    rows
}

#[test]
fn focus_0() {
    probe(&["work", "focus"], 0);
}

#[test]
fn focus_1() {
    probe(&["work", "focus"], 1);
}

#[test]
fn focus_2() {
    probe(&["work", "focus"], 2);
}

#[test]
fn focus_3() {
    probe(&["work", "focus"], 3);
}

#[test]
fn grade_0() {
    probe(&["day", "pm-grade"], 0);
}

#[test]
fn grade_1() {
    probe(&["day", "pm-grade"], 1);
}

#[test]
fn grade_2() {
    probe(&["day", "pm-grade"], 2);
}

#[test]
fn grade_3() {
    probe(&["day", "pm-grade"], 3);
}

#[test]
fn send_0() {
    probe(&["day", "send"], 0);
}

#[test]
fn send_1() {
    probe(&["day", "send"], 1);
}

#[test]
fn send_2() {
    probe(&["day", "send"], 2);
}

#[test]
fn send_3() {
    probe(&["day", "send"], 3);
}

#[test]
fn late_focus_0() {
    probe_at(LATE, &["work", "focus"], 0);
}

#[test]
fn late_focus_1() {
    probe_at(LATE, &["work", "focus"], 1);
}

#[test]
fn late_focus_2() {
    probe_at(LATE, &["work", "focus"], 2);
}

#[test]
fn late_focus_3() {
    probe_at(LATE, &["work", "focus"], 3);
}

/// A bad owner stops before a remote fetch. Focus reads closed tasks too.
#[test]
fn focus_checks_the_owner_and_closed_task_links_before_a_write() {
    let h = saved_home(NOW);
    let args = &["work", "focus"];
    put(
        &h,
        "day/calendars.yaml",
        Some("calendars:\n- {kind: ics, url: 'https://example.invalid/c.ics', me: 7}\n"),
    );
    assert_damage(&h, args, BAD_OWNER);
    let done = "tasks:\n- id: t001\n  title: Sample\n  status: done\n  links: 7\n";
    put(&h, "work/tasks.yaml", Some(done));
    assert_damage(
        &h,
        args,
        &repair("work/tasks.yaml", "done task links", args),
    );
}

/// Python follows a day log that is a link.
#[test]
fn a_linked_day_log_is_graded_as_python_grades_it() {
    let h = saved_home(NOW);
    let link = || {
        restore(&h);
        let target = h.data.join("day/linked-log.md");
        std::fs::write(&target, "Shipped a sample change.\n").unwrap();
        let log = h.data.join("day/log-2026-12-03.md");
        let _ = std::fs::remove_file(&log);
        std::os::unix::fs::symlink("linked-log.md", &log).unwrap();
    };
    link();
    let args = &["day", "pm-grade"];
    let reference = oracle::reference_current(
        &h,
        args,
        serde_json::json!([
            oracle::start(&h, args),
            "linked-log.md",
            "Shipped a sample change.\n",
        ]),
    );
    link();
    let native = observe_current(&h, &["day", "pm-grade"], &Side::Native);
    assert!(
        native.code == Some(64) || native.code == reference.code,
        "{:?}: {}",
        native.code,
        native.stdout
    );
    assert!(!native.stdout.contains("cannot read "), "{}", native.stdout);
}
