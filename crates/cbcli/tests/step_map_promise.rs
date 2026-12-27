//! Recorded scenarios for issue #268. Promises found in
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
    let analysis = std::fs::read_to_string(h.data.join("work/feed/events.jsonl")).unwrap();
    let reply = analysis
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .find(|event| event["id"] == "slack:D1:2")
        .unwrap();
    assert!(!reply.to_string().to_lowercase().contains("look into"));
}

#[test]
fn a_second_pull_and_scan_keep_one_dropped_promise() {
    let home = port_home::Home::new(&[
        (
            "work/connectors.yaml",
            "connectors:\n- {kind: slack, token: 'env:CB_SYNTH_SLACK'}\n",
        ),
        (
            "http/slack.com/api_auth.test.json",
            r#"{"ok":true,"user_id":"U0ME"}"#,
        ),
    ]);
    let message = json!({"ts":"1792593000.000200","user":"U0ME","username":"me",
        "channel":{"id":"D0ALEX","name":"U0ALEX","is_im":true},
        "permalink": LINK, "text":"I'll look into the timeout"});
    home.write(
        "http/slack.com/api_search.messages.json",
        &json!({"ok":true,"messages":{"matches":[message]}}).to_string(),
    );
    let now = "2026-10-21T18:00:00+00:00";
    let pull = || {
        let http = home.data.join("http");
        let envs = [
            ("CAREERBREW_HTTP_FIXTURES", http.to_str().unwrap()),
            ("CB_SYNTH_SLACK", "synthetic"),
        ];
        let (code, out, err) = home.run_with(now, &envs, &["work", "feed", "pull"]);
        assert_eq!(code, 0, "{out}{err}");
        assert!(
            out.contains("pulled 1 source(s):") && out.contains("0 error(s)"),
            "{out}{err}"
        );
    };
    pull();
    let open = home.json(now, &words("work promise list --json"));
    let rows = open["promises"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    let name = rows[0]["name"].as_str().unwrap();
    assert_eq!(rows[0]["url"], LINK);
    let saved = home.read("work/projects.yaml");
    let (code, out, err) = home.run(now, &["work", "promise", "step", name, "send", "x"]);
    assert_eq!(code, 2, "{out}{err}");
    assert!(
        err.contains("argument step: invalid choice: 'send' (choose from research, draft, status)"),
        "{out}{err}"
    );
    assert_eq!(home.read("work/projects.yaml"), saved);
    home.ok(now, &["work", "promise", "dropped", name]);
    let dropped = home.read("work/projects.yaml");
    pull();
    assert_eq!(home.read("work/projects.yaml"), dropped);
    let scan = home.ok(now, &words("work promise scan"));
    assert_eq!(
        scan.trim(),
        "promises: 0 new from 1 sent message(s) still kept"
    );
    assert_eq!(home.read("work/projects.yaml"), dropped);
    assert_eq!(
        home.json(now, &words("work promise list --json"))["promises"],
        json!([])
    );
    let all = home.json(now, &words("work promise list --all --json"));
    let kept = all["promises"].as_array().unwrap();
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0]["name"], name);
    assert_eq!(kept[0]["closed"], "dropped");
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
    let failed = |line: &str| {
        let row: Value = serde_json::from_str(line).unwrap();
        row["event"] == "work.promise" && row["status"] == "error" && row["story"] == "us-99"
    };
    assert!(log.lines().any(failed), "{broken}: {log}");

    // A later read can fail before the promise writer sees any projects.
    // Seal valid YAML in another synthetic home so this import cannot open it.
    let other = port_home::Home::new(&[]);
    let key = careerbrew_vault::synthetic::key_for_data(
        &other.data,
        &other.base.join("backup.key"),
        true,
    )
    .unwrap();
    let sealed = careerbrew_vault::seal(&key, b"projects: {}\n").unwrap();
    let projects = home.data.join("work/projects.yaml");
    std::fs::write(&projects, &sealed).unwrap();
    home.write(
        "in/events.jsonl",
        &row(
            "slack:D1:3",
            "slack:D1",
            "I'll send note 3 today",
            json!({}),
        ),
    );
    let out = home.ok(NOW, &["work", "feed", "add", file.to_str().unwrap()]);
    assert!(out.contains("added 1 event(s)"), "{out}");
    assert_eq!(std::fs::read(projects).unwrap(), sealed);
    let analysis = home.read("work/feed/events.jsonl");
    let mut ids: Vec<String> = analysis
        .lines()
        .map(|line| {
            serde_json::from_str::<Value>(line).unwrap()["id"]
                .as_str()
                .unwrap()
                .to_owned()
        })
        .collect();
    ids.sort();
    assert_eq!(ids, ["slack:D1:1", "slack:D1:2", "slack:D1:3"]);
    let after = home.read("logs/events.jsonl");
    assert!(after.strip_prefix(&log).unwrap().lines().any(failed));
}

#[test]
fn malformed_projects_stop_before_import() {
    let h = home(
        "broken-projects",
        &asked_and_replied(),
        &[(".plaintext", ""), ("work/projects.yaml", "projects: [\n")],
    );
    restore(&h);
    let file = h.data.join("in/events.jsonl");
    assert_damage(&h, &["work","feed","add",file.to_str().unwrap()],
        "error: work/projects.yaml, line 1: key projects is not readable YAML (fix: restore it from a backup). Nothing was changed.");
}

#[test]
fn feed_add_keeps_merged_project_fields_when_tracking_a_promise() {
    let h = home(
        "merged-projects",
        &asked_and_replied(),
        &[
            (".plaintext", ""),
            (
                "work/projects.yaml",
                "base: &base {kind: work}\nprojects:\n  alpha:\n    <<: *base\n    sources: []\n",
            ),
        ],
    );
    let file = h.data.join("in/events.jsonl");
    let add = vec!["work", "feed", "add", file.to_str().unwrap()];
    assert_eq!(
        run(&h, &[add], &Side::Native),
        json!([
            [[0, "added 2 event(s), updated 0; originals kept encrypted, apart from the analysis (see: careerbrew work feed show)\n"]],
            [
                ".plaintext 0 cbf29ce484222325",
                "in/events.jsonl 440 5631e74963ac397a",
                "work/.projects.yaml.lock 0 cbf29ce484222325",
                "work/feed/.lock 0 cbf29ce484222325",
                "work/feed/events.jsonl 952 b81dc83a2a19a487",
                "work/feed/feed-cycle.json 252 2dfd2ecc3c284022",
                "work/feed/originals.jsonl 730 5e1f81c598139282"
            ],
            [
                r#"event": "work.feed.ingest";new": 2;pruned": 0;source_kind": "user";status": "ok";updated": 0;v": "0.1.0";"#,
                r#"action": "track";count": 1;event": "work.promise";status": "ok";v": "0.1.0";"#,
                r#"command": "work.feed";event": "cli.run";status": "ok";v": "0.1.0";via": "cli";"#
            ],
            {"projects": {
                "alpha": {"kind": "work", "sources": []},
                "promise-4fde10e7": {
                    "kind": "promise", "title": "Look into the timeout",
                    "created_at": NOW, "memory": "", "stale_after_days": 7, "tasks": [],
                    "promise": {"event": "slack:D1:2", "to": "Sam", "due": "",
                        "made_at": "2026-11-02T08:05:00Z", "steps": {}},
                    "sources": [{"kind": "chat", "ref": LINK, "reference": true,
                        "checked_at": null, "status": ""}]
                }
            }}
        ])
    );
}
