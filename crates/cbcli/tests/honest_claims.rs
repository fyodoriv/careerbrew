//! Issue #5: a promotion draft shows each item's state and the user's part,
//! and a manager draft that says more than the proof store gets a hint.
//! Synthetic data only.

use std::path::Path;
use std::process::Command;

fn put(home: &Path, name: &str, text: &str) {
    let path = home.join("data").join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// The exit code and everything the command said.
fn run(home: &Path, args: &[&str]) -> (Option<i32>, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"))
        .args(args)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", home)
        .env(
            "CAREERBREW_HOME",
            careerbrew_vault::test_home::marked(home.join("data")),
        )
        .env("CAREERBREW_KEY_FILE", home.join("synthetic.key"))
        .env("CAREERBREW_LLM", "off")
        .env("CAREERBREW_NOW", "2026-11-20T09:00:00+00:00")
        .env("DO_NOT_TRACK", "1")
        .env("TZ", "UTC")
        .output()
        .unwrap();
    let said = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    (out.status.code(), said)
}

fn home() -> tempfile::TempDir {
    let temp = tempfile::tempdir().unwrap();
    put(temp.path(), ".plaintext", "");
    put(
        temp.path(),
        "settings.yaml",
        "timezone: Etc/UTC\nrun_pages: false\n",
    );
    temp
}

fn save_proofs(home: &Path) {
    let proof = |status: &str, role: &str, n: u8| {
        format!(
            r#"{{"claim":"synthetic item {n}","date":"2026-11-10","status":"{status}","role":"{role}","url":"https://example.com/pull/{n}","fetched_at":"2026-11-10","snapshot":"synthetic"}}"#
        )
    };
    let file = home.join("proofs.json");
    std::fs::write(
        &file,
        format!(
            "[{},{}]",
            proof("merged", "led", 1),
            proof("draft", "executed", 2)
        ),
    )
    .unwrap();
    let (code, said) = run(
        home,
        &[
            "work",
            "proofs",
            "save",
            "--file",
            file.to_str().unwrap(),
            "--verdict",
            "pass",
        ],
    );
    assert_eq!(code, Some(0), "{said}");
}

#[test]
fn each_promotion_item_shows_its_state_and_part() {
    let temp = home();
    save_proofs(temp.path());
    let item = |title: &str, url: &str| {
        format!(
            r#"{{"at":"2026-11-10T09:00:00+00:00","kind":"done","title":"{title}","tags":["delivery"]{url}}}"#
        )
    };
    put(
        temp.path(),
        "work/evidence.jsonl",
        &format!(
            "{}\n{}\n{}\n",
            item(
                "shipped the parser",
                r#","url":"https://example.com/pull/1""#
            ),
            item(
                "shipped the export",
                r#","url":"https://example.com/pull/2""#
            ),
            item("shipped the guide", ""),
        ),
    );
    let (code, said) = run(temp.path(), &["work", "promo"]);
    assert_eq!(code, Some(0), "{said}");
    let doc =
        std::fs::read_to_string(temp.path().join("data/out/promo-generic-swe-senior.md")).unwrap();
    for (title, label) in [
        ("shipped the parser", "[done, led]"),
        ("shipped the export", "[in progress, helped]"),
        ("shipped the guide", "[self-reported]"),
    ] {
        let lines: Vec<&str> = doc.lines().filter(|line| line.contains(title)).collect();
        assert!(!lines.is_empty(), "{title}: {doc}");
        assert!(lines.iter().all(|line| line.ends_with(label)), "{lines:?}");
    }
}

#[test]
fn a_manager_draft_that_says_too_much_gets_a_hint_and_logs_no_text() {
    // With project priorities, `day send` builds the draft from the saved day.
    for priorities in ["", "project_priority: ['garden=GARDEN-*']\n"] {
        let temp = home();
        put(
            temp.path(),
            "settings.yaml",
            &format!("timezone: Etc/UTC\nrun_pages: false\n{priorities}"),
        );
        save_proofs(temp.path());
        let preview = |draft: &str| {
            let (code, said) = run(temp.path(), &["day", "send", "--text", draft]);
            // A preview: nothing is sent without `--yes`.
            assert_eq!(code, Some(2), "{priorities}{said}");
            assert!(said.contains("not sent: add --yes"), "{priorities}{said}");
            said
        };
        let said = preview("- Led and shipped the export https://example.com/pull/2");
        assert!(
            said.contains("claim-role, claim-not-done"),
            "{priorities}{said}"
        );
        let honest = preview("- Helped with a draft of the export https://example.com/pull/2");
        assert!(!honest.contains("claim-"), "{priorities}{honest}");

        let events = std::fs::read_to_string(temp.path().join("data/logs/events.jsonl")).unwrap();
        assert!(events.contains("day.send"), "{events}");
        assert!(!events.contains("Led and shipped"), "{events}");
    }
}
