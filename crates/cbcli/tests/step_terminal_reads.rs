//! Read-only commands on a terminal (#1420): where `may_show_business()` is
//! true the native binary prints Python's full form, and a terminal with a
//! plugin refuses. All text here is synthetic.
mod common;
#[path = "common/oracle.rs"]
#[allow(dead_code)]
mod oracle;
#[path = "common/terminal.rs"]
#[allow(dead_code)]
mod terminal;

use common::*;
use oracle::prepare_setup;
use terminal::assert_same_tty;

const NOW: &str = "2026-11-20T09:00:00";

const ZONE: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\n");
const PLAIN: (&str, &str) = (".plaintext", "");

const SESSIONS: (&str, &str) = (
    "work/sessions.json",
    r#"{"claims": [{"at": "2026-11-20T08:00:00+00:00", "resource": "slack-draft:C999/1", "session": "sess-7", "until": "2026-11-21T23:00:00+00:00"}], "sessions": [{"day": "2026-11-20", "ended": "", "id": "sess-7", "project": "synth", "started": "2026-11-20T08:00:00+00:00"}]}"#,
);
const AGENTS: (&str, &str) = (
    "work/agents/events.jsonl",
    "{\"agent\": \"bot\", \"at\": \"2026-11-19T12:00:00+00:00\", \"project\": \"synth\", \"run\": \"r-1\", \"status\": \"running\", \"title\": \"Synthetic step\", \"url\": \"https://example.com/r1\"}\n{\"agent\": \"helper\", \"at\": \"2026-11-20T08:50:00+00:00\", \"project\": \"\", \"run\": \"helper\", \"status\": \"done\", \"title\": \"Synthetic done\", \"url\": \"\"}\n",
);
const DRAFT: (&str, &str) = (
    "drafts/c283d17aeab8d626409a5aa3.txt",
    "Saved reply for the synthetic chat.\n  Second line.\n",
);
const TEAM: (&str, &str) = (
    "work/team.yaml",
    "team:\n- name: Sam Example\n  chat: U0SAM\n  login: samexample\n- name: Kim Example\n",
);
const QUESTIONS: (&str, &str) = (
    "day/work-2026-11-20.json",
    "{\"day\": \"2026-11-20\", \"handled\": {}, \"questions\": [{\"closed\": \"\", \"closedAt\": \"\", \"createdAt\": \"2026-11-20T08:10:00+00:00\", \"id\": \"q-aaaa1111\", \"options\": [\"yes\", \"no\"], \"pick\": \"no\", \"recheck\": \"\", \"source\": \"agent\", \"step\": \"inbox\", \"text\": \"synthetic ask one\"}, {\"closed\": \"\", \"closedAt\": \"\", \"createdAt\": \"2026-11-20T08:00:00+00:00\", \"id\": \"q-bbbb2222\", \"options\": [], \"pick\": \"later\", \"recheck\": \"\", \"source\": \"agent\", \"step\": \"standup\", \"text\": \"synthetic ask two\"}], \"rows\": []}",
);
const HISTORY: (&str, &str) = (
    "day/work-history.json",
    "{\"days\": {\"2026-11-19\": {\"/careerbrew\": {\"seconds\": 50, \"status\": \"done\"}, \"/zeta\": {\"seconds\": 3700, \"status\": \"failed\"}, \"/alpha\": {\"seconds\": 90, \"status\": \"done\"}}, \"2026-11-20\": {\"/careerbrew\": {\"seconds\": 41, \"status\": \"done\"}}}}",
);
/// Three skipped questions mute one signal; one dismissal lowers another.
const INBOX: (&str, &str) = (
    "day/inbox.json",
    r#"{"items": [
{"data": {}, "decided_at": "2026-11-17T11:00:00+00:00", "id": "note-1", "kind": "note", "status": "dismissed", "type": "question", "origin": "plugin:demo"},
{"data": {}, "decided_at": "2026-11-18T11:00:00+00:00", "id": "note-2", "kind": "note", "status": "dismissed", "type": "question", "origin": "plugin:demo"},
{"data": {}, "decided_at": "2026-11-19T11:00:00+00:00", "id": "note-3", "kind": "note", "status": "dismissed", "type": "question", "origin": "plugin:demo"},
{"data": {"project": "synth"}, "decided_at": "2026-11-19T11:00:00+00:00", "id": "source-1", "kind": "source", "status": "dismissed", "type": "proposal"},
{"data": {"project": "other"}, "decided_at": "2026-11-19T11:00:00+00:00", "id": "source-2", "kind": "source", "status": "accepted", "type": "proposal"}
]}"#,
);
const RESULTS: (&str, &str) = (
    "day/2026-11-20.jsonl",
    "{\"at\": \"2026-11-20T08:00:00Z\", \"kind\": \"note\", \"title\": \"Synthetic result\"}\n",
);

const READS: &[&[&str]] = &[
    &["draft", "show", "chat:a1"],
    &["draft", "show", "chat:none"],
    &["draft", "show", "a b"],
    &["work", "claim", "list"],
    &["work", "claim", "list", "--json"],
    &["work", "agent", "show"],
    &["work", "agent", "show", "--json"],
    &["work", "team", "list"],
    &["work", "team", "list", "--json"],
    &["day", "question", "list"],
    &["day", "history"],
    &["day", "history", "--json"],
    &["signals"],
    &["signals", "--json"],
    &["day", "results", "--date", "2026-11-20"],
    &["data", "show", "work/team.yaml"],
    &["data", "show", "settings.yaml"],
];

const FILES: &[(&str, &str)] = &[
    ZONE, SESSIONS, AGENTS, DRAFT, TEAM, QUESTIONS, HISTORY, INBOX, RESULTS,
];

fn home(id: &'static str, files: &'static [(&'static str, &'static str)]) -> Home {
    prepare_setup(&Setup {
        id,
        cli: &[],
        files,
    })
}

fn sealed(id: &'static str) -> Home {
    prepare_setup(&Setup {
        id,
        cli: &[&["machine", "set", "personal"], &["data", "encrypt"]],
        files: FILES,
    })
}

#[test]
fn terminal_reads_print_pythons_full_form() {
    strict(NOW);
    let full = sealed("tty-full");
    for args in READS.iter().filter(|args| !args.contains(&"history")) {
        assert_same_tty(&full, args, &format!("full {args:?}"));
    }
    // `day history` serves only a home with nothing else for the plan to read.
    let history = home("tty-history", &[PLAIN, ZONE, HISTORY]);
    for args in [&["day", "history"][..], &["day", "history", "--json"]] {
        assert_same_tty(&history, args, &format!("history {args:?}"));
    }
}

#[test]
fn terminal_reads_match_in_an_empty_home() {
    strict(NOW);
    let empty = home("tty-empty", &[PLAIN, ZONE]);
    for args in [
        &["work", "claim", "list"][..],
        &["work", "agent", "show", "--json"],
        &["work", "team", "list"],
        &["day", "question", "list", "--json"],
        &["signals"],
    ] {
        assert_same_tty(&empty, args, &format!("empty {args:?}"));
    }
}

/// Python stops with `UnicodeEncodeError` on stored text it cannot encode.
#[test]
fn a_terminal_that_is_not_utf8_refuses_stored_text() {
    strict(NOW);
    let mut full = sealed("tty-latin");
    let mut history = home("tty-latin-history", &[PLAIN, ZONE, HISTORY]);
    for h in [&mut full, &mut history] {
        with_env(h, "LC_ALL", "en_US.ISO8859-1");
    }
    for (h, args) in [
        (&full, &["draft", "show", "chat:a1"][..]),
        (&full, &["day", "question", "list"]),
        (&history, &["day", "history"]),
    ] {
        assert_refused_tty(h, args, &format!("latin-1 {args:?}"));
    }
}

/// The titles of `day results --show` stay with Python.
#[test]
fn day_results_show_on_a_terminal_refuses() {
    strict(NOW);
    assert_refused_tty(
        &sealed("tty-results-show"),
        &["day", "results", "--date", "2026-11-20", "--show"],
        "results --show",
    );
}

/// A plugin's policy decides what shows, so a terminal with any plugin lock
/// refuses, and so does a lock that does not read.
#[test]
fn a_terminal_with_a_plugin_refuses() {
    strict(NOW);
    let plugin = prepare_setup(&Setup {
        id: "tty-plugin",
        cli: &[&["plugin", "add", "tests/fixtures/plugin-acme"]],
        files: FILES,
    });
    let broken = home(
        "tty-broken-lock",
        &[PLAIN, ZONE, ("plugins.lock.json", "{")],
    );
    for args in READS {
        assert_refused_tty(&plugin, args, &format!("plugin {args:?}"));
        assert_refused_tty(&broken, args, &format!("broken lock {args:?}"));
    }
}
