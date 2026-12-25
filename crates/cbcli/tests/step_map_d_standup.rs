//! Recorded standup reports for the Part D unit test map (#2088).
mod common;
#[allow(dead_code)]
#[path = "common/oracle.rs"]
mod oracle;
mod port_home;

use common::{base, repo, Setup};
use serde_json::{json, Value};
use std::process::Command;

const NOW: &str = "2026-10-19T09:00:00-04:00";
const PATH: &str = "/api/standup";
const SETTINGS: &str =
    "timezone: America/Toronto\nstandup_tz: America/Toronto\nstandup_me: ['Jane Doe']\n";

fn jsonl(rows: &[Value]) -> String {
    rows.iter().map(|row| format!("{row}\n")).collect()
}

#[test]
fn standup_keeps_distinct_actions_and_merges_copies() {
    common::strict_here(NOW);
    let rows = json!({
        "rows": [
            {"title":"Order <export>", "status":"In review", "owner":"Jane Doe", "keys":["PROJ-21"], "aliases":["export"]},
            {"title":"Billing", "owner":"Sam", "project":"billing"},
            {"title":"No project", "owner":"me", "project":null}
        ],
        "groups": [
            {"label":"Tooling", "repos":["tools"], "never_rows":true},
            {"label":"Reviews", "aliases":["reviewed"]}
        ],
        "saved_at":"2026-10-19T09:00:00-04:00"
    });
    let evidence = |id: &str, kind: &str, repo: &str, title: &str, url: &str| json!({"id":id,"kind":kind,"repo":repo,"title":title,"url":url,"at":"2026-10-16T13:00:00-04:00","tags":[],"origin":"user"});
    let feed = |id: &str, kind: &str, url: &str, title: &str, project: Value| json!({"id":id,"source":"github","kind":kind,"url":url,"title":title,"project":project,"actor":"me","at":"2026-10-16T18:30:00Z"});
    let pr = "https://github.example.com/synthetic/shop/pull/12";
    let evidence_rows = jsonl(&[
        evidence(
            "pr:synthetic/shop#12",
            "pr",
            "synthetic/shop",
            "PROJ-21 Add export endpoint",
            pr,
        ),
        evidence(
            "git:shop:123abc",
            "commit",
            "shop",
            "PROJ-21 Add export endpoint (#12)",
            "",
        ),
        evidence(
            "git:tools:456def",
            "commit",
            "tools",
            "feat: export tool",
            "",
        ),
        evidence(
            "git:shop:111aaa",
            "commit",
            "shop",
            "fix: decode UTF-8 files",
            "",
        ),
        evidence(
            "git:shop:222bbb",
            "commit",
            "shop",
            "fix: decode UTF-8 files",
            "",
        ),
        evidence("note:1", "note", "shop", "Reviewed a queue design", ""),
        evidence("note:2", "note", "shop", "Reviewed a queue design", ""),
    ]);
    let feed_rows = jsonl(&[
        feed(
            "gh:merge:12",
            "merge",
            pr,
            "Merged pull request #12",
            json!(null),
        ),
        feed(
            "gh:1",
            "transition",
            "https://example.com/PROJ-21",
            "Moved a ticket to review",
            json!(""),
        ),
        feed(
            "gh:2",
            "transition",
            "https://example.com/PROJ-22",
            "Moved a ticket to review",
            json!("Billing"),
        ),
        feed(
            "gh:3",
            "transition",
            "https://example.com/PROJ-23",
            "<script>SYNTHETIC</script>",
            json!(""),
        ),
    ]);
    let stored = rows.to_string();
    let files = [
        (".plaintext", ""),
        ("settings.yaml", SETTINGS),
        ("work/standup.json", stored.as_str()),
        ("work/evidence.jsonl", evidence_rows.as_str()),
        ("work/feed/events.jsonl", feed_rows.as_str()),
    ];
    let input = files.map(|(path, body)| (path, &*body.to_owned().leak()));
    let home = oracle::prepare_setup(&Setup {
        id: "standup-reports",
        cli: &[],
        files: Box::leak(Box::new(input)),
    });
    let record = |body: &Value| {
        json!({
            "since": body["window"]["since"], "rows": body["rows"], "groups": body["groups"],
            "hidden": body["hidden"], "counts": body["counts"], "has_rows": body["has_rows"],
        })
    };
    let want = oracle::answer(
        "standup-report",
        oracle::start(&home, &["GET", PATH]),
        || {
            let mut cmd = Command::new(repo().join(".venv/bin/python"));
            base(&mut cmd, &home);
            let output = cmd.args(["-c", "import json; from careerbrew.server import standup_view; print(json.dumps(standup_view()))"]).output().unwrap();
            assert!(output.status.success(), "{output:?}");
            record(&serde_json::from_slice(&output.stdout).unwrap())
        },
    );
    let native = port_home::Home::new(&files);
    let (status, body) = native.get(NOW, PATH).expect("native standup view");
    assert_eq!(status, 200, "{body}");
    assert_eq!(record(&body), want);
    assert!(body["page"]
        .as_str()
        .unwrap()
        .ends_with("/out/standup.html"));

    let (code, printed, err) = native.run(NOW, &["work", "standup", "--show"]);
    assert_eq!(code, 0, "{printed}{err}");
    assert!(
        printed.contains("titles hidden") && printed.contains("out/standup.html"),
        "{printed}"
    );
    assert!(
        !printed.contains("Order <export>") && !printed.contains("Add export endpoint"),
        "{printed}"
    );
    let page = native.read("out/standup.html");
    assert!(
        page.contains("Order &lt;export&gt;") && !page.contains("<script>"),
        "{page}"
    );
}
