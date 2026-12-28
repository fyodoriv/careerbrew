//! The contract of a work session: the lines of a brief and a handoff (#50)
//! and the goal rules of the shared skill block (#40). Synthetic data
//! only. Intentional differences from Python: the warnings on stderr, and a
//! handoff over 200 characters when its status part is shorter.

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

const DAY: &str = "2026-11-19T10:00:00+00:00";
const NEXT: &str = "2026-11-20T10:00:00+00:00";

const FULL: &str = "parser merged; next: docs. Theory: a cache cuts the synthetic build time \
Metric: start 90 s, goal 30 s, command `make time` Pivot: under 20 percent gain after two tries \
Ambition: every synthetic build stays under a minute Now: 55 s Pivot reached: no";

/// An installed made-up plugin lets an agent read business text, so `open`
/// shows the saved brief to a piped reader.
fn let_business(data: &Path) {
    let lock = r#"{"plugins": {"acme": {"commands": [], "exec_allowed": false, "extends": null,
        "first_installed_at": "2026-10-01T09:00:00+00:00", "installed_at": "2026-10-01T09:00:00+00:00",
        "local_path": "/synthetic/p", "name": "acme", "origin": "plugin:acme", "source": "local-folder",
        "tree_sha256": "11ac8f1c619944e0103f18ddf3b0dbd4aa7050f4505205f77cc2d1ccd64de659",
        "version": "0.1.0"}}}"#;
    let manifest = "name: acme\nversion: 0.1.0\npolicy:\n  agent_may_read_business: true\n";
    fs::create_dir_all(data.join("plugins/acme")).unwrap();
    fs::write(data.join("plugins/acme/careerbrew-plugin.yaml"), manifest).unwrap();
    fs::write(data.join("plugins.lock.json"), lock).unwrap();
}

/// A home with the project `alpha` and its open session `sess-a`.
fn session() -> tempfile::TempDir {
    let temp = tempfile::tempdir().unwrap();
    let data = temp.path().join("data");
    fs::create_dir_all(&data).unwrap();
    fs::write(data.join(".plaintext"), "").unwrap();
    fs::write(data.join("settings.yaml"), "timezone: Etc/UTC\n").unwrap();
    let_business(&data);
    run(temp.path(), DAY, &["work", "project", "add", "alpha"]);
    open(temp.path(), DAY, "sess-a");
    temp
}

fn run(home: &Path, now: &str, args: &[&str]) -> Output {
    let out = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"))
        .args(args)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", home)
        .env("CAREERBREW_HOME", home.join("data"))
        .env("CAREERBREW_KEY_FILE", home.join("synthetic.key"))
        .env("CAREERBREW_EVENTS", "off")
        .env("CAREERBREW_LLM", "off")
        .env("CAREERBREW_NOW", now)
        .env("DO_NOT_TRACK", "1")
        .env("TZ", "UTC")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{args:?}: {out:?}");
    out
}

fn open(home: &Path, now: &str, id: &str) -> Output {
    run(home, now, &["work", "session", "open", "alpha", "--id", id])
}

fn handoff(home: &Path, text: &str) -> Output {
    run(home, DAY, &["work", "session", "handoff", "sess-a", text])
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).unwrap()
}

#[test]
fn a_handoff_with_no_pivot_line_is_saved_with_a_warning() {
    let temp = session();
    let out = handoff(temp.path(), "parser merged; next: docs");
    assert!(text(&out.stdout).starts_with("handoff written for session sess-a"));
    let warning = text(&out.stderr);
    assert!(warning.contains("no `Pivot:` line"), "{warning}");
    assert!(warning.contains("Pivot reached:"), "{warning}");

    let next = open(temp.path(), NEXT, "sess-b");
    assert!(text(&next.stdout).contains("project handoff: parser merged; next: docs"));
    let warning = text(&next.stderr);
    assert!(warning.contains("no `Pivot:` line"), "{warning}");
}

#[test]
fn a_full_handoff_keeps_the_contract_for_the_next_brief() {
    let temp = session();
    assert!(FULL.chars().count() > 200, "longer than one day item");
    let out = handoff(temp.path(), FULL);
    assert_eq!(text(&out.stderr), "");

    // The day item holds the status only; the brief holds every line.
    let day = fs::read_to_string(temp.path().join("data/day/handoff-2026-11-19.json")).unwrap();
    assert!(day.contains("alpha: parser merged; next: docs."), "{day}");
    assert!(!day.contains("Theory:"), "{day}");

    let next = open(temp.path(), NEXT, "sess-b");
    let brief = text(&next.stdout);
    assert!(
        brief.contains(&format!("project handoff: {FULL}")),
        "{brief}"
    );
    assert_eq!(text(&next.stderr), "");
}

#[test]
fn an_unfilled_or_missing_line_counts_as_missing() {
    use careerbrew_sessions::sessions::contract_missing;
    assert_eq!(contract_missing(FULL), Vec::<&str>::new());
    assert_eq!(
        contract_missing("done. Pivot reached: no"),
        ["Theory", "Metric", "Pivot", "Ambition", "Now"]
    );
    assert!(contract_missing("Pivot: <the number>").contains(&"Pivot"));
    assert!(contract_missing("Pivot:   ").contains(&"Pivot"));
    assert!(!contract_missing("pivot: 2 failed tries").contains(&"Pivot"));
}

/// The shared block of one skill.
fn block(name: &str) -> String {
    let file = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../skills")
        .join(name)
        .join("SKILL.md");
    let skill = fs::read_to_string(file).unwrap();
    let start = skill.find("careerbrew:shared-sessions:start").unwrap();
    let end = skill.find("careerbrew:shared-sessions:end").unwrap();
    skill[start..end].to_owned()
}

#[test]
fn the_brief_template_and_the_handoff_carry_the_four_lines() {
    for name in ["careerbrew-work-day", "careerbrew-indie"] {
        let block = block(name);
        for label in ["Theory:", "Metric:", "Pivot:", "Ambition:"] {
            assert!(
                block
                    .lines()
                    .any(|line| line.trim_start().starts_with(label)),
                "{name}: the brief template has no `{label}` line"
            );
        }
        for part in ["Now:", "Pivot reached: yes|no"] {
            assert!(block.contains(part), "{name}: handoff lacks {part}");
        }
    }
}

#[test]
fn the_shared_rules_keep_a_session_going_until_a_fresh_judge_says_stop() {
    for name in ["careerbrew-work-day", "careerbrew-indie"] {
        let shared = block(name);
        for phrase in [
            "each item as a link and how to check it",
            "who can clear it",
            "go on with the next item",
            "fresh judge",
            "`CONTINUE`",
            "`STOP`",
            "<emoji> <project>: <goal>",
        ] {
            assert!(shared.contains(phrase), "{name}: {phrase}");
        }
    }
}
