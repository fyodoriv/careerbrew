//! Native probes for effects the CLI recorder cannot observe directly.
mod port_home;

use careerbrew_day::inbox::{agent_task_item, offer};
use careerbrew_vault::canon::Canon;
use port_home::Home;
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
    let (id, item) = agent_task_item("t160", "Synthetic first title", "First reason").unwrap();
    let (first, status) = offer(&[], &item, &id, NOW.into()).unwrap();
    assert_eq!(status, "new");
    let (same, item) = agent_task_item("t160", "Synthetic revised title", "New reason").unwrap();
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
    assert!(wire.contains("Synthetic revised title") && wire.contains("New reason"));
    assert!(!wire.contains("Synthetic first title"));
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
    home.ok(NOW, &["work", "project", "add", "billing"]);
    home.ok(NOW, &["work", "project", "source", "billing", "doc", alias]);
    let saved = home.data.join("work/projects.yaml");
    let snapshot = || {
        (
            fs::read(&saved).unwrap(),
            fs::metadata(&saved).unwrap().modified().unwrap(),
        )
    };
    assert!(home
        .read("work/projects.yaml")
        .contains(actual.to_str().unwrap()));
    fs::remove_file(&actual).unwrap();
    let before = snapshot();
    let out = home.ok(
        NOW,
        &["work", "project", "check", "billing", alias, "--since"],
    );
    assert!(out.contains("never checked"), "{out}");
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
    let tagged = home.read("work/projects.yaml");
    assert!(tagged.contains("reference: true") && tagged.contains("checked_at: null"));
    home.ok(
        NOW,
        &[
            "work", "project", "check", "billing", alias, "--status", "Reviewed",
        ],
    );
    let updated = home.read("work/projects.yaml");
    assert!(updated.contains("status: Reviewed") && !updated.contains("checked_at: null"));
    assert_eq!(updated.matches("kind: doc").count(), 1);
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
        fs::write(
            replies.join(format!("api.github.com/repos_acme_billing_{path}.json")),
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
        let (code, out, err) = home.run_with(
            NOW,
            &[
                ("CAREERBREW_NATIVE_STDOUT_TTY", "1"),
                ("CAREERBREW_HTTP_FIXTURES", replies.to_str().unwrap()),
                ("CB_SYNTH_ITEM", "synthetic"),
            ],
            &["work", "project", "absorb", "billing", &url],
        );
        assert_eq!(code, 0, "{out}{err}");
        let notes = home.read("work/notes.md");
        assert!(
            notes.contains("Synthetic billing ledger") && notes.contains(description),
            "{notes}"
        );
        let records = home.read("work/projects.yaml");
        assert!(
            records.contains(&url) && !records.contains("kind: repo"),
            "{records}"
        );
    }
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
        let notes = home.read("work/notes.md");
        assert!(notes.contains("Exact numbered item"), "{notes}");
        assert!(!notes.contains("Wrong numbered item"), "{notes}");
    }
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
    assert!(home.read("work/projects.yaml").contains("reference: true"));
    home.ok(
        NOW,
        &[
            "work", "project", "check", "billing", alias, "--status", "Reviewed",
        ],
    );
    let checked = home.read("work/projects.yaml");
    assert!(checked.contains("status: Reviewed") && !checked.contains("checked_at: null"));
    assert_eq!(checked.matches("kind: doc").count(), 1);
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
}
