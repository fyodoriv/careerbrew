//! `careerbrew-sponsors-count` (#2245) against a recorded GitHub reply.
#![cfg(unix)]
use std::{fs, process::Command};

#[test]
fn prints_only_a_count_that_github_gave() {
    let tmp = tempfile::tempdir().unwrap();
    let fixtures = tmp.path().join("http");
    fs::create_dir_all(fixtures.join("api.github.com")).unwrap();
    let run = |reply: &str| {
        fs::write(fixtures.join("api.github.com/graphql.json"), reply).unwrap();
        Command::new(env!("CARGO_BIN_EXE_careerbrew-sponsors-count"))
            .env_clear()
            .current_dir(tmp.path())
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", tmp.path())
            .env(
                "CAREERBREW_HOME",
                careerbrew_vault::test_home::marked(tmp.path().join("data")),
            )
            .env("CAREERBREW_HTTP_FIXTURES", &fixtures)
            .output()
            .unwrap()
    };
    let done = run(r#"{"data": {"viewer": {"sponsorshipsAsMaintainer": {"totalCount": 3}}}}"#);
    assert!(done.status.success(), "{done:?}");
    assert_eq!(done.stdout, b"3\n");
    for reply in [
        r#"{"errors": [{"message": "no"}]}"#,
        r#"{"data": {"viewer": {"sponsorshipsAsMaintainer": {"totalCount": -1}}}}"#,
        r#"{"data": {}}"#,
    ] {
        let done = run(reply);
        assert_eq!(done.status.code(), Some(1), "{reply}");
        assert!(done.stdout.is_empty(), "{reply}");
        assert_eq!(
            String::from_utf8_lossy(&done.stderr),
            "Sponsors count unavailable. Check gh auth status for github.com.\n"
        );
    }
}
