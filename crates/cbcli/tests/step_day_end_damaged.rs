//! `day loop end` on damaged session and loop stores (#2418): the native
//! command gives Python's text and exit code and writes nothing. Made-up data.
//! The Python answers are recorded on Linux.
mod common;
#[allow(dead_code)]
#[path = "common/oracle.rs"]
mod oracle;

use common::*;
use oracle::{assert_same, prepare_setup};

const PLAIN: (&str, &str) = (".plaintext", "");
const SETTINGS: (&str, &str) = ("settings.yaml", "run_pages: false\ntimezone: Etc/UTC\n");
const NONE: &str = r#"{"sessions": [], "claims": []}"#;
const EMPTY: &str = r#"{"loops": []}"#;

/// A label, `work/sessions.json` and `day/loops.json`.
const CASES: &[(&str, &str, &str)] = &[
    (
        "a session with only an id",
        r#"{"sessions": [{"id": "bad", "ended": "garbage"}], "claims": []}"#,
        EMPTY,
    ),
    (
        "a session with a garbage end",
        r#"{"sessions": [{"id": "bad", "project": "billing", "day": "2026-10-27", "started": "2026-10-27T09:00+00:00", "ended": "garbage"}], "claims": []}"#,
        EMPTY,
    ),
    (
        "a session row that is text",
        r#"{"sessions": ["synthetic"], "claims": []}"#,
        EMPTY,
    ),
    ("a session store that is a list", r#"["synthetic"]"#, EMPTY),
    (
        "a loop store that is a list",
        NONE,
        r#"["synthetic malformed store"]"#,
    ),
    (
        "a loop with only an id and a kind",
        NONE,
        r#"{"loops": [{"id": "x", "kind": "session"}]}"#,
    ),
    (
        "a loop with a stop that is a mapping",
        NONE,
        r#"{"loops": [{"id": "x", "kind": "session", "step": "", "started": "2026-10-27T09:00+00:00", "day": "2026-10-27", "stopped": {"bad": true}}]}"#,
    ),
    (
        "a loop of an unknown kind",
        NONE,
        r#"{"loops": [{"id": "x", "kind": "other", "step": "", "started": "2026-10-27T09:00+00:00", "day": "2026-10-27", "stopped": ""}]}"#,
    ),
];

#[test]
fn a_damaged_store_stops_the_day_loop_end_as_python_does() {
    for (label, sessions, loops) in CASES {
        let mut home = prepare_setup(&Setup {
            id: "day-end-damaged",
            cli: &[],
            files: &[PLAIN, SETTINGS],
        });
        with_env(&mut home, "CAREERBREW_NOW", "2026-10-27T17:00:00+00:00");
        for (name, text) in [("work/sessions.json", sessions), ("day/loops.json", loops)] {
            let path = home.data.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        keep(&home);
        for args in [
            &["day", "loop", "end"][..],
            &["day", "loop", "end", "--json"],
        ] {
            assert_same(&home, args, true, label);
            for (name, text) in [("work/sessions.json", sessions), ("day/loops.json", loops)] {
                let kept = std::fs::read_to_string(home.data.join(name)).unwrap();
                assert_eq!(&kept, text, "{label}: {name}");
            }
        }
    }
}
