//! A piped command in an ordinary home cannot claim owner input (#1462).
mod common;

use common::{observe, prepare_setup, strict, with_env, Setup, Side};
use std::fs;

#[test]
fn owner_switch_alone_does_not_authorize_writes() {
    strict("2026-11-20T09:00:00");
    let mut home = prepare_setup(&Setup {
        id: "ordinary",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("goals.yaml", "long_term: []\n"),
            (
                "approvals.json",
                r#"[{"id":"aaaa0001","status":"pending","title":"Synthetic"}]"#,
            ),
        ],
    });
    with_env(&mut home, "CAREERBREW_TEST_OWNER", "1");
    with_env(&mut home, "CAREERBREW_EVENTS", "off");
    let cases: &[(&[&str], i32, &str)] = &[
        (
            &["goals", "set", "Synthetic", "--kind", "learn"],
            1,
            "only you set goals",
        ),
        (&["goals", "remove", "Synthetic"], 1, "only you set goals"),
        (
            &["goals", "add-long-term", "Synthetic", "--by", "2028-10-01"],
            1,
            "only you set goals",
        ),
        (
            &["approvals", "decide", "aaaa0001", "approved"],
            1,
            "only you set goals",
        ),
        (
            &["work", "task", "Synthetic", "--source", "user"],
            3,
            "only you add tasks directly",
        ),
        // Device sign-in always goes to Python. No device code reaches a pipe.
        (&["connect", "outlook", "--client-id", "synthetic"], 64, ""),
    ];
    let mut before = Vec::new();
    common::walk(&home.data, &home.data, &mut before);
    before.sort();
    let marker = home.data.with_file_name(".data.careerbrew-test-owner");
    for &(args, code, reason) in cases {
        let got = observe(&home, args, &Side::Native);
        assert_eq!(got.code, Some(code), "{args:?}");
        if code == 64 {
            assert!(got.stdout.is_empty());
        } else {
            assert!(got.stdout.contains(reason), "{args:?}");
            assert!(!got.stdout.contains("TEST_OWNER") && !got.stdout.contains("test-owner"));
        }
        assert_eq!(got.files, before, "{args:?}");
        assert!(!marker.exists());
    }
    let args = cases[0].0;
    std::os::unix::fs::symlink(home.data.join(".plaintext"), &marker).unwrap();
    assert_eq!(
        common::observe_current(&home, args, &Side::Native).code,
        Some(1)
    );
    fs::remove_file(&marker).unwrap();
    // A marker with content is some other file, not the fixture's mark.
    fs::write(&marker, "unrelated").unwrap();
    let got = common::observe_current(&home, args, &Side::Native);
    assert_eq!(got.code, Some(1), "marker with content");
    assert!(got.stdout.contains("only you set goals"));
    common::mark_test_owner(&home.data);
    // A home that is a symlink stays unmarked, beside an empty marker.
    let real = home.data.with_file_name("real-data");
    fs::rename(&home.data, &real).unwrap();
    std::os::unix::fs::symlink(&real, &home.data).unwrap();
    let got = common::observe_current(&home, args, &Side::Native);
    assert_eq!(got.code, Some(1), "symlinked home");
    assert!(got.stdout.contains("only you set goals"));
    fs::remove_file(&home.data).unwrap();
    fs::rename(&real, &home.data).unwrap();
    // The marker alone is not enough: the switch must say 1.
    with_env(&mut home, "CAREERBREW_TEST_OWNER", "0");
    let got = common::observe_current(&home, args, &Side::Native);
    assert_eq!(got.code, Some(1), "switch off");
    with_env(&mut home, "CAREERBREW_TEST_OWNER", "1");
    // The marked home takes the edit: the refusals above come from the gate.
    let edited = common::observe_current(&home, args, &Side::Native);
    assert_eq!(edited.code, Some(0));
    assert_ne!(edited.files, before);
}
