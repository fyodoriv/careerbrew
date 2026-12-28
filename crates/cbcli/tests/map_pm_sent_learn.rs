//! The PM update learns from the message the owner sent (#238, #2088).
//! One test owns this binary's environment.
use careerbrew_day::{pm_learn, promises::PromiseRecorder};
use serde_json::{json, Value};
use std::{env, fs, path::Path, path::PathBuf};

const DAY: &str = "2026-10-21";
const PM: &str = "team-updates";
const AT: &str = "2026-10-21T17:30:00Z";
const DRAFT: &str = "billing: export (1 PR); next: retries.\n\
                     ledger: close the books (1 ticket).\n\
                     tooling: ci gate fix (1 PR).";
const SENT: &str = "billing: export (1 PR); next: retries.\n\
                    ledger: close the books (1 ticket).\n\
                    Led the planning meeting with design; aligned on next steps.\n\
                    Launched the export: now live for all teams.";

struct NoPromises;

impl PromiseRecorder for NoPromises {
    fn record(&self, _: &Path, _: &str, _: &str, _: &str) -> careerbrew_feed::Result<()> {
        Ok(())
    }
}

/// One Slack message: id, text, channel, time, actor.
type Row<'a> = (&'a str, &'a str, &'a str, &'a str, &'a str);

/// A new plaintext data root under `home`, made the current one.
fn root_in(home: &Path, name: &str) -> PathBuf {
    let root = home.join(name);
    fs::create_dir_all(root.join("work/feed")).unwrap();
    fs::create_dir_all(root.join("day")).unwrap();
    fs::write(root.join(".plaintext"), "").unwrap();
    fs::write(root.join("settings.yaml"), "pm_slack: '#team-updates'\n").unwrap();
    env::set_var(
        "CAREERBREW_HOME",
        careerbrew_vault::test_home::marked(&root),
    );
    root
}

fn feed(root: &Path, rows: &[Row]) {
    let (mut events, mut originals) = (String::new(), String::new());
    for (id, text, channel, at, actor) in rows {
        let event = json!({"id": id, "source": "slack", "kind": "message", "at": at,
            "actor": actor, "channel": channel, "thread": id, "title": "You wrote"});
        events += &format!("{event}\n");
        originals += &format!("{}\n", json!({"id": id, "text": text}));
    }
    fs::write(root.join("work/feed/events.jsonl"), events).unwrap();
    fs::write(root.join("work/feed/originals.jsonl"), originals).unwrap();
}

fn sent_text(root: &Path) -> Option<String> {
    pm_learn::pm_sent_text(root, DAY).unwrap()
}

fn history(root: &Path) -> Vec<Value> {
    fs::read_to_string(root.join(pm_learn::HISTORY))
        .unwrap_or_default()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

#[test]
fn the_pm_update_learns_from_the_sent_message() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().canonicalize().unwrap();
    env::set_var("HOME", &home);
    env::set_var("CAREERBREW_KEY_FILE", home.join("keys/backup.key"));
    env::set_var("CAREERBREW_EVENTS", "off");
    env::set_var("CAREERBREW_NOW", "2026-10-21T18:00:00+00:00");
    env::set_var("TZ", "Etc/UTC");
    the_owners_message_in_the_pm_channel_is_the_sent_text(&home);
    a_recorded_text_wins_and_is_learned_once(&home);
    added_lines_are_a_lesson_after_two_days(&home);
}

fn the_owners_message_in_the_pm_channel_is_the_sent_text(home: &Path) {
    let root = root_in(home, "hook");
    pm_learn::remember(&root, DAY, DRAFT, DRAFT).unwrap();
    let lunch = ("slack:C1:1.1", "lunch anyone?", PM, AT, "me");
    feed(&root, &[lunch]);
    assert_eq!(sent_text(&root), None, "not like the draft");
    // Each wrong message is the draft itself, so a filter that lets one
    // through picks it over the sent text.
    let yesterday = "2026-10-20T17:30:00Z";
    feed(
        &root,
        &[
            lunch,
            ("slack:C1:1.2", SENT, PM, AT, "me"),
            ("slack:C2:1.3", DRAFT, "random", AT, "me"),
            ("slack:C1:1.4", DRAFT, PM, AT, "other"),
            ("slack:C1:1.5", DRAFT, PM, yesterday, "me"),
        ],
    );
    assert_eq!(sent_text(&root).as_deref(), Some(SENT));
}

fn a_recorded_text_wins_and_is_learned_once(home: &Path) {
    let root = root_in(home, "recorded");
    pm_learn::remember(&root, DAY, DRAFT, DRAFT).unwrap();
    feed(&root, &[("slack:C1:1.1", DRAFT, PM, AT, "me")]);
    pm_learn::save_sent(&root, DAY, SENT, None, &NoPromises).unwrap();
    assert_eq!(sent_text(&root).as_deref(), Some(SENT));
    pm_learn::learn_sent(&root, DAY, &NoPromises).unwrap();
    let rows = history(&root);
    assert_eq!((rows.len(), &rows[0]["from"]), (1, &json!("sent")));
    assert_eq!(rows[0]["body"], SENT);
    assert!(!pm_learn::learn_sent(&root, DAY, &NoPromises).unwrap());
    let later = format!("{DRAFT}\nlater web edit");
    pm_learn::record(&root, DAY, &later, "web").unwrap();
    assert_eq!(history(&root), rows, "a web save keeps the sent text");
}

fn added_lines_are_a_lesson_after_two_days(home: &Path) {
    let unlabeled = "Led the planning meeting with design.\nLaunched the export: now live.";
    for (name, draft, sent, cut) in [
        ("labeled", DRAFT, SENT, json!(["tooling"])),
        ("unlabeled", "Nothing recorded yet.", unlabeled, json!([])),
    ] {
        let root = root_in(home, name);
        let learn = |day: &str| {
            pm_learn::remember(&root, day, draft, draft).unwrap();
            pm_learn::save_sent(&root, day, sent, None, &NoPromises).unwrap();
            pm_learn::learn_sent(&root, day, &NoPromises).unwrap();
            pm_learn::rules(&root, None).unwrap()
        };
        assert_eq!(learn("2026-10-20")["added"], json!({}), "{name}");
        let learned = learn(DAY);
        let added = json!({"announcement": 2, "meeting": 2});
        assert_eq!(learned["added"], added, "{name}");
        assert_eq!(learned["cut"], cut, "{name}");
    }
}
