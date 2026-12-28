//! Native probes for effects the CLI recorder cannot observe directly.
mod port_home;

use careerbrew_day::inbox::{agent_task_item, offer};
use careerbrew_vault::canon::Canon;
use port_home::Home;
#[cfg(target_os = "linux")]
use port_home::{assert_reads, watch_reads};
use serde_json::{json, Value};
use std::fs;

const NOW: &str = "2026-10-20T09:00:00+00:00";
const QUESTIONS: &str = "day/work-2026-10-20.json";

fn question(home: &Home, recheck: &str) {
    home.write(
        QUESTIONS,
        &json!({"day":"2026-10-20","rows":[],"handled":{},"questions":[{
            "id":"q-synthetic","step":"/careerbrew","text":"Synthetic confidential question",
            "options":[],"pick":"","createdAt":"2026-10-20T08:00:00+00:00","recheck":recheck,
            "source":"agent","closed":"","closedAt":""
        }]})
        .to_string(),
    );
    let state = home.base.join(".local/state");
    careerbrew_workday::questions::trust_in(&state, &home.data, recheck).unwrap();
}

#[test]
fn legacy_question_probes_receive_literal_arguments_and_close_only_on_one() {
    for (exit, bucket) in [(0, "ask"), (1, "dropped")] {
        let home = Home::new(&[("settings.yaml", "timezone: Etc/UTC\n")]);
        let probe = home.base.join("probe");
        let called = home.base.join("called");
        fs::write(&probe, format!(
            "[ \"$#\" = 4 ] && [ \"$2\" = 'two words' ] && [ \"$3\" = '>' ] && [ \"$4\" = not-a-shell ] || exit 7\nprintf called >> \"$1\"\nprintf 'synthetic probe stdout'\nprintf 'synthetic probe stderr' >&2\nexit {exit}\n"
        )).unwrap();
        question(
            &home,
            &format!(
                "/bin/sh '{}' '{}' 'two words' > not-a-shell",
                probe.display(),
                called.display()
            ),
        );
        fs::remove_file(home.data.join(".plaintext")).unwrap();
        let key = careerbrew_vault::synthetic::key_for_data(
            &home.data,
            &home.base.join("backup.key"),
            true,
        )
        .unwrap();
        let original = home.read(QUESTIONS);
        let path = home.data.join(QUESTIONS);
        let before = careerbrew_vault::seal(&key, original.as_bytes()).unwrap();
        fs::write(&path, &before).unwrap();
        let (code, output, err) = home.run(NOW, &["day", "question", "recheck", "--json"]);
        assert_eq!(code, 0, "{output}{err}");
        assert!(err.is_empty(), "{err}");
        assert!(
            !output.contains("Synthetic confidential question"),
            "{output}"
        );
        assert!(!output.contains("not-a-shell"), "{output}");
        assert!(!output.contains("synthetic probe stdout"), "{output}");
        let answer: Value = serde_json::from_str(&output).unwrap();
        assert_eq!(answer["checked"], 1);
        let after = fs::read(&path).unwrap();
        assert!(after.starts_with(careerbrew_vault::MAGIC));
        let stored = careerbrew_vault::open(Some(&key), &after).unwrap();
        let stored: Value = serde_json::from_slice(&stored).unwrap();
        let original: Value = serde_json::from_str(&original).unwrap();
        assert_eq!(stored["questions"][0]["id"], original["questions"][0]["id"]);
        assert_eq!(
            stored["questions"][0]["recheck"],
            original["questions"][0]["recheck"]
        );
        assert_eq!(fs::read_to_string(&called).unwrap(), "called");
        assert_eq!(answer[bucket][0]["id"], "q-synthetic");
        if exit == 0 {
            assert_eq!(answer[bucket][0]["state"], "open");
            assert_eq!(answer[bucket][0]["recheck"], "command");
            assert_eq!(after, before);
            assert_eq!(stored["questions"][0]["closed"], "");
            assert_eq!(stored["questions"][0]["closedAt"], "");
        } else {
            assert_eq!(answer[bucket][0]["why"], "recheck: closed (exit 1)");
            assert_eq!(stored["questions"][0]["closed"], "recheck: closed (exit 1)");
            assert_eq!(stored["questions"][0]["closedAt"], NOW);
        }
    }
}

#[test]
fn a_review_reply_cannot_close_a_question_changed_while_it_waited() {
    use careerbrew_workday::questions::{open_records, recheck_records, ReviewRechecks};
    use std::path::Path;

    let home = Home::new(&[("settings.yaml", "timezone: Etc/UTC\n")]);
    drop(home.front(NOW));
    let original = "https://github.com/example/sample/pull/41";
    let replacement = "https://github.com/example/sample/pull/42";
    question(&home, &format!("careerbrew:review-pr {original}"));
    let day = careerbrew_workday::day("2026-10-20").unwrap();
    let rows = open_records(&home.data, day).unwrap();
    let edited = home.read(QUESTIONS).replace(original, replacement);
    let reply = ReviewRechecks::new(|root: &Path, url: &str, _: Option<f64>| {
        assert_eq!(url, original);
        fs::write(root.join(QUESTIONS), &edited).unwrap();
        Ok(("closed".into(), "review recheck: PR is closed".into()))
    });
    let answer = recheck_records(&home.data, day, &reply, rows).unwrap();
    assert_eq!(answer["dropped"], json!([]));
    assert_eq!(answer["ask"][0]["id"], "q-synthetic");
    assert_eq!(answer["ask"][0]["state"], "unknown");
    assert_eq!(answer["ask"][0]["why"], "review recheck: question changed");
    assert_eq!(home.read(QUESTIONS), edited);
}

#[test]
fn a_task_offer_keeps_its_identity_and_does_not_reopen_a_decision() {
    let (id, item) = agent_task_item("t160", "Synthetic first title", "First reason", &[]).unwrap();
    let (first, status) = offer(&[], &item, &id, NOW.into()).unwrap();
    assert_eq!(status, "new");
    let (same, item) =
        agent_task_item("t160", "Synthetic revised title", "New reason", &[]).unwrap();
    assert_eq!(same, id);
    let later = "2026-10-21T09:00:00+00:00";
    let (revised, status) = offer(&first, &item, &id, later.into()).unwrap();
    assert_eq!(status, "updated");
    let Canon::Map(row) = &revised[0] else {
        panic!("expected an inbox row");
    };
    let field = |name: &str| {
        row.iter()
            .find(|(key, _)| key == &Canon::Str(name.into()))
            .unwrap()
            .1
            .clone()
    };
    assert_eq!(field("created_at"), Canon::Str(NOW.into()));
    assert_eq!(field("id"), Canon::Str(id.clone()));
    let wire = careerbrew_day::inbox::inbox_json(&revised).unwrap();
    let saved: Value = serde_json::from_str(&wire).unwrap();
    let data = &saved["items"][0]["data"];
    assert_eq!(data["title"], "Synthetic revised title");
    assert_eq!(data["why"], "New reason");
    assert_eq!(data["task"], "t160");
    for decision in ["accepted", "dismissed"] {
        let mut decided = row.clone();
        decided
            .iter_mut()
            .find(|(key, _)| key == &Canon::Str("status".into()))
            .unwrap()
            .1 = Canon::Str(decision.into());
        let decided = [Canon::Map(decided)];
        let (offered, status) = offer(&decided, &item, &id, later.into()).unwrap();
        assert_eq!(status, "decided");
        assert_eq!(offered, decided);
    }
}

fn billing_source(home: &Home) -> Value {
    let records = careerbrew_setup::value::yaml_read(&home.read("work/projects.yaml")).unwrap();
    let mut sources = records["projects"]["billing"]["sources"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["kind"] != "memory");
    let source = sources.next().expect("one saved item");
    assert!(sources.next().is_none(), "{records}");
    source.clone()
}

#[test]
fn an_absent_document_alias_can_read_or_stamp_only_its_saved_document() {
    let home = Home::new(&[("settings.yaml", "timezone: Etc/UTC\n")]);
    let documents = home.base.join("documents");
    fs::create_dir(&documents).unwrap();
    let actual = documents.join("notes.md");
    fs::write(&actual, "# Synthetic fixture\n").unwrap();
    let link = home.base.join("shortcut");
    std::os::unix::fs::symlink(&documents, &link).unwrap();
    let alias = link.join("notes.md");
    let alias = alias.to_str().unwrap();
    home.ok(
        NOW,
        &[
            "work",
            "project",
            "add",
            "billing",
            "--memory",
            home.data.join("work/notes.md").to_str().unwrap(),
        ],
    );
    home.ok(NOW, &["work", "project", "source", "billing", "doc", alias]);
    let saved = home.data.join("work/projects.yaml");
    let snapshot = || {
        (
            fs::read(&saved).unwrap(),
            fs::metadata(&saved).unwrap().modified().unwrap(),
        )
    };
    assert_eq!(billing_source(&home)["ref"], actual.to_str().unwrap());
    fs::remove_file(&actual).unwrap();
    inbox_plugin(&home, false);
    let before = snapshot();
    let out = guarded_since(&home, alias, &actual);
    let lines: Vec<_> = out.lines().collect();
    let [_, row, summary] = lines.as_slice() else {
        panic!("{out}")
    };
    assert_eq!(
        *row,
        format!(
            "  {:<10} {:<8} {}  never checked",
            "never read",
            "doc",
            actual.display()
        )
    );
    assert!(summary.starts_with("read these 1 of 1 "), "{out}");
    assert_eq!(snapshot(), before);
    let unrelated = link.join("unrelated.md");
    let (code, out, err) = home.run(
        NOW,
        &[
            "work",
            "project",
            "check",
            "billing",
            unrelated.to_str().unwrap(),
            "--status",
            "Must not stamp",
        ],
    );
    assert_eq!(code, 2, "{out}{err}");
    assert!(out.contains("has no source"), "{out}");
    assert_eq!(snapshot(), before);
    home.ok(NOW, &["work", "project", "reference", "billing", alias]);
    let tagged = billing_source(&home);
    assert_eq!(tagged["reference"], true);
    assert_eq!(tagged.get("checked_at"), Some(&Value::Null));
    assert_eq!(tagged["status"], "");
    assert_eq!(tagged["ref"], actual.to_str().unwrap());
    home.ok(
        NOW,
        &[
            "work", "project", "check", "billing", alias, "--status", "Reviewed",
        ],
    );
    let checked = billing_source(&home);
    assert_eq!(checked["ref"], actual.to_str().unwrap());
    assert_eq!(checked["kind"], "doc");
    assert_eq!(checked["status"], "Reviewed");
    assert!(checked["checked_at"]
        .as_str()
        .is_some_and(|v| !v.is_empty()));
}

#[test]
fn a_source_alias_shared_by_two_kinds_cannot_stamp_either() {
    let home = Home::new(&[("settings.yaml", "timezone: Etc/UTC\n")]);
    let actual = home.base.join("notes.md");
    fs::write(&actual, "# Synthetic notes\n").unwrap();
    let file = actual.to_str().unwrap();
    home.ok(
        NOW,
        &["work", "project", "add", "billing", "--memory", file],
    );
    home.ok(NOW, &["work", "project", "source", "billing", "doc", file]);
    let before = home.read("work/projects.yaml");
    let (code, out, err) = home.run(
        NOW,
        &["work", "project", "check", "billing", &format!(" {file} ")],
    );
    assert_eq!(code, 2, "{out}{err}");
    assert!(out.contains("multiple source kinds"), "{out}");
    assert_eq!(home.read("work/projects.yaml"), before);
}

#[test]
fn a_fragment_reference_only_matches_the_saved_fragment() {
    let home = Home::new(&[("settings.yaml", "timezone: Etc/UTC\n")]);
    let first = "https://github.com/acme/billing/pull/41#discussion_r1";
    let second = "https://github.com/acme/billing/pull/41#discussion_r2";
    let item = first.split_once('#').unwrap().0;
    home.ok(NOW, &["work", "project", "add", "billing"]);
    home.ok(NOW, &["work", "project", "source", "billing", "url", item]);
    home.ok(NOW, &["work", "project", "reference", "billing", item]);
    let saved = home.read("work/projects.yaml").replace(item, first);
    home.write("work/projects.yaml", &saved);
    let (code, out, err) = home.run(
        NOW,
        &["work", "project", "reference", "billing", second, "--off"],
    );
    assert_eq!(code, 2, "{out}{err}");
    assert!(out.contains("has no source"), "{out}");
    assert_eq!(home.read("work/projects.yaml"), saved);
}

#[test]

fn the_exact_saved_fragment_can_be_unmarked_without_changing_the_url() {
    let home = Home::new(&[("settings.yaml", "timezone: Etc/UTC\n")]);
    let item = "https://github.com/example/billing/pull/41";
    let saved_ref = format!("{item}#discussion_r1");
    home.ok(NOW, &["work", "project", "add", "billing"]);
    home.ok(NOW, &["work", "project", "source", "billing", "url", item]);
    home.ok(NOW, &["work", "project", "reference", "billing", item]);
    let path = "work/projects.yaml";
    let prior = home.read(path).replace(item, &saved_ref);
    home.write(path, &prior);
    let before: Value = careerbrew_setup::value::yaml_read(&prior).unwrap();
    let before = &before["projects"]["billing"]["sources"][0];
    assert_eq!(before["ref"], saved_ref);
    assert_eq!(before["reference"], true);
    home.ok(
        NOW,
        &[
            "work",
            "project",
            "reference",
            "billing",
            &saved_ref,
            "--off",
        ],
    );
    let saved: Value = careerbrew_setup::value::yaml_read(&home.read(path)).unwrap();
    let sources = saved["projects"]["billing"]["sources"].as_array().unwrap();
    assert_eq!(sources.len(), 1, "{saved}");
    assert_eq!(sources[0]["ref"], saved_ref);
    assert_eq!(sources[0]["reference"], false);
}

#[test]
fn absorption_with_reading_off_saves_exactly_one_item_source() {
    let home = Home::new(&[("settings.yaml", "timezone: Etc/UTC\n")]);
    let item = "https://github.com/example/billing/pull/41";
    home.ok(NOW, &["work", "project", "add", "billing"]);
    for _ in 0..2 {
        let (code, out, err) = home.run_with(
            NOW,
            &[("CAREERBREW_NATIVE_STDOUT_TTY", "0")],
            &["work", "project", "absorb", "billing", item],
        );
        assert_eq!(code, 0, "{out}{err}");
    }
    let saved: Value =
        careerbrew_setup::value::yaml_read(&home.read("work/projects.yaml")).unwrap();
    let sources = saved["projects"]["billing"]["sources"].as_array().unwrap();
    assert_eq!(sources.len(), 1, "{saved}");
    assert_eq!(sources[0]["kind"], "url");
    assert_eq!(sources[0]["ref"], item);
}

#[test]
fn absorption_reads_only_the_requested_pull_request_or_issue() {
    for (link, path, id, merged, description) in [
        (
            "pull/41",
            "pulls_41",
            41,
            json!("2026-10-19T08:00:00Z"),
            "PR #41 merged",
        ),
        (
            "issues/42",
            "issues_42",
            42,
            Value::Null,
            "issue #42 closed",
        ),
    ] {
        let home = Home::new(&[
            ("settings.yaml", "timezone: Etc/UTC\n"),
            (
                "work/connectors.yaml",
                "connectors: [{kind: github, token: 'env:CB_SYNTH_ITEM'}]\n",
            ),
        ]);
        let replies = home.base.join("replies");
        fs::create_dir_all(replies.join("api.github.com")).unwrap();
        let reply = replies.join(format!("api.github.com/repos_acme_billing_{path}.json"));
        fs::write(
            &reply,
            json!({"number":id,"title":"Synthetic billing ledger","state":"closed",
                "merged_at":merged, "updated_at":"2026-10-19T08:00:00Z"})
            .to_string(),
        )
        .unwrap();
        home.ok(
            NOW,
            &[
                "work",
                "project",
                "add",
                "billing",
                "--memory",
                "work/notes.md",
            ],
        );
        let url = format!("https://github.com/acme/billing/{link}");
        let fixture = ("CAREERBREW_HTTP_FIXTURES", replies.to_str().unwrap());
        let token = ("CB_SYNTH_ITEM", "synthetic");
        #[cfg(target_os = "linux")]
        let watch = watch_reads(&reply);
        let (code, out, err) = home.run_with(
            NOW,
            &[("CAREERBREW_NATIVE_STDOUT_TTY", "1"), fixture, token],
            &["work", "project", "absorb", "billing", &url],
        );
        assert_eq!(code, 0, "{out}{err}");
        #[cfg(target_os = "linux")]
        assert_reads(watch, 1);
        let notes = home.read("work/notes.md");
        assert!(
            notes.contains("Synthetic billing ledger") && notes.contains(description),
            "{notes}"
        );
        let source = billing_source(&home);
        assert_eq!(source["kind"], "url");
        assert_eq!(source["ref"], url);

        // Record every requested URL, including ones with no fixture file.
        use careerbrew_voice::http::{Fixture, Reply};
        let proxy = Fixture::start(vec![Reply::Json(200, fs::read(&reply).unwrap())]).unwrap();
        let api = "http://github.example.com";
        let other=Home::new(&[
            ("settings.yaml","timezone: Etc/UTC\n"),
            ("work/connectors.yaml","connectors: [{kind: github, token: 'env:CB_SYNTH_ITEM', api: 'http://github.example.com'}]\n")
        ]);
        other.ok(
            NOW,
            &[
                "work",
                "project",
                "add",
                "billing",
                "--memory",
                "work/notes.md",
            ],
        );
        let item = format!("https://github.example.com/acme/billing/{link}");
        let (code, out, err) = other.run_with(
            NOW,
            &[
                ("CAREERBREW_NATIVE_STDOUT_TTY", "1"),
                ("http_proxy", &proxy.url()),
                token,
            ],
            &["work", "project", "absorb", "billing", &item],
        );
        assert_eq!(code, 0, "{out}{err}");
        let requests = proxy.seen();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].method, "GET");
        assert_eq!(
            requests[0].path,
            format!("{api}/repos/acme/billing/{}", path.replace('_', "/"))
        );
        assert_eq!(billing_source(&other)["ref"], item);
        assert!(other.read("work/notes.md").contains(description));
    }
}

#[test]
fn absorption_with_reading_off_saves_only_the_item_and_skips_the_connector() {
    let home = Home::new(&[
        ("settings.yaml", "timezone: Etc/UTC\n"),
        (
            "work/connectors.yaml",
            "connectors: [{kind: github, token: 'env:CB_SYNTH_ITEM'}]\n",
        ),
    ]);
    let replies = home.base.join("replies");
    fs::create_dir_all(replies.join("api.github.com")).unwrap();
    let path = replies.join("api.github.com/repos_acme_billing_pulls_41.json");
    fs::write(
        &path,
        r#"{"number":41,"title":"Synthetic protected title","state":"open"}"#,
    )
    .unwrap();
    home.ok(NOW, &["work", "project", "add", "billing"]);
    let url = "https://github.com/acme/billing/pull/41";
    #[cfg(target_os = "linux")]
    let watch = watch_reads(&path);
    let (code, out, err) = home.run_with(
        NOW,
        &[
            ("CAREERBREW_NATIVE_STDOUT_TTY", "0"),
            ("CAREERBREW_HTTP_FIXTURES", replies.to_str().unwrap()),
            ("CB_SYNTH_ITEM", "synthetic"),
        ],
        &["work", "project", "absorb", "billing", url],
    );
    assert_eq!(code, 0, "{out}{err}");
    #[cfg(target_os = "linux")]
    assert_reads(watch, 0);
    let source = billing_source(&home);
    assert_eq!(source["kind"], "url");
    assert_eq!(source["ref"], url);
    assert!(!source.to_string().contains("Synthetic protected title"));
}

#[test]
fn syncing_notes_matches_only_the_exact_item_number() {
    for host in ["github.com", "GitHub.com"] {
        let reference = format!("https://{host}/acme/billing/pull/41");
        let evidence = [
            ("0", "Wrong numbered item"),
            ("#discussion", "Exact numbered item"),
        ]
        .into_iter()
        .map(|(suffix, title)| {
            json!({"id":format!("pr:41{suffix}"),"title":title,
                    "at":"2026-10-19T09:00:00Z","url":format!("{reference}{suffix}")})
            .to_string()
        })
        .collect::<Vec<_>>()
        .join("\n");
        let home = Home::new(&[
            ("settings.yaml", "timezone: Etc/UTC\n"),
            ("work/evidence.jsonl", &format!("{evidence}\n")),
            ("work/notes.md", "# Synthetic notes\n"),
        ]);
        home.ok(
            NOW,
            &[
                "work",
                "project",
                "add",
                "billing",
                "--memory",
                "work/notes.md",
            ],
        );
        home.ok(
            NOW,
            &["work", "project", "source", "billing", "url", &reference],
        );
        let (code, out, err) = home.run_with(
            NOW,
            &[("CAREERBREW_NATIVE_STDOUT_TTY", "1")],
            &["work", "project", "sync"],
        );
        assert_eq!(code, 0, "{out}{err}");
        assert!(
            out.contains("memory out: 1 new note(s) in 1 project(s)"),
            "{out}"
        );
        let notes = home.read("work/notes.md");
        assert_eq!(notes.matches("Exact numbered item").count(), 1, "{notes}");
        assert!(!notes.contains("Wrong numbered item"), "{notes}");
    }
}

/// A made-up home with these tasks and no business grant.
fn inbox_home(tasks: &[Value]) -> Home {
    let settings = ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n");
    let tasks = json!({ "tasks": tasks }).to_string();
    Home::new(&[settings, ("work/tasks.yaml", &tasks)])
}

fn proposal(id: &str, n: usize, why: &str) -> Value {
    json!({"id": id, "title": format!("SYN-TITLE-{n}"), "why": why, "source": "agent",
        "status": "proposed", "due": "2026-11-03",
        "links": [{"label": format!("SYN-LINK-{n}"), "url": format!("https://example.com/syn/{n}")}]})
}

fn inbox_plugin(home: &Home, allow: bool) {
    let dir = home.base.join("syn-inbox");
    fs::create_dir_all(&dir).unwrap();
    let manifest = format!(
        "name: syn-inbox\nversion: 1.0.0\nrequires: '>=0.1.0'\ndescription: Synthetic.\npolicy:\n  agent_may_read_business: {allow}\n"
    );
    fs::write(dir.join("careerbrew-plugin.yaml"), manifest).unwrap();
    home.ok(NOW, &["plugin", "add", dir.to_str().unwrap()]);
}

/// The first word of `out` that starts with `prefix`.
fn id_in(out: &str, prefix: &str) -> String {
    let found = out.split_whitespace().find(|word| word.starts_with(prefix));
    found.unwrap_or_else(|| panic!("{out}")).to_owned()
}

#[test]
fn the_owner_adds_an_open_task_with_no_inbox_row() {
    let home = inbox_home(&[]);
    let marker = home.base.join(".data.careerbrew-test-owner");
    fs::write(marker, "").unwrap();
    let env = [("CAREERBREW_TEST_OWNER", "1")];
    let args = ["work", "task", "SYN-TITLE", "--source", "user"];
    let (code, out, err) = home.run_with(NOW, &env, &args);
    assert_eq!((code, out.trim()), (0, "added t001"), "{err}");
    let tasks: Value = careerbrew_setup::value::yaml_read(&home.read("work/tasks.yaml")).unwrap();
    assert_eq!(tasks["tasks"][0]["status"], "open");
    assert_eq!(tasks["tasks"][0]["source"], "user");
    assert!(!home.data.join("day/inbox.json").exists());
}

#[test]
fn a_decision_moves_the_task_and_is_not_asked_again() {
    for (action, status, task_status) in [
        ("accept", "accepted", "open"),
        ("dismiss", "dismissed", "dismissed"),
    ] {
        let home = inbox_home(&[]);
        let add = [
            "work",
            "task",
            "SYN-TITLE",
            "--source",
            "agent",
            "--why",
            "SYN-WHY",
            "--due",
            "2026-11-03",
        ];
        let receipt = home.ok(NOW, &add);
        assert!(!receipt.contains("SYN-TITLE") && !receipt.contains("SYN-WHY"));
        let tasks = || -> Value {
            careerbrew_setup::value::yaml_read(&home.read("work/tasks.yaml")).unwrap()
        };
        let before = tasks();
        let task = &before["tasks"][0];
        assert_eq!(task["id"], "t001");
        assert_eq!(task["status"], "proposed");
        assert_eq!(task["due"], "2026-11-03");
        assert_eq!(task["added_at"], NOW);
        let pending: Value = serde_json::from_str(&home.read("day/inbox.json")).unwrap();
        let proposal = pending["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["kind"] == "agent-task")
            .unwrap();
        let id = proposal["id"].as_str().unwrap().to_owned();
        assert!(receipt.contains(&format!("careerbrew day accept {id}")));
        assert_eq!(proposal["data"]["task"], task["id"]);
        assert_eq!(id_in(&home.ok(NOW, &["day", "inbox"]), "agent-task-"), id);
        assert_eq!(tasks(), before);
        home.ok(NOW, &["day", action, &id]);
        let again = home.ok(NOW, &["day", "inbox"]);
        assert!(!again.contains(&id), "{again}");
        assert_eq!(tasks()["tasks"][0]["status"], task_status);
        let inbox: Value = serde_json::from_str(&home.read("day/inbox.json")).unwrap();
        let rows = inbox["items"].as_array().unwrap();
        let row = rows.iter().find(|row| row["id"] == id.as_str()).unwrap();
        assert_eq!(row["status"], status);
        assert_eq!(row["decided_at"], NOW);
    }
}

#[test]
fn legacy_task_ids_are_listed_and_stay_hidden() {
    let invalid = [
        "t160x",
        "prefix-t160",
        "t\u{ff11}\u{ff16}\u{ff10}",
        "t160\nSYN-REF-CANARY",
        "SYN-REF-CANARY",
        "",
    ];
    let tasks: Vec<Value> = std::iter::once("t160")
        .chain(invalid)
        .enumerate()
        .map(|(n, id)| proposal(id, n, &format!("SYN-WHY-{n}")))
        .collect();
    let home = inbox_home(&tasks);
    let out = home.ok(NOW, &["day", "inbox"]);
    assert_eq!(out.matches("proposal agent-task-").count(), 7, "{out}");
    for hidden in [
        "SYN-TITLE",
        "SYN-WHY",
        "SYN-LINK",
        "example.com/syn",
        "SYN-REF",
    ] {
        assert!(!out.contains(hidden), "{out}");
    }
    for id in invalid.iter().filter(|id| !id.is_empty()) {
        assert!(!out.contains(id), "{out}");
    }
    let saved: Value = serde_json::from_str(&home.read("day/inbox.json")).unwrap();
    let rows = saved["items"].as_array().unwrap();
    let mut ids = std::collections::BTreeSet::new();
    for task in &tasks {
        let row = rows
            .iter()
            .find(|row| row["kind"] == "agent-task" && row["data"]["task"] == task["id"])
            .expect("each task has a saved proposal");
        let id = row["id"].as_str().unwrap();
        assert!(ids.insert(id), "duplicate proposal {id}");
        let mut lines = out
            .lines()
            .filter(|line| line.split_whitespace().nth(1) == Some(id));
        let line = lines
            .next()
            .unwrap_or_else(|| panic!("missing proposal {id}"));
        assert!(lines.next().is_none(), "repeated proposal {id}");
        let shown = line
            .split_whitespace()
            .skip(2)
            .take_while(|word| !word.starts_with('('))
            .collect::<Vec<_>>();
        if task["id"] == "t160" {
            assert_eq!(shown, ["agent-task", "t160"], "{id}");
        } else {
            assert_eq!(shown, ["agent-task"], "{id}");
        }
    }
}

#[test]
fn a_business_grant_shows_the_whole_group_and_its_removal_hides_it() {
    let tasks: Vec<Value> = (1..=3)
        .map(|n| proposal(&format!("t{n:03}"), n, "SYN-WHY"))
        .collect();
    let home = inbox_home(&tasks);
    inbox_plugin(&home, true);
    let group = id_in(&home.ok(NOW, &["day", "inbox"]), "grp-");
    let out = home.ok(NOW, &["day", "inbox", "--group", &group]);
    for n in 1..=3 {
        assert!(out.contains(&format!("SYN-TITLE-{n}")), "{out}");
    }
    for text in [
        "why: an agent added it: SYN-WHY",
        "from: an agent",
        "accept: Moves the task from proposed to open, so it shows in Week and the planner can schedule it.",
        "dismiss: Sets the task to dismissed; it is never planned.",
    ] {
        assert_eq!(out.matches(text).count(), 3, "{text}\n{out}");
    }
    home.ok(NOW, &["plugin", "remove", "syn-inbox"]);
    let out = home.ok(NOW, &["day", "inbox", "--group", &group]);
    assert!(
        !out.contains("SYN-TITLE") && !out.contains("SYN-WHY"),
        "{out}"
    );
}

#[test]
fn groups_hold_only_alike_items_and_the_list_stops_at_one_hundred() {
    let mut tasks: Vec<Value> = (1..=3)
        .map(|n| proposal(&format!("t{n:03}"), n, "SYN-WHY"))
        .collect();
    tasks.push(proposal("t004", 4, "SYN-WHY-OTHER"));
    let out = inbox_home(&tasks).ok(NOW, &["day", "inbox"]);
    assert!(out.contains("(3 alike:"), "{out}");
    assert_eq!(out.matches("proposal agent-task-").count(), 1, "{out}");

    let home = inbox_home(&[]);
    inbox_plugin(&home, false);
    let mut ids = Vec::new();
    for n in 0..3 {
        let (what, saved) = (format!("SYN-PLUGIN-{n}"), format!("ref-{n}"));
        let out = home.ok(
            NOW,
            &[
                "day",
                "suggest",
                "--plugin",
                "syn-inbox",
                "--what",
                &what,
                "--why",
                "SYN-WHY",
                "--accept",
                "Record this synthetic decision",
                "--ref",
                &saved,
            ],
        );
        ids.push(id_in(&out, "plugin-"));
    }
    let group = id_in(&home.ok(NOW, &["day", "inbox"]), "grp-");
    let out = home.ok(NOW, &["day", "inbox", "--group", &group]);
    for id in &ids {
        assert_eq!(out.matches(id.as_str()).count(), 1, "{out}");
    }

    let tasks: Vec<Value> = (1..=101)
        .map(|n| proposal(&format!("t{n:03}"), n, &format!("SYN-WHY-{n}")))
        .collect();
    let home = inbox_home(&tasks);
    let out = home.ok(NOW, &["day", "inbox"]);
    assert_eq!(out.matches("proposal agent-task-").count(), 100, "{out}");
    let inbox: Value = serde_json::from_str(&home.read("day/inbox.json")).unwrap();
    let rows: Vec<_> = inbox["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["kind"] == "agent-task")
        .collect();
    assert_eq!(rows.len(), 101);
    for row in rows {
        let task = row["data"]["task"].as_str().unwrap();
        let id = row["id"].as_str().unwrap();
        let lines: Vec<_> = out.lines().filter(|line| line.contains(id)).collect();
        if task == "t101" {
            assert!(lines.is_empty());
        } else {
            assert_eq!(lines.len(), 1, "{id}");
            assert!(lines[0].split_whitespace().any(|word| word == task), "{id}");
        }
    }
    assert!(out.contains(" t100 ") && !out.contains(" t101 "), "{out}");
    assert!(out.contains("more of"), "{out}");
}

#[test]
fn a_document_reached_by_a_folder_link_is_checked_as_the_saved_file() {
    let home = Home::new(&[("settings.yaml", "timezone: Etc/UTC\n")]);
    let documents = home.base.join("documents");
    fs::create_dir(&documents).unwrap();
    let actual = documents.join("kickoff.md");
    fs::write(&actual, "# Synthetic kickoff\n").unwrap();
    let link = home.base.join("shortcut");
    std::os::unix::fs::symlink(&documents, &link).unwrap();
    let alias = link.join("kickoff.md");
    let alias = alias.to_str().unwrap();
    home.ok(NOW, &["work", "project", "add", "billing"]);
    home.ok(NOW, &["work", "project", "source", "billing", "doc", alias]);
    let added = home.read("work/projects.yaml");
    assert!(added.contains(actual.to_str().unwrap()) && !added.contains(alias));

    let since = home.ok(
        NOW,
        &["work", "project", "check", "billing", alias, "--since"],
    );
    assert!(since.contains("never checked"), "{since}");
    assert!(since.contains(actual.to_str().unwrap()), "{since}");
    assert!(since.contains("of 1 "), "{since}");
    assert_eq!(home.read("work/projects.yaml"), added);
    home.ok(NOW, &["work", "project", "reference", "billing", alias]);
    assert_eq!(billing_source(&home)["reference"], true);
    home.ok(
        NOW,
        &[
            "work", "project", "check", "billing", alias, "--status", "Reviewed",
        ],
    );
    let checked = billing_source(&home);
    assert_eq!(checked["ref"], actual.to_str().unwrap());
    assert_eq!(checked["kind"], "doc");
    assert_eq!(checked["status"], "Reviewed");
    assert!(checked["checked_at"]
        .as_str()
        .is_some_and(|v| !v.is_empty()));
}

#[test]
fn an_item_is_never_read_with_the_connector_of_another_host() {
    let home = Home::new(&[
        ("settings.yaml", "timezone: Etc/UTC\n"),
        (
            "work/connectors.yaml",
            "connectors: [{kind: github, token: 'env:CB_SYNTH_ITEM', api: 'https://github.other.example.com'}]\n",
        ),
    ]);
    // The other host would answer. So a read with it would show the title.
    let replies = home.base.join("replies");
    fs::create_dir_all(replies.join("github.other.example.com")).unwrap();
    fs::write(
        replies.join("github.other.example.com/repos_acme_billing_pulls_41.json"),
        json!({"number":41,"title":"Synthetic other ledger","state":"open",
            "updated_at":"2026-10-19T08:00:00Z"})
        .to_string(),
    )
    .unwrap();
    home.ok(
        NOW,
        &[
            "work",
            "project",
            "add",
            "billing",
            "--memory",
            "work/notes.md",
        ],
    );
    #[cfg(target_os = "linux")]
    let watch =
        watch_reads(&replies.join("github.other.example.com/repos_acme_billing_pulls_41.json"));
    let (code, out, err) = home.run_with(
        NOW,
        &[
            ("CAREERBREW_NATIVE_STDOUT_TTY", "1"),
            ("CAREERBREW_HTTP_FIXTURES", replies.to_str().unwrap()),
            ("CB_SYNTH_ITEM", "synthetic"),
        ],
        &[
            "work",
            "project",
            "absorb",
            "billing",
            "https://github.example.com/acme/billing/pull/41",
        ],
    );
    let records = home.read("work/projects.yaml");
    let notes = fs::read_to_string(home.data.join("work/notes.md")).unwrap_or_default();
    let all = format!("{out}{err}{records}{notes}");
    assert_ne!(code, 64, "{all}");
    assert!(
        all.contains("does not match this item host"),
        "{code}: {all}"
    );
    assert!(!all.contains("Synthetic other ledger"), "{all}");
    #[cfg(target_os = "linux")]
    assert_reads(watch, 0);
}

fn guarded_since(home: &Home, alias: &str, actual: &std::path::Path) -> String {
    use std::process::{Command, Stdio};
    use wait_timeout::ChildExt;

    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let proxy = format!("http://{}", listener.local_addr().unwrap());
    let api = format!("https://{}", listener.local_addr().unwrap());
    home.write(
        "work/connectors.yaml",
        &json!({"connectors":[
            {"kind":"github","api":api,"user":"me","token":"env:CB_T"},
            {"kind":"jira","base_url":api,"email":"me@example.com","token":"env:CB_T"},
            {"kind":"gdocs","api":api,"token":"env:CB_T"},
            {"kind":"slack","api":api,"token":"env:CB_T"}
        ]})
        .to_string(),
    );
    let since = || {
        // The proxy also catches requests to fixed service URLs.
        let mut child = home
            .command(
                NOW,
                &[
                    ("CB_T", "synthetic"),
                    ("http_proxy", &proxy),
                    ("https_proxy", &proxy),
                ],
                &["work", "project", "check", "billing", alias, "--since"],
            )
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        if child
            .wait_timeout(std::time::Duration::from_secs(10))
            .unwrap()
            .is_none()
        {
            let _ = child.kill();
            let _ = child.wait();
            panic!("--since blocked on a business file or connector");
        }
        let out = child.wait_with_output().unwrap();
        assert_eq!(
            listener.accept().unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
        assert!(out.status.success(), "{out:?}");
        String::from_utf8(out.stdout).unwrap()
    };
    // With no writer, opening either FIFO for reading blocks even if errors are ignored.
    let fifo = |path: &std::path::Path| {
        assert!(Command::new("mkfifo").arg(path).status().unwrap().success());
    };
    let memory = home.data.join("work/notes.md");
    fifo(&memory);
    // Also detect nonblocking opens on the Linux runner.
    #[cfg(target_os = "linux")]
    let memory_watch = watch_reads(&memory);
    assert!(!actual.exists());
    let missing = since();
    fifo(actual);
    #[cfg(target_os = "linux")]
    let document_watch = watch_reads(actual);
    assert_eq!(since(), missing);
    #[cfg(target_os = "linux")]
    {
        assert_reads(memory_watch, 0);
        assert_reads(document_watch, 0);
    }
    fs::remove_file(actual).unwrap();
    fs::remove_file(memory).unwrap();
    missing
}
