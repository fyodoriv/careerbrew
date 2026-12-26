//! Throwaway probe: what Python and native (shape check off) do per shape.
mod common;
#[path = "python_need/home.rs"]
mod home;
#[path = "python_need/used.rs"]
mod used;

use common::*;

const NOW: &str = "2026-12-03T10:00:00";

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

fn probe(args: &[&str], chunk: usize) {
    strict(NOW);
    let h = home::snapshot(false);
    used::fill(&h);
    restore(&h);
    let live = h.home.parent().unwrap();
    let snap = live.with_file_name("snap");
    std::fs::remove_dir_all(&snap).unwrap();
    copy_tree(live, &snap);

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
    cases.push((
        "schedule text".into(),
        "day/plan-2026-12-03.json",
        Some("{\"day\": \"2026-12-03\", \"schedule\": \"x\"}".into()),
    ));
    for rel in [
        "work/tasks.yaml",
        "metrics.jsonl",
        "day/plan-2026-12-03.json",
        "day/work-2026-12-03.json",
    ] {
        cases.push((format!("folder {rel}"), rel, None));
    }

    let mut table = String::new();
    {
        put(&h, "goals.yaml", Some(&files["goals.yaml"]));
        let good = observe_current(&h, args, &Side::Native);
        for (name, rel, text) in cases.iter().skip(chunk).step_by(4) {
            put(&h, rel, text.as_deref());
            let python = observe_current(&h, args, &Side::Python);
            put(&h, rel, text.as_deref());
            let native = observe_current(&h, args, &Side::Native);
            let mut apart = Vec::new();
            if python.stdout != native.stdout {
                apart.push("out");
            }
            if python.files != native.files {
                apart.push("files");
            }
            let last = |text: &str| {
                text.lines()
                    .last()
                    .unwrap_or("")
                    .chars()
                    .take(90)
                    .collect::<String>()
            };
            table.push_str(&format!(
                "PROBE|{}|{name}|py={:?} rust={:?} {apart:?}|good={}",
                args[1],
                python.code,
                native.code,
                native.stdout == good.stdout
            ));
            if !apart.is_empty() {
                table.push_str(&format!(
                    "|P:{}|R:{}",
                    last(&python.stdout),
                    last(&native.stdout)
                ));
            }
            table.push('\n');
        }
    }
    panic!("\n{table}");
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
