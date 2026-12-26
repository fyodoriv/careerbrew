//! Recorded scenarios for `tests/unit/test_issue_268.py`: promises found in
//! sent messages. Each new record holds a random `incarnation_id`, so a
//! chain compares its output, events and the records without that field.
mod common;
#[path = "common/oracle.rs"]
mod oracle;
mod port_home;

use common::*;
use serde_json::{json, Value};

const NOW: &str = "2026-11-02T09:00:00+00:00";
const LINK: &str = "https://slack.example.com/archives/D1/p2";

fn row(id: &str, thread: &str, text: &str, more: Value) -> String {
    let mut row = json!({"id": id, "source": "slack", "kind": "dm", "at": "2026-11-02T08:05:00Z",
        "title": "You wrote in a DM", "actor": "me", "thread": thread, "text": text});
    let fields = row.as_object_mut().unwrap();
    fields.extend(more.as_object().unwrap().clone());
    format!("{row}\n")
}

fn asked_and_replied() -> String {
    row(
        "slack:D1:1",
        "slack:D1",
        "the nightly job times out again",
        json!({"at": "2026-11-02T08:00:00Z", "actor": "other", "to_me": true, "from": "Sam"}),
    ) + &row(
        "slack:D1:2",
        "slack:D1",
        "Thanks! I'll look into the timeout.",
        json!({"url": LINK}),
    )
}

fn home(id: &'static str, events: &str, files: &'static [(&'static str, &'static str)]) -> Home {
    strict(NOW);
    let h = oracle::prepare_setup(&Setup {
        id,
        cli: &[],
        files,
    });
    let path = h._dir.path().join("snap/data/in/events.jsonl");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, events).unwrap();
    h
}

/// Runs the commands in one home, one after the other.
fn run(h: &Home, commands: &[Vec<&str>], side: &Side) -> Value {
    restore(h);
    let mut answers = Vec::new();
    let mut last = None;
    for args in commands {
        let seen = observe_current(h, args, side);
        answers.push(json!([seen.code, seen.stdout]));
        last = Some(seen);
    }
    let mut last = last.unwrap();
    last.files.retain(|f| !f.starts_with("work/projects.yaml "));
    let text = std::fs::read_to_string(h.data.join("work/projects.yaml")).unwrap();
    let data = careerbrew_vault::json_yaml::yaml_read(&text).unwrap();
    let mut records = careerbrew_setup::value::from_canon(&data);
    for record in records["projects"].as_object_mut().unwrap().values_mut() {
        record.as_object_mut().unwrap().remove("incarnation_id");
    }
    json!([answers, last.files, last.events, records])
}

fn chain(h: &Home, commands: &[Vec<&str>]) {
    let inputs: Vec<_> = commands
        .iter()
        .map(|args| oracle::portable_args(h, args))
        .collect();
    let expected = oracle::answer(
        &format!("chain/{}", oracle::next_case()),
        json!([oracle::start(h, &commands[0]), inputs]),
        || run(h, commands, &Side::Python),
    );
    assert_eq!(run(h, commands, &Side::Native), expected);
}

fn words(line: &str) -> Vec<&str> {
    line.split(' ').collect()
}

#[test]
fn sent_messages_become_promises() {
    // The first six are promises; the rest are not.
    let texts = "I will send it tomorrow;ok, I'm going to fix the flaky test by Friday!;\
        Let me check the logs today;i'll write the doc next week;I can review it by 2026-11-04;\
        Sure <@U1>, I'll ping <https://x.example.com/a|the owners> in 2 days;\
        Let me know when it is done;I'll be out tomorrow;I will not do that;I'll check.;\
        I can review it;Can I'll do that?;I can do that by Friday?;The timeout fired again";
    let mut events = asked_and_replied();
    for (n, text) in texts.split(';').enumerate() {
        let id = format!("slack:T{n}:1");
        events += &row(&id, &format!("slack:T{n}"), text, json!({}));
    }
    let look = "I'll look into the logs";
    events += &row("slack:O:1", "slack:O", look, json!({"actor": "other"}));
    events += &row("slack:P:1", "slack:P", look, json!({"personal": true}));
    events += &row(
        "slack:C1:9",
        "slack:C1",
        "I'll send the rollout notes tomorrow",
        json!({"kind": "message", "channel": "billing", "project": "Billing service", "url": LINK}),
    );
    let h = home(
        "map-promise-detect",
        &events,
        &[
            (".plaintext", ""),
            (
                "work/projects.yaml",
                "projects:\n  billing:\n    kind: work\n    title: Billing service\n    sources: []\n    tasks: []\n",
            ),
        ],
    );
    let file = h.data.join("in/events.jsonl");
    chain(
        &h,
        &[
            vec!["work", "feed", "add", file.to_str().unwrap()],
            words("work promise list"),
            words("work promise list --json"),
            words("day handoff show --today"),
            words("work project list --all"),
        ],
    );
}

#[test]
fn one_live_promise_replaces_the_manual_link_until_done() {
    let h = home("promise-owner", &asked_and_replied(), &[(".plaintext", "")]);
    restore(&h);
    let file = h.data.join("in/events.jsonl");
    let name = careerbrew_projects::promises::name_for("slack:D1:2");
    let run = |args: &[&str]| {
        let got = terminal_current(&h, args);
        assert_eq!(got.code, Some(0), "{args:?}: {got:?}");
        got.stdout
    };
    run(&["work", "feed", "add", file.to_str().unwrap()]);
    run(&[
        "day",
        "handoff",
        "add",
        "promises",
        "Look into the timeout",
        "--link",
        LINK,
    ]);
    let show = ["day", "handoff", "show", "--today"];
    let shown = run(&show);
    assert!(shown.contains("Promises you made (1):"), "{shown}");
    assert!(
        shown.contains(&format!("[{name}] Look into the timeout (to Sam) {LINK}")),
        "{shown}"
    );
    run(&["work", "promise", "done", &name]);
    let empty = run(&show);
    assert!(
        empty.contains("handoff: none") && !empty.contains(LINK),
        "{empty}"
    );
}

#[test]
fn a_promise_lives_until_it_is_closed_and_bad_input_names_the_fix() {
    let h = home(
        "map-promise-life",
        &asked_and_replied(),
        &[(".plaintext", "")],
    );
    let file = h.data.join("in/events.jsonl");
    let add = vec!["work", "feed", "add", file.to_str().unwrap()];
    let name = careerbrew_projects::promises::name_for("slack:D1:2");
    let n = name.as_str();
    let late = "work promise add Send-the-synthetic-notes --to Kim --due 2026-10-30";
    let step = |which, note| vec!["work", "promise", "step", n, which, note];
    let manual = vec![
        "day",
        "handoff",
        "add",
        "promises",
        "Look into the timeout",
        "--link",
        LINK,
    ];
    let list = words("work promise list --json");
    let all = words("work promise list --all --json");
    let show = words("day handoff show --today");
    chain(
        &h,
        &[
            add.clone(),
            words(late),
            words("work promise add Send-the-notes"),
            words("work promise add Send-the-notes"),
            list.clone(),
            step("research", "read the job log"),
            list.clone(),
            step("draft", "follow-up drafted for Sam"),
            manual,
            show.clone(),
            vec!["work", "project", "archive", n],
            all.clone(),
            vec!["work", "project", "unarchive", n],
            list,
            vec!["work", "promise", "done", n],
            show,
            add,
            words("work promise scan"),
            all.clone(),
            vec!["work", "project", "unarchive", n],
            vec!["day", "handoff", "done", n],
            words("work promise done promise-00000000"),
            vec!["work", "promise", "add", "Send it", "--due", "next friday"],
            words("work promise add Send --link javascript:alert(1)"),
            all,
        ],
    );
}

/// Python keeps the events of an import when the project file holds no
/// mapping, logs a `work.promise` error and leaves the file as it is (#2261).
#[test]
fn a_projects_file_that_holds_a_list_keeps_the_events_and_logs_the_promise_error() {
    let broken = "- a list\n";
    let home = port_home::Home::new(&[
        ("work/projects.yaml", broken),
        ("in/events.jsonl", &asked_and_replied()),
    ]);
    let file = home.data.join("in/events.jsonl");
    let out = home.ok(NOW, &["work", "feed", "add", file.to_str().unwrap()]);
    assert!(out.contains("added 2 event(s)"), "{broken}: {out}");
    assert_eq!(home.read("work/projects.yaml"), broken);
    assert_eq!(home.read("work/feed/events.jsonl").lines().count(), 2);
    let log = home.read("logs/events.jsonl");
    let failed = log.lines().any(|line| {
        let row: Value = serde_json::from_str(line).unwrap();
        row["event"] == "work.promise" && row["status"] == "error" && row["story"] == "us-99"
    });
    assert!(failed, "{broken}: {log}");
}

/// Before the first write, native leaves to Python the YAML it cannot read
/// (broken, or a `<<` merge key that PyYAML reads).
#[test]
fn a_projects_file_that_only_python_can_judge_is_handed_over_before_a_write() {
    let merged = "base: &base {kind: work}\nprojects:\n  alpha:\n    <<: *base\n    sources: []\n";
    for broken in ["projects: [\n", merged] {
        let home = port_home::Home::new(&[
            ("work/projects.yaml", broken),
            ("in/events.jsonl", &asked_and_replied()),
        ]);
        let file = home.data.join("in/events.jsonl");
        let args = ["work", "feed", "add", file.to_str().unwrap()];
        let code = home.run(NOW, &args).0;
        assert_eq!(code, 64, "{broken}");
        assert_eq!(home.read("work/projects.yaml"), broken);
        assert!(
            !home.data.join("work/feed/events.jsonl").exists(),
            "{broken}"
        );
    }
}
