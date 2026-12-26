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
    (
        "both stores damaged",
        r#"{"sessions": ["synthetic"], "claims": []}"#,
        r#"["synthetic malformed store"]"#,
    ),
    (
        "a damaged session store and a cut loop store",
        r#"{"sessions": ["synthetic"], "claims": []}"#,
        "{",
    ),
];

/// Session stores that Python refuses and native does not check itself, each
/// beside a damaged loop store: native hands over and Python names the session
/// store.
const HANDED_OVER: &[(&str, &str, &str)] = &[
    (
        "a claim with only a resource",
        r#"{"sessions": [], "claims": [{"resource": "browser:sso"}]}"#,
        r#"["synthetic malformed store"]"#,
    ),
    (
        "a session that ended on no date",
        r#"{"sessions": [{"id": "a", "project": "p", "day": "2026-10-27", "started": "2026-10-27T09:00+00:00", "ended": "2026-99-99"}], "claims": []}"#,
        r#"{"loops": [{"id": "x", "kind": "session"}]}"#,
    ),
    (
        "a session with half an identity",
        r#"{"sessions": [{"id": "a", "project": "p", "day": "2026-10-27", "started": "2026-10-27T09:00+00:00", "ended": "", "record_id": "0123456789abcdef0123456789abcdef"}], "claims": []}"#,
        r#"{"loops": [{"id": "x", "kind": "session"}]}"#,
    ),
];

#[test]
fn a_damaged_store_stops_the_day_loop_end_as_python_does() {
    let served = CASES.iter().map(|case| (case, true));
    let refused = HANDED_OVER.iter().map(|case| (case, false));
    for ((label, sessions, loops), must_serve) in served.chain(refused) {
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
            assert_same(&home, args, must_serve, label);
            for (name, text) in [("work/sessions.json", sessions), ("day/loops.json", loops)] {
                let kept = std::fs::read_to_string(home.data.join(name)).unwrap();
                assert_eq!(&kept, text, "{label}: {name}");
            }
        }
    }
}
