//! `peer export` and `peer import` refuse and accept as Python does for the
//! lessons a person can write (#1838). Python's answers are recorded.
//! Synthetic data only.

mod common;
#[path = "common/oracle.rs"]
mod oracle;

use common::{base, python, with_env, Home, Setup, BIN};
use serde_json::json;
use std::process::{Command, Output};

const FILE: &str = "repo/skills/careerbrew-work-day/LESSONS.md";
const FIRST: &str = "- [L-work-4] check first (metric step_minutes: 4 -> 3, KEEP)\n";

fn home(role: &'static str) -> Home {
    let mut home = oracle::prepare_setup(&Setup {
        id: "peer-inputs",
        cli: &[],
        files: &[(FILE, FIRST), ("sensitive-terms.txt", "hushname\n")],
    });
    std::fs::write(home.data.join("machine.yaml"), format!("role: {role}\n")).unwrap();
    let root = home.data.join("repo");
    with_env(&mut home, "CAREERBREW_PEER_ROOT", root.to_str().unwrap());
    home
}

fn run(home: &Home, native: bool, args: &[&str]) -> (Option<i32>, String, String, String) {
    let Output {
        status,
        stdout,
        stderr,
    } = if native {
        let mut cmd = Command::new(BIN);
        base(&mut cmd, home);
        cmd.args(args).output().unwrap()
    } else {
        python(home, args)
            .env("CAREERBREW_NATIVE", "off")
            .output()
            .unwrap()
    };
    let text = |bytes| String::from_utf8(bytes).unwrap();
    (
        status.code(),
        text(stdout),
        text(stderr),
        std::fs::read_to_string(home.data.join(FILE)).unwrap(),
    )
}

#[test]
fn lessons_transfer_as_in_python() {
    let lesson = |rule: &str| format!("- [L-work-9] {rule} (metric step_minutes: 3 -> 2, KEEP)\n");
    let lessons = [
        lesson("run /work before the review"),
        lesson("vérifier le résultat avant envoi"),
        lesson("read private/notes first"),
        lesson("ask hushname before you merge"),
        lesson("read exampleCorp first"),
        lesson("mail name@example.com first"),
        lesson("short"),
        "- [L-indie-2] check the queue (metric step_fail_rate: 1 -> 2, REVERT)\n".into(),
        "- [L-work-9] check the queue (metric step_fail_rate: 1 -> 2, REVERT)\n".into(),
        "- [L-work-9] check the queue (metric step_minutes: 1e+2 -> 2.5, KEEP)\r\n".into(),
        "- [L-work-9] check the queue\u{2028}not a lesson\n".into(),
        "not a trial\n".into(),
    ];
    for role in ["personal", "corporate"] {
        for (number, text) in lessons.iter().enumerate() {
            let import = |home: &Home, native| {
                let source = home._dir.path().join("transfer.txt");
                std::fs::write(&source, text).unwrap();
                run(
                    home,
                    native,
                    &["peer", "import", "--file", source.to_str().unwrap()],
                )
            };
            // The starting home is an input too: a changed one is stale.
            let signed = oracle::start(&home(role), &[]);
            let inputs = json!([signed, role, text]);
            let want = oracle::answer(&format!("{role}-{number}"), inputs, || {
                json!(import(&home(role), false))
            });
            let got = json!(import(&home(role), true));
            assert_eq!(got, want, "{role}: {text:?}");
        }
    }
}
