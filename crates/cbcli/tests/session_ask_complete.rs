//! #124: a new session ask carries context, options and a recommended pick.
//! Intentional difference from the recorded Python answers, which saved a
//! bare ask. The shared harnesses switch the check off for those answers;
//! these cases switch it on again.
mod port_home;

use port_home::Home;

const NOW: &str = "2026-10-28T09:00:00";
const CHECK: &str = "https://example.com/pr/7";
const QUESTION: &str =
    "The docs PR https://example.com/pr/7 is green but names a new flag: merge it now or wait?";

fn session() -> Home {
    let home = Home::new(&[]);
    for args in [
        &["work", "project", "add", "synth"][..],
        &["work", "session", "open", "synth", "--id", "sess-1"],
    ] {
        let (code, out, err) = home.run_with(NOW, &[], args);
        assert_eq!(code, 0, "{args:?}: {out}{err}");
    }
    home
}

/// `work session ask` with the check on: the exit code and all output.
fn ask(home: &Home, question: &str, rest: &[&str]) -> (i32, String) {
    let mut args = vec!["work", "session", "ask", "sess-1", question];
    args.extend_from_slice(rest);
    args.extend_from_slice(&["--recheck", CHECK]);
    let out = home
        .command(NOW, &[], &args)
        .env_remove("CAREERBREW_TEST_ASK_UNCHECKED")
        .output()
        .unwrap();
    let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    (out.status.code().unwrap_or(-1), text)
}

fn listed(home: &Home) -> String {
    let (code, out, err) = home.run_with(NOW, &[], &["day", "question", "list", "--json"]);
    assert_eq!(code, 0, "{out}{err}");
    out
}

const OPTIONS: &[&str] = &["--option", "merge", "--option", "wait", "--pick", "wait"];

#[test]
fn a_bare_ask_is_refused_with_an_example_and_saves_nothing() {
    let home = session();
    let bare = "Confirm EXAMPLE-17 is the right parent";
    for (question, rest) in [
        (bare, &[][..]),
        (bare, OPTIONS),
        (QUESTION, &[]),
        (QUESTION, &["--option", "merge", "--option", "wait"]),
        (QUESTION, &["--option", "merge", "--pick", "merge"]),
    ] {
        let (code, text) = ask(&home, question, rest);
        assert_ne!(code, 0, "{question} {rest:?}: {text}");
        assert!(
            text.contains("Example: careerbrew work session ask"),
            "{text}"
        );
    }
    assert!(!listed(&home).contains("session:sess-1"));
}

#[test]
fn a_full_ask_is_saved() {
    let home = session();
    let (code, text) = ask(&home, QUESTION, OPTIONS);
    assert_eq!(code, 0, "{text}");
    assert!(listed(&home).contains("session:sess-1"));
}

#[test]
fn an_ask_saved_before_the_rule_stays_readable_and_repeatable() {
    let home = session();
    let old = &[
        "work",
        "session",
        "ask",
        "sess-1",
        "Ship it?",
        "--recheck",
        CHECK,
    ];
    let (code, out, err) = home.run_with(NOW, &[], old);
    assert_eq!(code, 0, "{out}{err}");
    assert!(listed(&home).contains("Ship it?"));
    let (code, text) = ask(&home, "Ship it?", &[]);
    assert_eq!(code, 0, "{text}");
}
