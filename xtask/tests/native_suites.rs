//! scripts/native-suites.sh (docs/ci.md, "Run only some suites"): synthetic suites and changes.
use std::{fs, path::Path, process::Command};

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap()
}

fn git(repo: &Path, args: &[&str]) {
    let out = Command::new("git")
        .current_dir(repo)
        .args([
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@localhost",
            "-c",
            "commit.gpgSign=false",
            "-c",
            "core.hooksPath=/dev/null",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
}

fn write(repo: &Path, path: &str, body: &str) {
    let path = repo.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, body).unwrap();
}

fn repo() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path();
    git(repo, &["init", "-q"]);
    let script = fs::read_to_string(root().join("scripts/native-suites.sh")).unwrap();
    write(repo, "scripts/native-suites.sh", &script);
    for (path, body) in [
        ("crates/cbcli/tests/parity.rs", "// docs/read.md\n"),
        ("crates/cbcli/tests/step_demo.rs", "mod oracle;\n"),
        ("crates/cbcli/tests/step_demo_extra.rs", "mod oracle;\n"),
        ("crates/cbcli/tests/step_plain.rs", "mod common;\n"),
        ("crates/cbcli/src/steps/demo.rs", "\n"),
        ("crates/cbcli/src/steps/tested.rs", "#[cfg(test)]\n"),
        ("crates/cbcli/src/steps/alone.rs", "\n"),
        ("crates/cbcli/src/steps/lent.rs", "\n"),
        ("crates/cbcli/src/steps/listed.rs", "\n"),
        ("crates/cbcli/tests/step_lent.rs", "mod oracle;\n"),
        ("crates/cbcli/tests/step_listed.rs", "mod oracle;\n"),
        (
            "crates/cbcli/src/user.rs",
            "use super::{\n    listed, Ctx};\nfn f() { lent::g() }\n// demo::g\n",
        ),
    ] {
        write(repo, path, body);
    }
    git(repo, &["add", "."]);
    git(repo, &["commit", "-qm", "base"]);
    git(repo, &["branch", "base"]);
    dir
}

fn script(repo: &Path, args: &[&str]) -> (Option<i32>, String, String) {
    let out = Command::new("bash")
        .arg("scripts/native-suites.sh")
        .args(args)
        .current_dir(repo)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .output()
        .unwrap();
    (
        out.status.code(),
        String::from_utf8(out.stdout).unwrap().trim().to_owned(),
        String::from_utf8(out.stderr).unwrap(),
    )
}

#[test]
fn a_wrong_name_fails_with_near_names_and_no_name_never_passes() {
    let repo = repo();
    let repo = repo.path();
    assert_eq!(script(repo, &["check", "step_demo parity"]).0, Some(0));
    for args in [
        &["check"][..],
        &["check", "  "],
        &["check", "parity\nparity"],
    ] {
        assert_eq!(script(repo, args).0, Some(2), "{args:?}");
    }
    let (code, _, error) = script(repo, &["check", "parity step_dmeo"]);
    assert_eq!(code, Some(2));
    assert!(
        error.starts_with("No test program 'step_dmeo'") && error.contains(": step_demo "),
        "{error}"
    );
    for name in ["../parity", "step_demo.rs", "*"] {
        assert_eq!(script(repo, &["check", name]).0, Some(2), "{name}");
    }
}

#[test]
fn replay_gets_only_the_named_suites_with_recorded_answers() {
    let repo = repo();
    let repo = repo.path();
    assert_eq!(
        script(repo, &["replay", "step_plain step_demo parity"]).1,
        "step_demo"
    );
    assert_eq!(
        script(repo, &["replay", "parity"]),
        (Some(0), String::new(), String::new())
    );
}

#[test]
fn source_changes_add_the_suites_that_read_the_tree_also_from_a_subfolder() {
    let repo = repo();
    let repo = repo.path();
    for name in ["repository_contracts", "step_one_reader"] {
        write(repo, &format!("crates/cbcli/tests/{name}.rs"), "");
    }
    git(repo, &["add", "."]);
    git(repo, &["commit", "-qm", "tree suites"]);
    git(repo, &["branch", "-f", "base"]);
    write(repo, "xtask/src/lib.rs", "\n");
    assert_eq!(
        script(repo, &["changed", "base"]).1,
        "repository_contracts step_one_reader"
    );
    write(repo, "crates/cbcli/src/steps/demo.rs", "// changed\n");
    let out = Command::new("bash")
        .args(["../../scripts/native-suites.sh", "changed", "base"])
        .current_dir(repo.join("crates/cbcli"))
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8_lossy(&out.stdout).trim(),
        "repository_contracts step_demo step_demo_extra step_one_reader"
    );
}

#[test]
fn changed_files_name_their_suites_and_shared_code_names_quick() {
    for (paths, expected) in [
        (&[][..], "none"),
        (&["crates/cbcli/tests/parity.rs"], "parity"),
        (
            &["crates/cbcli/tests/common/oracle/step_demo.json"],
            "step_demo",
        ),
        (
            &["crates/cbcli/src/steps/demo.rs"],
            "step_demo step_demo_extra",
        ),
        (
            &[
                "docs/other.md",
                "xtask/src/lib.rs",
                ".github/workflows/x.yml",
            ],
            "none",
        ),
        (&["docs/read.md"], "quick"),
        (&["crates/cbcli/src/steps/tested.rs"], "quick"),
        (&["crates/cbcli/src/steps/alone.rs"], "quick"),
        (&["crates/cbcli/src/steps/lent.rs"], "quick"),
        (&["crates/cbcli/src/steps/listed.rs"], "quick"),
        (&["xtask/src/other.rs"], "none"),
        (&[".gitignore"], "none"),
        (&["crates/cbcli/tests/common/oracle.rs"], "quick"),
        (
            &["crates/day/src/lib.rs", "crates/cbcli/tests/parity.rs"],
            "quick",
        ),
    ] {
        for commit in [false, true] {
            let repo = repo();
            let repo = repo.path();
            for path in paths {
                let old = fs::read_to_string(repo.join(path)).unwrap_or_default();
                write(repo, path, &format!("{old}// changed\n"));
            }
            if commit && !paths.is_empty() {
                git(repo, &["add", "."]);
                git(repo, &["commit", "-qm", "change"]);
            }
            let (code, out, error) = script(repo, &["changed", "base"]);
            assert_eq!(
                (code, out.as_str()),
                (Some(0), expected),
                "{paths:?} {error}"
            );
        }
    }
}

fn pr_line(repo: &Path, body: &str) -> (Option<i32>, String, String) {
    let out = Command::new("bash")
        .args(["scripts/native-suites.sh", "pr-line"])
        .current_dir(repo)
        .env("PR_BODY", body)
        .output()
        .unwrap();
    (
        out.status.code(),
        String::from_utf8(out.stdout).unwrap().trim().to_owned(),
        String::from_utf8(out.stderr).unwrap(),
    )
}

#[test]
fn the_pull_request_line_names_up_to_five_suites_and_no_line_names_none() {
    let repo = repo();
    let repo = repo.path();
    for body in ["", "## Summary\n\nRun no Suites: here.", "  Suites: parity"] {
        assert_eq!(pr_line(repo, body), (Some(0), String::new(), String::new()));
    }
    // A text written on the web has CRLF lines.
    let (status, names, _) = pr_line(repo, "## Summary é\r\nSuites: step_demo  parity\r\nmore");
    assert_eq!((status, names.as_str()), (Some(0), "step_demo parity"));
}

#[test]
fn five_names_pass_and_recorded_lists_the_suites_with_answers() {
    let repo = repo();
    let repo = repo.path();
    let five = "parity step_demo step_demo_extra step_plain step_lent";
    let (status, names, _) = pr_line(repo, &format!("Suites: {five}"));
    assert_eq!((status, names.as_str()), (Some(0), five));
    let (status, names, _) = script(repo, &["recorded"]);
    assert_eq!(status, Some(0));
    assert_eq!(
        names.lines().collect::<Vec<_>>(),
        ["step_demo", "step_demo_extra", "step_lent", "step_listed"]
    );
}

#[test]
fn a_bad_pull_request_line_fails_and_runs_nothing_from_the_text() {
    let repo = repo();
    let repo = repo.path();
    for (body, reason) in [
        ("Suites:", "Name at least one suite"),
        ("Suites: parity nope", "No test program 'nope'"),
        ("Suites: $(touch${IFS}ran)", "No test program"),
        ("Suites: parity; touch ran", "No test program"),
        ("Suites: ../parity", "No test program '../parity'"),
        (
            "Suites: parity\nSuites: parity",
            "Keep one \"Suites:\" line",
        ),
        (
            "Suites: parity parity parity parity parity parity",
            "Name at most five suites",
        ),
    ] {
        let (status, names, error) = pr_line(repo, body);
        assert_eq!((status, names.as_str()), (Some(2), ""), "{body}");
        assert!(error.contains(reason), "{body}: {error}");
    }
    assert!(!repo.join("ran").exists());
}

#[test]
fn run_finds_the_group_of_a_suite_and_refuses_a_name_that_tests_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path();
    let text = fs::read_to_string(root().join("scripts/native-suites.sh")).unwrap();
    write(repo, "scripts/native-suites.sh", &text);
    write(repo, "crates/cbcli/tests/alone.rs", "");
    write(repo, "crates/cbcli/tests/grouped.rs", "mod oracle;\n");
    write(
        repo,
        "crates/cbcli/tests/groups/replay_01.rs",
        "#![allow(clippy::duplicate_mod)]\n\n#[path = \"../grouped.rs\"]\nmod grouped;\n",
    );
    write(
        repo,
        "crates/cbcli/Cargo.toml",
        "# native-cli-1\n[[test]]\nname = \"alone\"\npath = \"tests/alone.rs\"\n\n\
         # native-cli-replay\n[[test]]\nname = \"replay_01\"\npath = \"tests/groups/replay_01.rs\"\n",
    );
    // This stand-in writes down its arguments. It passes no test for `none`.
    write(
        repo,
        "bin/cargo",
        "#!/usr/bin/env bash\necho \"$*\" >> calls.txt\n\
         [[ $* == *none ]] && count=0 || count=2\necho \"test result: ok. $count passed\"\n",
    );
    fs::set_permissions(
        repo.join("bin/cargo"),
        std::os::unix::fs::PermissionsExt::from_mode(0o755),
    )
    .unwrap();
    let path = format!(
        "{}:{}",
        repo.join("bin").display(),
        std::env::var("PATH").unwrap()
    );
    let run = |names: &[&str]| {
        let _ = fs::remove_file(repo.join("calls.txt"));
        let out = Command::new("bash")
            .args(["scripts/native-suites.sh", "run"])
            .args(names)
            .current_dir(repo)
            .env("PATH", &path)
            .output()
            .unwrap();
        let calls = fs::read_to_string(repo.join("calls.txt")).unwrap_or_default();
        (out.status.code(), calls)
    };
    let call = |rest: &str| format!("test --locked -p careerbrew-cli --test {rest}\n");
    assert_eq!(
        run(&["alone", "grouped", "grouped::a_case", "alone::a_case"]),
        (
            Some(0),
            [
                "alone --",
                "replay_01 -- grouped::",
                "replay_01 -- grouped::a_case",
                "alone -- a_case"
            ]
            .map(call)
            .concat()
        )
    );
    assert_eq!(run(&["grouped::none", "alone"]).0, Some(1));
    assert_eq!(run(&["replay_01"]), (Some(2), String::new()));
    assert_eq!(run(&[]), (Some(2), String::new()));
}

/// A suite can move into a group. A story that still names it as a target then
/// fails late, in the slow browser part, so this test names it early.
#[test]
fn every_story_names_a_real_suite() {
    let manifest = fs::read_to_string(root().join("crates/cbcli/Cargo.toml")).unwrap();
    let mut lines = manifest.lines();
    let mut targets = Vec::new();
    while let Some(line) = lines.next() {
        if line == "[[test]]" {
            let name = lines.next().unwrap();
            targets.push(name.split('"').nth(1).unwrap().to_owned());
        }
    }
    let word = |text: &str| -> String {
        text.trim_start_matches(['"', '\''])
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
            .collect()
    };
    let (mut wrong, mut named) = (Vec::new(), 0);
    for entry in fs::read_dir(root().join("tests/e2e")).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|kind| kind != "sh") {
            continue;
        }
        let story = path.file_name().unwrap().to_string_lossy().into_owned();
        // A list of suites can go on in the next line.
        let text = fs::read_to_string(&path).unwrap().replace("\\\n", " ");
        for command in text.split(['\n', ';', '&', '|']) {
            if command.contains("-p careerbrew-cli") {
                for name in command.split("--test ").skip(1).map(word) {
                    named += 1;
                    if !targets.contains(&name) {
                        wrong.push(format!("{story}: no test target {name}"));
                    }
                }
            }
            if let Some((_, suites)) = command.split_once("native-suites.sh run ") {
                for name in suites
                    .split_whitespace()
                    .take_while(|name| *name != "2>")
                    .map(word)
                {
                    if name.is_empty() || name == "2" {
                        break;
                    }
                    named += 1;
                    let file = root().join(format!("crates/cbcli/tests/{name}.rs"));
                    if !file.is_file() {
                        wrong.push(format!("{story}: no suite {name}"));
                    }
                }
            }
        }
    }
    assert!(named > 20, "only {named} suites found");
    assert!(wrong.is_empty(), "{wrong:#?}");
}

const SLOW: [&str; 9] = [
    "broken_inputs",
    "checkout_without_src",
    "checkup_refresh",
    "cli_orders",
    "python_need",
    "ready_program",
    "rows_2075_teach_drills",
    "rows_2088_work_lanes",
    "teach_flow",
];
const TEACH: [&str; 3] = [
    "rows_2075_teach_drills",
    "rows_2088_work_lanes",
    "teach_flow",
];

/// The synthetic repository with the real slow list and an empty program for each of its suites.
fn slow_repo() -> tempfile::TempDir {
    let dir = repo();
    let repo = dir.path();
    let list = fs::read_to_string(root().join("config/slow-suites.tsv")).unwrap();
    write(repo, "config/slow-suites.tsv", &list);
    for suite in SLOW {
        write(repo, &format!("crates/cbcli/tests/{suite}.rs"), "");
    }
    git(repo, &["add", "."]);
    git(repo, &["commit", "-qm", "slow suites"]);
    git(repo, &["branch", "-f", "base"]);
    dir
}

fn every_suite(repo: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(repo.join("crates/cbcli/tests"))
        .unwrap()
        .filter_map(|entry| {
            let name = entry.unwrap().file_name().into_string().unwrap();
            name.strip_suffix(".rs").map(str::to_owned)
        })
        .collect();
    names.sort();
    names
}

#[test]
fn a_quick_run_adds_a_slow_suite_only_for_its_owner_files() {
    let steps = "crates/cbcli/src/steps";
    for (path, kept) in [
        ("crates/day/src/lib.rs".to_owned(), &[][..]),
        ("crates/teacher/src/lib.rs".to_owned(), &TEACH[..]),
        (format!("{steps}/rust19_strategy.rs"), &TEACH[..]),
        (format!("{steps}/rust28b2_indie.rs"), &TEACH[..]),
        (
            "crates/cbcli/src/args.rs".to_owned(),
            &["cli_orders", "python_need"][..],
        ),
        (
            "crates/setup/src/lib.rs".to_owned(),
            &["checkout_without_src", "ready_program"][..],
        ),
        ("scripts/checkup.sh".to_owned(), &["checkup_refresh"][..]),
        (
            "crates/cbcli/tests/common/oracle/cli_orders.json".to_owned(),
            &["cli_orders"][..],
        ),
        (format!("{steps}/watch_loop.rs"), &["broken_inputs"][..]),
        (
            "crates/cbcli/tests/teach_flow.rs".to_owned(),
            &["teach_flow"][..],
        ),
    ] {
        let repo = slow_repo();
        let repo = repo.path();
        write(repo, &path, "// changed\n");
        let (code, out, error) = script(repo, &["quick", "base"]);
        assert_eq!(code, Some(0), "{path} {error}");
        let skipped: Vec<&str> = SLOW.into_iter().filter(|s| !kept.contains(s)).collect();
        let expected: Vec<String> = every_suite(repo)
            .into_iter()
            .filter(|s| !skipped.contains(&s.as_str()))
            .collect();
        assert_eq!(
            out.split(' ').collect::<Vec<_>>(),
            expected,
            "{path} {error}"
        );
        // Each skipped suite is named; a suite that runs is not.
        let line = error
            .lines()
            .find(|l| l.starts_with("Skipped slow suites:"));
        let mut named: Vec<&str> = line.unwrap().split(' ').skip(3).collect();
        named.sort_unstable();
        assert_eq!(named, skipped, "{path}");
    }
}

#[test]
fn an_unknown_base_or_a_damaged_slow_list_runs_every_suite() {
    let run = |list: Option<&str>, base: &str| {
        let repo = slow_repo();
        let repo = repo.path();
        match list {
            Some("") => fs::remove_file(repo.join("config/slow-suites.tsv")).unwrap(),
            Some(list) => write(repo, "config/slow-suites.tsv", list),
            None => {}
        }
        let (code, out, error) = script(repo, &["quick", base]);
        assert_eq!(code, Some(0), "{list:?} {error}");
        assert_eq!(
            out.split(' ').collect::<Vec<_>>(),
            every_suite(repo),
            "{list:?} {error}"
        );
        assert!(!error.contains("Skipped"), "{list:?} {error}");
        assert!(error.contains("running every suite"), "{list:?} {error}");
    };
    run(None, "no-such-base");
    let good = "teach_flow\t130\tcrates/teacher/*\n";
    for bad in [
        String::new(),
        "# only a comment\n".to_owned(),
        format!("{good}cli_orders\t389\n"),
        format!("{good}cli_orders 389 crates/x\n"),
        format!("{good}cli_orders\tslow\tcrates/x\n"),
        format!("{good}no_such_suite\t1\tcrates/x\n"),
        format!("{good}{good}"),
    ] {
        run(Some(&bad), "base");
    }
}

#[test]
fn every_slow_row_names_a_real_suite_and_patterns_that_match() {
    // bash matches the patterns here as it does in the script.
    let check = r#"
set -f
files=$(git ls-files)
while IFS=$'\t' read -r suite seconds patterns; do
    [[ $suite != \#* ]] || continue
    echo "$suite"
    [[ -f crates/cbcli/tests/$suite.rs ]] || echo "no suite $suite"
    for pattern in $patterns; do
        found=
        while IFS= read -r file; do
            [[ $file != $pattern ]] || { found=1; break; }
        done <<< "$files"
        [[ $found ]] || echo "no file for $suite: $pattern"
    done
done < config/slow-suites.tsv
"#;
    let out = Command::new("bash")
        .args(["-c", check])
        .current_dir(root())
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    let text = String::from_utf8(out.stdout).unwrap();
    let mut rows: Vec<&str> = text.lines().collect();
    rows.sort_unstable();
    assert_eq!(rows, SLOW);
}
