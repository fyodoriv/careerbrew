//! A `CAREERBREW_NOW` that ends in `Z` answers like `+00:00` in every native
//! writer, as in Python (#2081). Synthetic data only.

use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;

const EVENT: &str = r#"{"id":"ask-1","source":"slack","kind":"dm","thread":"slack:synthetic","at":"2026-11-20T08:00:00Z","title":"Synthetic ask","actor":"other","to_me":true,"personal":false,"triage":"act","url":"https://example.com/synthetic"}
"#;

fn put(home: &Path, name: &str, text: &str) {
    let path = home.join("data").join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// Every saved file under the data folder, but no lock or key.
fn saved(folder: &Path, root: &Path, out: &mut BTreeMap<String, String>) {
    for entry in std::fs::read_dir(folder).into_iter().flatten() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            saved(&path, root, out);
        } else if path.extension().is_none_or(|e| e != "lock") {
            let name = path.strip_prefix(root).unwrap().display().to_string();
            let text = String::from_utf8_lossy(&std::fs::read(&path).unwrap()).into_owned();
            out.insert(name, text);
        }
    }
}

/// What `careerbrew init` writes, and one day file with an open question.
/// The day commands are served only from such a home.
const DAY: &[(&str, &str)] = &[
    (
        "settings.yaml",
        "timezone: Etc/UTC\nladder: generic-swe\ntarget_level: senior\nrun_pages: false\nwork_checkouts: []\n",
    ),
    ("day/calendars.yaml", "calendars: []\n"),
    ("mail.yaml", "accounts: []\n"),
    ("work/sources.yaml", "sources: []\n"),
    (
        "day/work-2026-11-20.json",
        r#"{"day":"2026-11-20","handled":{},"rows":[],"questions":[{"id":"q1","step":"/careerbrew","text":"is the page up?","recheck":"https://example.com/x","createdAt":"2026-11-20T08:00:00+00:00"}]}"#,
    ),
];

const WORK: &[(&str, &str)] = &[
    (
        "settings.yaml",
        "timezone: Etc/UTC\nrun_pages: false\nwork_checkouts: []\n",
    ),
    ("work/feed/events.jsonl", EVENT),
];

struct Run {
    code: Option<i32>,
    said: String,
    files: BTreeMap<String, String>,
}

/// One command in a fresh synthetic home. The home's path reads as `HOME`.
fn run(zone: &str, args: &[&str]) -> Run {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().canonicalize().unwrap();
    put(&home, ".plaintext", "");
    for (name, text) in if args[0] == "day" { DAY } else { WORK } {
        put(&home, name, text);
    }
    let out = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"))
        .args(args)
        .current_dir(&home)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", &home)
        .env(
            "CAREERBREW_HOME",
            careerbrew_vault::test_home::marked(home.join("data")),
        )
        .env("CAREERBREW_KEY_FILE", home.join("synthetic.key"))
        .env("CAREERBREW_EVENTS", "off")
        .env("CAREERBREW_LLM", "off")
        .env("CAREERBREW_NOW", format!("2026-11-20T09:00:00{zone}"))
        .env("DO_NOT_TRACK", "1")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("TZ", "UTC")
        .output()
        .unwrap();
    let root = home.display().to_string();
    let clean = |text: &str| text.replace(&root, "HOME");
    let mut files = BTreeMap::new();
    let data = home.join("data");
    saved(&data, &data, &mut files);
    Run {
        code: out.status.code(),
        said: clean(&format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )),
        files: files.into_iter().map(|(k, v)| (k, clean(&v))).collect(),
    }
}

/// The command is served with `+00:00`, and `Z` changes nothing.
fn same(args: &[&str]) {
    let numeric = run("+00:00", args);
    assert_ne!(numeric.code, Some(64), "{args:?}: {}", numeric.said);
    let z = run("Z", args);
    assert_eq!(z.code, numeric.code, "{args:?}: {}", z.said);
    assert_eq!(z.said, numeric.said, "{args:?}");
    assert_eq!(z.files, numeric.files, "{args:?}");
}

macro_rules! writers {
    ($($name:ident: [$($arg:expr),+],)+) => {$(
        #[test]
        fn $name() {
            same(&[$($arg),+]);
        }
    )+};
}

writers! {
    feed_mark: ["work", "feed", "mark", "ask-1", "done"],
    feed_analyze: ["work", "feed", "analyze", "ask-1", "--json", "{}"],
    feed_pull: ["work", "feed", "pull"],
    team_feed: ["work", "team", "feed"],
    collect: ["work", "collect"],
    live_start: ["work", "live", "start"],
    live_stop: ["work", "live", "stop"],
    live_cycle: ["work", "live", "cycle"],
    session_open: ["work", "session", "open", "demo", "--id", "s1"],
    session_end: ["work", "session", "end", "--all"],
    session_handoff: ["work", "session", "handoff", "s1", "Synthetic handoff"],
    session_pr_state: ["work", "session", "pr-state", "s1", "ready"],
    session_ask: ["work", "session", "ask", "s1", "Synthetic question"],
    notify_act: ["notify", "act", "n-1", "snooze"],
    notify_check: ["notify", "check"],
    day_start: ["day", "start"],
    day_run: ["day", "run"],
    day_update: ["day", "update", "/careerbrew", "--status", "running"],
    day_render: ["day", "render"],
    day_end: ["day", "end"],
    day_question_add: ["day", "question", "add", "/careerbrew", "Synthetic question"],
    day_question_recheck: ["day", "question", "recheck"],
    day_question_stamp: ["day", "question", "stamp", "q1", "--evidence", "Synthetic"],
    indie_run: ["indie", "run"],
    replay_measure: ["learn", "replay", "measure", "--repo", "/nonexistent-synthetic"],
    linkedin: ["work", "linkedin"],
    review_ask: ["work", "review-ask", "https://example.com/org/repo/pull/1"],
}
