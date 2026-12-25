//! `privacy scan --file` on drafts, with Python's answers recorded (#2088).
mod common;
#[path = "common/oracle.rs"]
mod oracle;
#[path = "common/seed.rs"]
pub mod seed;

use common::*;
use oracle::assert_same;
use seed::prepare_setup;

const NOW: &str = "2026-11-20T09:00:00";
const PERSON: &str = "CANARY-PERSON-7Q";
const EMPLOYER: &str = "CANARY-EMPLOYER-3X";

fn owner() -> Home {
    prepare_setup(&Setup {
        id: "partb-scan",
        cli: &[],
        files: &[
            (".plaintext", ""),
            (
                "profile.yaml",
                "name: CANARY-PERSON-7Q\nemployer: CANARY-EMPLOYER-3X\n",
            ),
            ("out/draft.md", "nothing sensitive\n"),
        ],
    })
}

/// A draft outside the data root, in the home and in its snapshot.
fn draft(home: &Home, name: &str, text: &str) -> String {
    let snap = home.home.parent().unwrap().with_file_name("snap");
    for dir in [&home.home, &snap.join("home")] {
        std::fs::write(dir.join(name), text).unwrap();
    }
    format!("{}/{name}", home.home.display())
}

fn scan(home: &Home, files: &[&str], extra: &[&str], label: &str) {
    let mut args = vec!["privacy", "scan"];
    for file in files {
        args.extend(["--file", file]);
    }
    args.extend(extra);
    assert_same(home, &args, true, label);
}

#[test]
fn drafts_are_checked_as_python_checks_them() {
    strict(NOW);
    let home = owner();
    let spread = EMPLOYER
        .chars()
        .map(String::from)
        .collect::<Vec<_>>()
        .join(" ");
    let (first, rest) = EMPLOYER.split_at(4);
    let clean = draft(
        &home,
        "clean.md",
        "## Problem\n`scripts/doctor.sh` printed a fix line for a script that does not exist.\n",
    );
    scan(&home, &[&clean], &[], "a clean draft");
    for (name, text) in [
        (
            "term.md",
            format!("## Problem\nevidence collect failed for the {EMPLOYER} repo\n"),
        ),
        ("spread.md", format!("one line\n{spread}\n")),
        ("broken.md", format!("a\n{first}\n{rest}\n")),
        (
            "words.md",
            "careerbrew never reads `private/`.\nThe log was at /private/tmp/run.log.\n/private/var/folders/x\n(/private/etc/hosts)\nmyprivate/x\n".to_owned(),
        ),
    ] {
        let file = draft(&home, name, &text);
        scan(&home, &[&file], &[], name);
    }
    let paths = [
        "see ./private/day/log.md",
        "in ~/apps/careerbrew/private/out/a.md",
        "(private/profile.yaml)",
        "`private/work/x`",
        "<repo>/private/work/evidence.jsonl",
        "${CAREERBREW_HOME}/private/x",
        "/private/work/evidence.jsonl",
        "<repo>/private/tmp/x",
        "$HOME/private/var/x",
    ];
    let files: Vec<String> = paths
        .iter()
        .enumerate()
        .map(|(i, text)| draft(&home, &format!("path-{i}.md"), &format!("{text}\n")))
        .collect();
    for (file, text) in files.iter().zip(paths) {
        scan(&home, &[file], &[], text);
    }
    let root = draft(
        &home,
        "root.md",
        &format!("see {}/day/log.md\n", home.data.display()),
    );
    scan(
        &home,
        &[&files[2], &root],
        &[],
        "private path and data root",
    );
    let inside = format!("{}/out/draft.md", home.data.display());
    scan(&home, &[&inside], &[], "a file inside the data root");
    let title = draft(
        &home,
        "title.txt",
        &format!("checkup: {PERSON} sees a red gate\n"),
    );
    let body = draft(
        &home,
        "body.md",
        "## Problem\nThe gate failed at step lint.\n",
    );
    scan(&home, &[&title, &body], &[], "two drafts, one finding");
    scan(&home, &[&clean, &body], &[], "two clean drafts");
    let missing = format!("{}/nope.md", home.home.display());
    scan(&home, &[&missing], &[], "a missing draft");
    for flag in ["--staged", "--repo=."] {
        scan(&home, &[&clean], &[flag], flag);
    }
}

/// Hand-written: a recording cannot tell the terminal from the captured
/// output. The console script of the recorder also prints the two out of order.
#[test]
fn show_prints_the_match_to_the_terminal_only() {
    use std::io::Read;
    use std::os::unix::process::CommandExt;

    strict(NOW);
    let home = owner();
    let file = draft(&home, "shown.md", &format!("x\ny\nthe {EMPLOYER} repo\n"));
    let (mut screen, terminal) = terminal_pair();
    let mut command = std::process::Command::new(common::BIN);
    base(&mut command, &home);
    command
        .env("CAREERBREW_LLM", "off")
        .args(["privacy", "scan", "--file", &file, "--show"])
        .stdin(terminal.try_clone().unwrap())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    // SAFETY: only async-signal-safe calls, to make the synthetic terminal on
    // stdin the controlling one, so that `/dev/tty` opens it.
    unsafe {
        command.pre_exec(|| {
            if libc::setsid() < 0 || libc::ioctl(0, libc::TIOCSCTTY as _, 0) < 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let mut child = command.spawn().unwrap();
    drop(command);
    drop(terminal);
    let mut shown = String::new();
    if let Err(error) = screen.read_to_string(&mut shown) {
        assert_eq!(error.raw_os_error(), Some(libc::EIO));
    }
    let mut piped = String::new();
    child
        .stdout
        .take()
        .unwrap()
        .read_to_string(&mut piped)
        .unwrap();
    assert_eq!(child.wait().unwrap().code(), Some(1), "{piped}");
    assert_eq!(shown.trim_end(), format!("      line 3: {EMPLOYER}"));
    assert!(!piped.contains(EMPLOYER), "{piped}");
}
