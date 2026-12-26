//! A ledger with a bare date in a promise is read as Python reads it, and a
//! read never writes it (#2109). Recorded Python answers on synthetic homes.
mod common;
#[path = "common/oracle.rs"]
mod oracle;
use common::*;
use oracle::{assert_same, prepare_setup, setup_command};

const NOW: &str = "2026-11-02T09:00:00+00:00";
const LEDGER: &str = "work/projects.yaml";
const SENT: &str = r#"{"id":"slack:D1:2","source":"slack","kind":"dm","at":"2026-11-02T08:05:00Z","title":"You wrote in a DM","actor":"me","thread":"slack:D1","text":"Thanks! I will send the report by Friday.","url":"https://slack.example.com/archives/D1/p2"}
"#;
const PYYAML: &str = "projects:
  p-one:
    kind: promise
    title: Send the synthetic notes
    sources: []
    promise:
      event: ''
      to: Kim
      due: 2026-11-19
      made_at: '2026-11-02T08:00:00+00:00'
      steps: {}
";
const BY_HAND: &str = "# my own ledger
projects:
    p-one:
        kind: promise
        title: \"Send the synthetic notes\"
        promise: {to: Kim, due: 2026-11-19, steps: {}}   # by Thursday
";

fn assert_read_only_and_equal(home: &Home, ledger: &str) {
    for command in [
        "work promise list --json",
        "day handoff show --today --json",
    ] {
        let args = command.split(' ').collect::<Vec<_>>();
        assert_same(home, &args, true, command);
        observe(home, &args, &Side::Native);
        let after = std::fs::read_to_string(home.data.join(LEDGER)).unwrap();
        assert_eq!(after, ledger, "{command}");
    }
}

#[test]
fn a_feed_ledger_with_bare_dates_is_served_and_not_written() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "bare-date-feed",
        cli: &[],
        files: &[(".plaintext", "")],
    });
    let events = home.data.join("in/events.jsonl");
    std::fs::create_dir_all(events.parent().unwrap()).unwrap();
    std::fs::write(&events, SENT).unwrap();
    let done = setup_command(&home, &["work", "feed", "add", events.to_str().unwrap()])
        .env("CAREERBREW_NATIVE_BIN", &home.console_bin)
        .output()
        .unwrap();
    assert!(done.status.success(), "{done:?}");
    let saved = std::fs::read_to_string(home.data.join(LEDGER)).unwrap();
    // Each writer now saves PyYAML's text (#2006). The older native
    // writer put quotes around this id, and such files still exist.
    assert!(saved.contains("event: slack:D1:2\n"), "{saved}");
    // The project gets a random id and may get the real time.
    let fixed = regex::Regex::new(r"(?m)^( +(?:incarnation_id|created_at): ).*$").unwrap();
    let saved = fixed.replace_all(&saved, "${1}'0'").into_owned();
    let older = saved.replace("event: slack:D1:2\n", "event: 'slack:D1:2'\n");
    let quoted = regex::Regex::new(r"'(\d{4}-\d{2}-\d{2})'").unwrap();
    let ledger = quoted.replace_all(&older, "$1").into_owned();
    assert_ne!(ledger, older, "{saved}");
    std::fs::write(home.data.join(LEDGER), &ledger).unwrap();
    std::fs::remove_file(home.data.join("logs/events.jsonl")).unwrap();
    keep(&home);
    assert_read_only_and_equal(&home, &ledger);
}

#[test]
fn a_pyyaml_ledger_with_a_bare_date_is_served_and_not_written() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "bare-date-pyyaml",
        cli: &[],
        files: &[(".plaintext", ""), (LEDGER, PYYAML)],
    });
    assert_read_only_and_equal(&home, PYYAML);
}

#[test]
fn a_hand_formatted_ledger_with_a_bare_date_is_served_and_not_written() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "bare-date-by-hand",
        cli: &[],
        files: &[(".plaintext", ""), (LEDGER, BY_HAND)],
    });
    assert_read_only_and_equal(&home, BY_HAND);
}
