//! Story discovery, isolated homes and process contracts for the browser suite.
#[path = "support/browser.rs"]
mod browser;
use browser::{command, root, run};
use regex::Regex;
use std::{
    collections::HashSet,
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::Command,
};

fn tracked(pattern: &str) -> Vec<(String, String)> {
    let out = Command::new("git")
        .current_dir(root())
        .args(["ls-files", "-z", "--", pattern])
        .output()
        .unwrap();
    assert!(out.status.success());
    String::from_utf8(out.stdout)
        .unwrap()
        .split_terminator('\0')
        .map(|file| {
            let path = root().join(file);
            (
                path.file_name().unwrap().to_str().unwrap().to_owned(),
                fs::read_to_string(path).unwrap(),
            )
        })
        .collect()
}

const SHARDS: [(&str, &str); 2] = [
    ("us-72-every-control.sh", "1/2"),
    ("us-72-more-controls.sh", "2/2"),
];
const COUNT: &str = r#"total="$(unset CAREERBREW_HOME CAREERBREW_PUBLIC_CARDS; pw_total e2e)""#;
const RECEIPTS: &str = r#"browser_shard_receipts "$out""#;

fn discovery(shard: &str) -> String {
    format!(
        r#"env -u CAREERBREW_HOME -u CAREERBREW_PUBLIC_CARDS PLAYWRIGHT_JSON_OUTPUT_FILE="$SCRATCH/discovery.json" npx playwright test --shard={shard} --list --reporter=json >/dev/null || fail "machine-readable test discovery""#
    )
}
fn execution(shard: &str) -> String {
    format!(
        r#"out="$(env -u CAREERBREW_HOME -u CAREERBREW_PUBLIC_CARDS PLAYWRIGHT_JSON_OUTPUT_FILE="$SCRATCH/execution.json" npx playwright test --shard={shard} --reporter=line,json 2>&1)" || {{ echo "$out"; fail "browser suite shard {shard}"; }}"#
    )
}

fn valid_discovery(text: &str, shard: &str) -> bool {
    let active = text
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.starts_with('#'));
    let direct: Vec<_> = active
        .clone()
        .filter(|s| s.contains("playwright test") && s.contains("--list"))
        .collect();
    let count = |line: &str| active.clone().filter(|s| *s == line).count();
    direct == [discovery(shard)]
        && count(&execution(shard)) == 1
        && count(COUNT) == usize::from(shard == "1/2")
        && count(RECEIPTS) == 1
}

#[test]
fn only_complete_receipt_discovery_can_list_without_pw_total() {
    for (_, shard) in SHARDS {
        let discover = discovery(shard);
        let execute = execution(shard);
        let good = [
            discover.as_str(),
            execute.as_str(),
            if shard == "1/2" { COUNT } else { "" },
            RECEIPTS,
        ]
        .join("\n");
        assert!(valid_discovery(&good, shard));
        for invalid in [
            format!("{good}\n{discover}"),
            format!("{good}\n{COUNT}"),
            good.replace(" --list", " -g subset --list"),
            good.replace(&execute, &execute.replacen(shard, "3/3", 1)),
            good.replace(RECEIPTS, &format!("# {RECEIPTS}")),
            good.replace(RECEIPTS, &format!("echo {RECEIPTS}")),
        ] {
            assert!(!valid_discovery(&invalid, shard));
        }
        if shard == "1/2" {
            assert!(!valid_discovery(
                &good.replace(COUNT, &format!("# {COUNT}")),
                shard
            ));
            assert!(!valid_discovery(
                &good.replace("pw_total e2e", "pw_total e2e -g subset"),
                shard
            ));
        }
    }
}

#[test]
fn story_runs_cover_the_suite_and_start_with_isolated_seeds() {
    let writes = Regex::new(r#"(^|[\s(;&|"])(cb|\S*careerbrew) "#).unwrap();
    let grep = Regex::new(r#"(?:-g|--grep)[ =](?:"([^"]*)"|'([^']*)'|(\S+))"#).unwrap();
    let spec = Regex::new(r"e2e/([\w.-]+\.spec\.ts)").unwrap();
    let starts = Regex::new(r"(?m)^browser_story\b").unwrap();
    let mut whole = HashSet::new();
    let mut feedback = false;
    let mut week = false;
    for (story, text) in tracked("tests/e2e/us-*.sh") {
        let receipt = SHARDS.iter().find(|(name, _)| *name == story);
        if let Some((_, shard)) = receipt {
            assert!(valid_discovery(&text, shard), "{story}");
        }
        let mut wrote = false;
        for (n, line) in text.lines().enumerate() {
            if line.trim_start().starts_with('#') {
                continue;
            }
            if let Some((_, args)) = line.split_once("playwright test") {
                assert!(
                    !wrote || line.contains("-u CAREERBREW_HOME"),
                    "{story}:{}",
                    n + 1
                );
                assert!(
                    receipt.is_some() || !line.contains("--list"),
                    "{story}:{}",
                    n + 1
                );
                let pattern = grep.captures(args).map(|m| {
                    let s = m.iter().skip(1).flatten().next().unwrap().as_str();
                    regex::RegexBuilder::new(s)
                        .case_insensitive(true)
                        .build()
                        .unwrap()
                });
                let files: Vec<_> = spec.captures_iter(args).map(|c| c[1].to_owned()).collect();
                if pattern.is_none() && files.is_empty() {
                    whole.insert(story.clone());
                    assert!(
                        starts.is_match(&text) && text.contains("-u CAREERBREW_HOME"),
                        "{story}"
                    );
                }
                feedback |= story == "us-58-action-feedback.sh"
                    && pattern.is_none()
                    && files == ["feedback.spec.ts", "blocks.spec.ts"];
                week |= story == "us-36-plan-ahead.sh"
                    && pattern.is_some_and(|p| p.as_str() == "Week plans ahead");
            }
            wrote |= writes.is_match(line);
        }
    }
    assert!(feedback && week);
    for (name, _) in SHARDS {
        assert!(whole.contains(name), "{name}");
    }
    assert!(include_str!("../../tests/e2e/us-75-visual-stories.sh").contains("pw_total "));
}

#[test]
fn every_control_names_a_literal_or_generated_browser_test() {
    let calls = Regex::new(r"(?m)^\s*test\(").unwrap();
    // Match the closing quote of each title without relying on backreferences.
    let titles = Regex::new(r#"(?m)^\s*test\((?:"(.+?)"|'(.+?)'|\x60(.+?)\x60)\s*,"#).unwrap();
    let slot = Regex::new(r"\$\{[^}]*\}").unwrap();
    let mut literal = HashSet::new();
    let mut loops = Vec::new();
    let mut names = Vec::new();
    for (file, text) in tracked("web/e2e/*.spec.ts") {
        assert!(
            !text.contains("test.describe("),
            "{file}: include describe titles in matching"
        );
        assert_eq!(
            titles.find_iter(&text).count(),
            calls.find_iter(&text).count(),
            "{file}"
        );
        for m in titles.captures_iter(&text) {
            let title = m.iter().skip(1).flatten().next().unwrap().as_str();
            names.push(format!("{file} {}", slot.replace_all(title, "0")));
            let name = format!("{file} › {title}");
            if m.get(3).is_some() && name.contains("${") {
                let parts = slot
                    .split(&name)
                    .map(regex::escape)
                    .collect::<Vec<_>>()
                    .join("[^›]+");
                loops.push(Regex::new(&format!("^{parts}$")).unwrap());
            } else {
                literal.insert(name);
            }
        }
    }
    assert!(names.len() >= 35);
    assert!(names.iter().any(|s| s
        == "app.spec.ts at 0 px every view fits its width without sideways scrolling (issue #67)"));
    let generated = |name: &str| loops.iter().any(|pattern| pattern.is_match(name));
    let retry="blocks.spec.ts › Today: loading label at once, an error with Retry, the last data on a reload, gaps between cards";
    assert!(
        !literal.contains(retry) && generated(retry) && !generated(&retry.replace("Retry", "Undo"))
    );
    assert!(literal.contains("inputs.spec.ts › Week: a new task's hours and due date reach the planner, and Add task waits for a title"));
    let coverage: serde_json::Value =
        serde_json::from_str(include_str!("../../web/e2e/controls.json")).unwrap();
    let controls = coverage["controls"].as_object().unwrap();
    assert!(controls.len() > 50);
    let patterns = coverage["generated"].as_array().unwrap();
    for row in patterns {
        Regex::new(row["match"].as_str().unwrap()).unwrap();
        assert!(!row["why"].as_str().unwrap().is_empty());
    }
    for item in controls
        .values()
        .chain(patterns.iter().map(|row| &row["test"]))
    {
        let title = item.as_str().unwrap();
        assert!(literal.contains(title) || generated(title), "{title}");
    }
}

fn stub(path: &Path, body: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, format!("#!/bin/sh\nset -eu\n{body}\n")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

fn library(dir: &Path, body: &str) -> Command {
    let mut cmd = command(dir, "/bin/bash");
    cmd.args(["-c", &format!("source tests/e2e/lib.sh\n{body}")]);
    cmd
}

#[test]
fn expect_tests_accepts_a_result_after_the_server_prefix() {
    let tmp = tempfile::tempdir().unwrap();
    let output = "test first ... ok\ncareerbrew serve: test some_suite::some_case ... ok\nremaining diagnostic";
    let (out, _) = run(
        library(
            tmp.path(),
            r#"expect_tests "$results" first some_case; echo OK"#,
        )
        .env("results", output),
        10,
        0,
    );
    assert_eq!(out.trim(), "OK");
}

#[test]
fn expect_tests_rejects_nonpasses_and_prints_the_whole_output() {
    for line in [
        "test result: ok. 0 passed; 0 failed",
        "test some_suite::some_case ... FAILED",
        "careerbrew serve: test some_suite::some_case ... FAILED",
        "test some_suite::some_case_extra ... ok",
        "test some_suite::extra_some_case ... ok",
        "test some_suite::some_case ... ignored",
        "test some_suite::some_case ... ok later",
        "contest some_suite::some_case ... ok",
        "expected test some_suite::some_case ... ok",
    ] {
        let tmp = tempfile::tempdir().unwrap();
        let output = format!("test first ... ok\n{line}\nlast diagnostic");
        let (out, err) = run(
            library(
                tmp.path(),
                r#"expect_tests "$results" first some_case; echo MISSED"#,
            )
            .env("results", &output),
            10,
            1,
        );
        assert!(!out.contains("MISSED"), "{line}");
        assert!(err.contains(&output), "{err}");
        assert!(err.contains("FAIL: test some_case did not pass"), "{err}");
    }
}

#[test]
fn early_matches_in_large_output_survive_pipefail() {
    let tmp = tempfile::tempdir().unwrap();
    let big = r#"big="needle"$'\n'"$(seq 400000)""#;
    let (out, _) = run(
        &mut library(
            tmp.path(),
            &format!("{big}\nexpect \"$big\" needle 'early needle'; echo OK"),
        ),
        60,
        0,
    );
    assert_eq!(out.trim(), "OK");
    let (out, err) = run(
        &mut library(
            tmp.path(),
            &format!("{big}\nrefute \"$big\" needle 'early needle'; echo MISSED"),
        ),
        60,
        1,
    );
    assert!(err[err.len().saturating_sub(300)..].contains("FAIL: early needle (found: needle)"));
    assert!(!out.contains("MISSED"));
}

/// The helper itself must run the check: a call of it proves nothing.
#[test]
fn shard_receipts_fail_on_reports_that_do_not_match() {
    let tmp = tempfile::tempdir().unwrap();
    for (executed, code) in [("listed", 0), ("other", 1)] {
        let body = format!(
            r#"xtask_tool() {{ printf '%s\n' '{xtask}'; }}
printf '%s' '{{"errors":[],"suites":[{{"specs":[{{"id":"listed","tests":[{{"projectId":"chromium","expectedStatus":"passed"}}]}}],"suites":[]}}]}}' > "$SCRATCH/discovery.json"
printf '%s' '{{"errors":[],"suites":[{{"specs":[{{"id":"{executed}","tests":[{{"projectId":"chromium","expectedStatus":"passed","status":"expected","results":[{{"status":"passed","retry":0}}]}}]}}],"suites":[]}}]}}' > "$SCRATCH/execution.json"
browser_shard_receipts ""
echo PASSED"#,
            xtask = env!("CARGO_BIN_EXE_careerbrew-xtask"),
        );
        let (out, err) = run(&mut library(tmp.path(), &body), 60, code);
        assert_eq!(out.contains("PASSED"), code == 0, "{executed}: {out}{err}");
        if code != 0 {
            assert!(
                err.contains("FAIL: each discovered browser test passed once"),
                "{err}"
            );
        }
    }
}

#[test]
fn a_relative_target_folder_is_read_from_the_repo_root() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    stub(&dir.join("fake/cargo"), "exit 0");
    stub(&dir.join("built/debug/tool"), "exit 0");
    let (out, _) = run(
        &mut library(
            dir,
            r#"ROOT="$TMPDIR"
export PATH="$TMPDIR/fake:$PATH" CARGO_TARGET_DIR=built
cd /
xtask_tool tool"#,
        ),
        60,
        0,
    );
    assert_eq!(out, format!("{}/built/debug/tool\n", dir.display()));
}

#[test]
fn a_story_cannot_hide_an_interpreter_start_by_ignoring_its_status() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    fs::write(dir.join(".e2e-runner"), "").unwrap();
    let mut cmd = library(
        dir,
        r#"for tool in python python3 uv uvx; do
  [ "$(command -v "$tool")" = "$SCRATCH/bin/$tool" ] || exit 1
  "$tool" || true
done"#,
    );
    run(cmd.arg("us-00-probe.sh").env("E2E_LOGS", dir), 10, 0);
    let log = fs::read_to_string(dir.join("us-00-probe.handovers")).unwrap();
    assert_eq!(
        log,
        "python\tdirect start\npython3\tdirect start\nuv\tdirect start\nuvx\tdirect start\n"
    );
}

#[test]
fn only_exercise_stories_can_run_the_exact_isolated_grader() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    fs::create_dir_all(dir.join("tests/e2e")).unwrap();
    fs::copy(
        root().join("tests/e2e/lib.sh"),
        dir.join("tests/e2e/lib.sh"),
    )
    .unwrap();
    fs::write(dir.join(".e2e-runner"), "").unwrap();
    fs::create_dir_all(dir.join("crates/exercises/src")).unwrap();
    fs::write(dir.join("crates/exercises/src/harness.txt"), "fixture\n").unwrap();
    // A fresh checkout has no interpreter. Give the same repair for
    // standalone stories and scripts/e2e.sh before any story work starts.
    let setup = "python3 -m venv --copies .venv && .venv/bin/python -I -m pip install --isolated --only-binary=:all: --no-deps --require-hashes -r config/exercise-grader.txt";
    for story in [
        "us-45-teacher.sh",
        "us-46-exercises.sh",
        "us-49-mistakes.sh",
        "us-72-every-control.sh",
    ] {
        for runner in [false, true] {
            let mut cmd = library(dir, "echo started");
            cmd.current_dir(dir).arg(story);
            if runner {
                cmd.env("E2E_LOGS", dir);
            }
            let (out, err) = run(&mut cmd, 10, 1);
            assert!(out.is_empty());
            assert!(err.lines().any(|line| line == setup), "{story}: {err}");
        }
    }
    run(
        library(dir, ":")
            .current_dir(dir)
            .arg("us-00-other.sh")
            .env("E2E_LOGS", dir),
        10,
        0,
    );
    stub(&dir.join(".venv/bin/python"), "echo graded");
    let mut direct = library(
        dir,
        r#"env -i PATH="$PATH" python3 -I -c $'fixture\n'
[ "$(command -v python3)" = "$SCRATCH/bin/python3" ]
code=0
python3 -I -c '' || code=$?
[ "$code" = 127 ]"#,
    );
    let (out, _) = run(direct.current_dir(dir).arg("us-46-exercises.sh"), 10, 0);
    assert_eq!(out, "graded\n");
    for (story, allowed) in [("us-46-exercises", true), ("us-00-other", false)] {
        let mut cmd = library(
            dir,
            r#"env -i PATH="$PATH" python3 -I -c $'fixture\n' || :
env -i PATH="$PATH" python3 -I -m ruff check --no-cache --select E,F,B,SIM,C4 --ignore E501 --output-format json - || :
python3 -I -c fixture || :
python3 -I -m ruff check - || :"#,
        );
        let (out, _) = run(
            cmd.current_dir(dir)
                .arg(format!("{story}.sh"))
                .env("E2E_LOGS", dir),
            10,
            0,
        );
        assert_eq!(out, if allowed { "graded\ngraded\n" } else { "" });
        let log = fs::read_to_string(dir.join(format!("{story}.handovers"))).unwrap();
        assert_eq!(
            log,
            "python3\tdirect start\n".repeat(if allowed { 2 } else { 4 })
        );
    }
}

#[test]
fn browser_story_reuses_only_a_current_release() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    stub(
        &dir.join("target/release/careerbrew-native"),
        "echo release",
    );
    stub(
        &dir.join("scripts/build-native.sh"),
        r#"[ "$1" = --check-source ] && [ -f current ]"#,
    );
    stub(&dir.join("fake/cargo"), r#"echo "$*" >> builds"#);
    for tool in ["live-health-fixture", "web-seed", "web-component"] {
        stub(&dir.join("built/debug").join(tool), "exit 0");
    }
    stub(&dir.join("built/debug/story-data"), "echo 8123");
    fs::write(
        dir.join("target/release/careerbrew-native.key"),
        "synthetic",
    )
    .unwrap();
    for current in [true, false] {
        if current {
            fs::write(dir.join("current"), "").unwrap();
        } else {
            fs::remove_file(dir.join("current")).unwrap();
        }
        let (_, err) = run(
            &mut library(
                dir,
                r#"
ROOT="$TMPDIR"
NATIVE="$ROOT/target/release/careerbrew-native"
export PATH="$TMPDIR/fake:$PATH" CARGO_TARGET_DIR="$TMPDIR/built"
browser_story
if [ -f "$ROOT/current" ]; then
  cmp "$NATIVE.key" "$(dirname "$CAREERBREW_WEB_SEED_BIN")/careerbrew-native.key"
fi
"#,
            ),
            60,
            0,
        );
        let builds = fs::read_to_string(dir.join("builds")).unwrap();
        assert_eq!(builds.contains("--bin careerbrew-native"), !current);
        assert_eq!(err.contains("using current release CLI"), current);
    }
}

#[test]
fn story_cache_and_cli_home_are_in_scratch() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    stub(
        &dir.join("target/release/careerbrew-native"),
        r#"echo "$HOME""#,
    );
    stub(&dir.join("fake/cargo"), "exit 0");
    stub(&dir.join("built/debug/live-health-fixture"), "exit 0");
    stub(&dir.join("built/debug/story-data"), "echo 8123");
    stub(&dir.join("built/debug/web-seed"), "exit 0");
    let (out, _) = run(
        &mut library(
            dir,
            r#"
NATIVE="$TMPDIR/absent"
export PATH="$TMPDIR/fake:$PATH" CARGO_TARGET_DIR="$TMPDIR/built" CAREERBREW_NATIVE=off
browser_story
printf "%s\n%s\n" "${PWTEST_CACHE_DIR:-}" "$SCRATCH"
env | sed -n 's/^CAREERBREW_LIVE_HEALTH_BIN=//p'
env | sed -n 's/^CAREERBREW_WEB_SEED_BIN=//p'
ROOT="$TMPDIR"
NATIVE="$ROOT/target/release/careerbrew-native"
export HOME=synthetic-browser-home
client_home="$(cb where)"
[ "$client_home" = "$SCRATCH/client-home" ] && [ "$HOME" = synthetic-browser-home ]"#,
        ),
        60,
        0,
    );
    let lines: Vec<_> = out.lines().collect();
    assert_eq!(lines.len(), 4, "{out}");
    assert_eq!(lines[3], dir.join("built/debug/web-seed").to_str().unwrap());
    assert!(lines[0].starts_with(&format!("{}/", lines[1])));
    // The story builds the helper before Playwright starts its 180 s clock (#2003).
    let helper = dir.join("built/debug/live-health-fixture");
    assert_eq!(lines[2], helper.to_str().unwrap());
}

/// Another story's compile holds cargo's build lock for minutes, longer than Playwright waits for a server (#2003).
#[test]
fn a_story_with_a_built_health_helper_starts_it_without_cargo() {
    let config = fs::read_to_string(root().join("web/playwright.config.ts")).unwrap();
    let server = Regex::new(r"command: '([^'\n]*live-health-fixture[^'\n]*)'")
        .unwrap()
        .captures(&config)
        .expect("the health helper is a web server of the browser suite")[1]
        .to_owned();
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    // a space in the path, because the command must quote it
    let ready = dir.join("ready made/helper");
    stub(&ready, "echo ready-made");
    stub(&dir.join("fake/cargo"), "echo cargo-ran >&2");
    stub(&dir.join("built/debug/live-health-fixture"), "echo built");
    let start = |helper: Option<&Path>| {
        let mut cmd = command(dir, "/bin/sh");
        cmd.current_dir(root().join("web"))
            .args(["-c", &server])
            .env(
                "PATH",
                format!("{}:/usr/bin:/bin", dir.join("fake").display()),
            )
            .env("CARGO_TARGET_DIR", dir.join("built"));
        if let Some(helper) = helper {
            cmd.env("CAREERBREW_LIVE_HEALTH_BIN", helper);
        }
        run(&mut cmd, 60, 0)
    };
    let (out, err) = start(Some(&ready));
    assert_eq!((out.trim(), err.trim()), ("ready-made", ""));
    // a direct `npx playwright test` still builds the helper itself
    let (out, err) = start(None);
    assert_eq!((out.trim(), err.trim()), ("built", "cargo-ran"));
}

/// The same wait hit the seed of the two US-59 servers (#2025).
#[test]
fn a_story_with_a_built_pm_seed_starts_it_without_cargo() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let ready = dir.join("ready made/seed");
    stub(&ready, r#"echo "ready-made $*""#);
    stub(&dir.join("fake/cargo"), "echo cargo-ran >&2");
    stub(&dir.join("built/debug/pm-cut-seed"), r#"echo "built $*""#);
    let line = Regex::new(r"command: '([^'\n]*pm-cut-seed[^'\n]*)' \+ port,").unwrap();
    for name in ["pm-cut", "pm-layout"] {
        let config =
            fs::read_to_string(root().join(format!("web/playwright.{name}.config.ts"))).unwrap();
        let server = line
            .captures(&config)
            .unwrap_or_else(|| panic!("{name} starts pm-cut-seed"))[1]
            .to_owned();
        let start = |seed: Option<&Path>| {
            let mut cmd = command(dir, "/bin/sh");
            cmd.current_dir(root().join("web"))
                .args(["-c", &format!("{server}8123")])
                .env(
                    "PATH",
                    format!("{}:/usr/bin:/bin", dir.join("fake").display()),
                )
                .env("CARGO_TARGET_DIR", dir.join("built"));
            if let Some(seed) = seed {
                cmd.env("CAREERBREW_PM_CUT_SEED_BIN", seed);
            }
            run(&mut cmd, 60, 0)
        };
        let (out, err) = start(Some(&ready));
        assert_eq!((out.trim(), err.trim()), ("ready-made 8123", ""), "{name}");
        // a direct `npx playwright test` still builds the seed itself
        let (out, err) = start(None);
        assert_eq!(
            (out.trim(), err.trim()),
            ("built 8123", "cargo-ran"),
            "{name}"
        );
    }
    let story = fs::read_to_string(root().join("tests/e2e/us-59-pm-update.sh")).unwrap();
    let built = story
        .find(r#"CAREERBREW_PM_CUT_SEED_BIN="$(built_tool careerbrew-day pm-cut-seed)""#)
        .expect("US-59 builds the seed");
    let served = story.find("--config playwright.pm-cut.config.ts").unwrap();
    assert!(built < served, "the build comes before Playwright");
}

fn cache_entries(dir: &Path, entries: &mut Vec<PathBuf>) {
    for file in fs::read_dir(dir).unwrap() {
        let file = file.unwrap();
        if file.file_type().unwrap().is_dir() {
            cache_entries(&file.path(), entries);
        } else if file
            .file_name()
            .to_str()
            .unwrap()
            .ends_with("_us24daynextspec.js")
        {
            entries.push(file.path());
        }
    }
}

#[test]
fn missing_visual_spec_in_compile_cache_is_named() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let cache = dir.join("cache");
    let count = |code| {
        let mut cmd = library(
            dir,
            r#"cd "$ROOT/web"
total="$(pw_total visual -c playwright.visual.config.ts)"
echo "total=$total""#,
        );
        run(
            cmd.env("PWTEST_CACHE_DIR", &cache)
                .env("CAREERBREW_E2E_OUT", dir.join("out"))
                .env("npm_config_offline", "true"),
            180,
            code,
        )
    };
    let (out, _) = count(0);
    let total = out.trim().strip_prefix("total=").unwrap();
    assert!(total.chars().all(|c| c.is_ascii_digit()) && total.parse::<u32>().unwrap() >= 90);
    let mut entries = Vec::new();
    cache_entries(&cache, &mut entries);
    assert_eq!(entries.len(), 1);
    fs::write(&entries[0], "").unwrap();
    let (_, err) = count(1);
    assert!(err.contains("FAIL: Playwright lists a test from every spec file in visual/ (none from: us-24-day-next.spec.ts)")&&err.contains("Total: "));
}

fn fixture(dir: &Path, name: &str) -> Command {
    let story = dir.join("story-source");
    let scripts = story.join("tests/e2e");
    stub(
        &story.join("target/release/careerbrew-native"),
        "echo synthetic",
    );
    for path in [".venv/bin", "scripts", "evals", "tests/e2e"] {
        fs::create_dir_all(story.join(path)).unwrap();
    }
    for file in ["lib.sh", name] {
        fs::copy(root().join("tests/e2e").join(file), scripts.join(file)).unwrap();
    }
    let owner = dir.join("pretend-owner");
    let bin = owner.join("bin");
    stub(&bin.join("careerbrew"), "echo pretend-owner");
    let mut cmd = command(dir, "/bin/bash");
    cmd.current_dir(&story)
        .env("HOME", &owner)
        .env("CAREERBREW_BIN_DIR", &bin)
        .env("PATH", format!("{}:/usr/bin:/bin", bin.display()));
    cmd
}

#[test]
fn cold_setup_can_read_the_build_key_in_a_fresh_checkout() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let mut cmd = fixture(dir, "us-01-setup.sh");
    let source = dir.join("story-source");
    let receipt = dir.join("version-receipt");
    for file in [
        "scripts/setup.sh",
        "scripts/install-launcher.sh",
        "scripts/telemetry-install.sh",
        "scripts/input-key.sh",
        "scripts/checksum.sh",
    ] {
        fs::copy(root().join(file), source.join(file)).unwrap();
    }
    // Run setup and the launcher installer from the clone. Stand in for the
    // toolchain and doctor so this control needs no network or real build.
    fs::write(source.join("Cargo.toml"), "[workspace]\n").unwrap();
    stub(
        &source.join("scripts/rust-readiness.sh"),
        r#"rust_readiness() { RUST_READY_BIN="$PWD/scripts"; }"#,
    );
    stub(&source.join("scripts/cargo"), r#"[ "$1" = fetch ]"#);
    stub(
        &source.join("scripts/build-native.sh"),
        r#"[ "$SETUP_SKIP_DEPS" = 0 ]
[ ! -e local-only ]
[ -d .git ]
[ ! -e .venv ]
[ ! -e "$HOME/.local/bin/careerbrew" ]
git rev-parse --verify HEAD
key=$(bash scripts/input-key.sh scripts/setup.sh)
[ "${#key}" = 16 ]
mkdir -p target/release
cp scripts/native-fixture target/release/careerbrew-native"#,
    );
    stub(
        &source.join("scripts/native-fixture"),
        // The installer probes the binary directly. Only the installed
        // launcher sets the checkout root and earns the receipt.
        r#"if [ "$1" = --version ] && [ -n "${CAREERBREW_NATIVE_REPO:-}" ]; then
  [ "$HOME" -ef "$CAREERBREW_NATIVE_REPO/client-home" ]
  echo native > "$SETUP_RECEIPT"
fi"#,
    );
    stub(
        &source.join("scripts/doctor.sh"),
        r#"[ "$(command -v careerbrew)" = "$HOME/.local/bin/careerbrew" ]
echo 'doctor: all checks passed'"#,
    );
    for args in [
        &["init", "-q", "--template="][..],
        &["add", "Cargo.toml", "scripts", "tests"],
        &["commit", "-qm", "fixture"],
    ] {
        run(
            command(dir, "git")
                .current_dir(&source)
                .args([
                    "-c",
                    "user.name=Example",
                    "-c",
                    "user.email=test@example.com",
                ])
                .args(args),
            10,
            0,
        );
    }
    fs::write(source.join("local-only"), "").unwrap();
    run(
        cmd.arg("tests/e2e/us-01-setup.sh")
            .env("E2E_COLD", "1")
            .env("SETUP_RECEIPT", &receipt),
        20,
        0,
    );
    assert_eq!(fs::read_to_string(receipt).unwrap(), "native\n");
}

#[test]
fn setup_installs_its_own_launcher_in_an_empty_client_home() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let mut cmd = fixture(dir, "us-01-setup.sh");
    let owner = dir.join("pretend-owner");
    let launcher = owner.join("bin/careerbrew");
    let before = fs::read(&launcher).unwrap();
    let receipt = dir.join("setup-receipt");
    stub(
        &dir.join("story-source/scripts/setup.sh"),
        r#"mkdir -p .metrics "$CAREERBREW_BIN_DIR"
preseeded=no
for p in "$HOME/.claude" "$HOME/.codex" "$HOME/.config/agentbrew/state.yaml"; do
  [ ! -e "$p" ] || preseeded=yes
done
printf '#!/bin/sh\necho copied-launcher\n' > "$CAREERBREW_BIN_DIR/careerbrew"
chmod +x "$CAREERBREW_BIN_DIR/careerbrew"
printf '%s\n' "$HOME" "$CAREERBREW_BIN_DIR" "$(command -v careerbrew)" "$preseeded" > "$SETUP_RECEIPT"
echo 'doctor: all checks passed'"#,
    );
    run(
        cmd.arg("tests/e2e/us-01-setup.sh")
            .env("SETUP_RECEIPT", &receipt),
        20,
        0,
    );
    assert_eq!(before, fs::read(launcher).unwrap());
    let text = fs::read_to_string(receipt).unwrap();
    let fields: Vec<_> = text.lines().collect();
    assert_eq!(fields.len(), 4);
    let home = Path::new(fields[0]);
    let bin = Path::new(fields[1]);
    assert_ne!(home, owner);
    assert!(bin.starts_with(home));
    assert_eq!(Path::new(fields[2]), bin.join("careerbrew"));
    assert_eq!(fields[3], "no");
}

#[test]
fn seeder_and_server_share_a_child_home_and_leave_parent_settings_alone() {
    for explicit in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let mut cmd = fixture(dir, "web-seed-and-serve.sh");
        let owner = dir.join("pretend-owner");
        let receipt = dir.join("server-receipt");
        let child = if explicit {
            dir.join("declared-client")
        } else {
            dir.join("browser-data/client-home")
        };
        if explicit {
            cmd.env("CAREERBREW_CLIENT_HOME", &child);
        }
        let configs = ["CAREERBREW_CLAUDE_CONFIG", "CAREERBREW_CODEX_CONFIG"].map(|key| {
            let file = owner.join(key);
            fs::write(&file, "owner sentinel").unwrap();
            cmd.env(key, &file);
            file
        });
        stub(&dir.join("pretend-owner/bin/cargo"), "exit 0");
        // The seed program and the release server each write where they run.
        for file in ["target/release/careerbrew-native", "target/debug/web-seed"] {
            stub(
                &dir.join("story-source").join(file),
                r#"printf '%s\n' "$HOME" "$CAREERBREW_CLAUDE_CONFIG" "$CAREERBREW_CODEX_CONFIG" >> "$SERVER_RECEIPT""#,
            );
        }
        fs::create_dir(dir.join("browser-data")).unwrap();
        fs::write(dir.join("browser-data/.records.careerbrew-test-owner"), "").unwrap();
        let (out, _) = run(
            cmd.env("CAREERBREW_HOME", dir.join("browser-data/records"))
                .env("SERVER_RECEIPT", &receipt)
                .args([
                    "-ec",
                    r#"bash tests/e2e/web-seed-and-serve.sh 8799
printf '%s\n' "$HOME" "$CAREERBREW_CLAUDE_CONFIG" "$CAREERBREW_CODEX_CONFIG""#,
                ]),
            20,
            0,
        );
        let text = fs::read_to_string(receipt).unwrap();
        let paths: Vec<_> = text.lines().map(Path::new).collect();
        assert_eq!(paths.len(), 6);
        for record in paths.as_chunks::<3>().0 {
            assert_eq!(record[0], child);
            assert!(record[1..].iter().all(|p| p.starts_with(&child)));
        }
        assert_eq!(
            out.lines().map(Path::new).collect::<Vec<_>>(),
            [&owner, &configs[0], &configs[1]]
        );
        for file in configs {
            assert_eq!(fs::read_to_string(file).unwrap(), "owner sentinel");
        }
    }
}

#[test]
fn failed_story_stages_keep_both_streams_and_exit_status() {
    for (name, stage) in [
        ("us-01-setup.sh", "setup"),
        ("us-27-stories-skills.sh", "checker"),
        ("us-27-stories-skills.sh", "evals"),
        ("us-34-skill-practice.sh", "evals"),
    ] {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let mut cmd = fixture(dir, name);
        let source = dir.join("story-source");
        let failed = "echo synthetic-child-stdout\necho synthetic-child-stderr >&2\nexit 7";
        for file in ["scripts/setup.sh", "evals/run.sh"] {
            stub(&source.join(file), failed);
        }
        let checker = if stage == "checker" {
            failed
        } else {
            "echo '0 problem(s) job helper=1 job search=1'"
        };
        stub(&dir.join("pretend-owner/bin/cargo"), "exit 0");
        for file in [".venv/bin/python", "target/debug/check-stories"] {
            stub(&source.join(file), checker);
        }
        let (out, err) = run(cmd.arg(source.join("tests/e2e").join(name)), 20, 7);
        let text = out + &err;
        assert!(
            text.contains("synthetic-child-stdout") && text.contains("synthetic-child-stderr"),
            "{name} {stage}"
        );
    }
}

#[test]
fn seeded_launcher_honors_each_backend() {
    for backend in ["native", "standalone"] {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let mut cmd = fixture(dir, "web-seed-and-serve.sh");
        stub(
            &dir.join("story-source/target/release/careerbrew-native"),
            r#"[ "$*" = "serve --port 8799" ] && [ "$CAREERBREW_NATIVE_PYTHON" = off ] && echo standalone"#,
        );
        // The native front: it must get the port without a forwarding handler.
        let front = dir.join("prebuilt/web-component");
        stub(
            &front,
            r#"case "$*" in "serve --port 8799 --dist "*) echo native ;; esac"#,
        );
        // The prebuilt seed: with it the launcher runs no cargo, and this PATH has none.
        let seed = dir.join("prebuilt/web-seed");
        stub(&seed, "exit 0");
        let (out, _) = run(
            cmd.env_remove("CAREERBREW_HOME")
                .env("PATH", "/usr/bin:/bin")
                .env("CAREERBREW_WEB_SEED_BIN", &seed)
                .env("CAREERBREW_E2E_WEB_SERVER", backend)
                .env("CAREERBREW_WEB_BIN", &front)
                .env("CAREERBREW_SERVE_TOKEN", "synthetic-test-only")
                .args(["tests/e2e/web-seed-and-serve.sh", "8799"]),
            10,
            0,
        );
        assert_eq!(out.trim(), backend);
    }
}
