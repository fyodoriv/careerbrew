//! `day start`, `run`, `check`, `end` and `suggest` in a home with a plugin,
//! against what the pinned Python prints, writes and logs for the same
//! synthetic home. Record `fixtures/day_plugin.json` again:
//! `the hosted oracle-drivers recording`.
mod common;
use serde_json::{json, Map, Value};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

const EVENTS: &[&str] = &[
    "day.inbox.suggest",
    "work.session",
    "workday.start",
    "workday.update",
    "workday.verify",
    "workday.question",
    "workday.end",
    "report.write",
    "cli.error",
];
const FIELDS: &[&str] = &[
    "event",
    "status",
    "source_kind",
    "checkouts",
    "traps",
    "signin",
    "command",
    "action",
    "changed",
    "needs_you",
    "error_class",
    "step_kind",
    "ok",
    "action",
    "ended",
    "stale",
];

fn str_of(value: &Value) -> &str {
    value.as_str().unwrap()
}

fn git(folder: &Path, home: &Path, args: &[&str]) -> String {
    let date = "2026-11-01T00:00:00+00:00";
    let out = Command::new("git")
        .args(args)
        .current_dir(folder)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", home)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_NAME", "fixture")
        .env("GIT_AUTHOR_EMAIL", "fixture@example.invalid")
        .env("GIT_AUTHOR_DATE", date)
        .env("GIT_COMMITTER_NAME", "fixture")
        .env("GIT_COMMITTER_EMAIL", "fixture@example.invalid")
        .env("GIT_COMMITTER_DATE", date)
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}");
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

/// The case's files, the plugin's source checkout and fixed stand-ins for
/// the tools the shell checks read.
fn home_of(case: &Value, base: &Path) -> PathBuf {
    let root = base.join("data");
    std::fs::create_dir_all(&root).unwrap();
    for (name, body) in case["files"].as_object().unwrap() {
        let path = root.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let body = str_of(body).replace("<base>", base.to_str().unwrap());
        std::fs::write(path, body).unwrap();
    }
    let source = base.join("src");
    git(&source, base, &["init", "-q", "-b", "main"]);
    git(&source, base, &["add", "-A"]);
    git(&source, base, &["commit", "-qm", "test: create fixture"]);
    std::fs::create_dir_all(base.join("bin")).unwrap();
    for (name, line) in [
        ("sed", "echo 'sed (GNU sed) 4.9'"),
        ("bash", "echo 5"),
        ("python3", "exit 0"),
    ] {
        let tool = base.join("bin").join(name);
        std::fs::write(&tool, format!("#!/bin/sh\n{line}\n")).unwrap();
        std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    root
}

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

fn native(root: &Path, base: &Path, case: &Value) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"));
    command
        .arg("day")
        .args(case["args"].as_array().unwrap().iter().map(str_of))
        .current_dir(repo())
        .env_clear()
        .env("PATH", format!("{}/bin:/usr/bin:/bin", base.display()))
        .env("HOME", base)
        .env("CAREERBREW_HOME", careerbrew_vault::test_home::marked(root))
        .env("CAREERBREW_KEY_FILE", base.join("backup.key"))
        .env("CAREERBREW_NOW", str_of(&case["now"]))
        .env("CAREERBREW_ENCRYPT", "off")
        .env("CAREERBREW_EVENTS", "on")
        .env("DO_NOT_TRACK", "1")
        .env("SHELL", "/bin/sh");
    command
}

/// The exit code and the text with all three streams on a pseudo-terminal.
fn on_terminal(mut command: Command) -> (Option<i32>, String) {
    use std::{fs::File, io::Read, os::fd::FromRawFd, ptr};
    let (mut master, mut slave) = (-1, -1);
    // SAFETY: both descriptors are writable. Request default terminal settings.
    let opened = unsafe {
        libc::openpty(
            &mut master,
            &mut slave,
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
        )
    };
    assert_eq!(opened, 0, "{}", std::io::Error::last_os_error());
    // SAFETY: openpty returned two fresh descriptors. Transfer each exactly once.
    let (mut reader, terminal) = unsafe { (File::from_raw_fd(master), File::from_raw_fd(slave)) };
    let mut child = command
        .stdin(terminal.try_clone().unwrap())
        .stdout(terminal.try_clone().unwrap())
        .stderr(terminal)
        .spawn()
        .unwrap();
    drop(command);
    let mut out = Vec::new();
    // Linux ends a PTY with EIO.
    let _ = reader.read_to_end(&mut out);
    let code = child.wait().unwrap().code();
    (code, String::from_utf8_lossy(&out).replace("\r\n", "\n"))
}

/// The record is older than #50, which changed two phrases of the contract.
fn before_session_contract(text: &str) -> String {
    // Intentional difference #3166. Only replay restores the two retired aliases.
    let text = text.replace(
        r#""arguments": {"work": "work-day""#,
        r#""arguments": {"setup": "corporate-setup", "corporate": "corporate-setup", "work": "work-day""#,
    );
    common::before_question_hours(&text)
    .replace("the batched ask (`careerbrew day question due`) holds every session's questions.", "the batched ask (`careerbrew day question recheck`) holds every session's questions.")
    .replace(
        " Work scope (`work_scope: own`): act only on issues and pull requests the user wrote or is assigned to, and draft only the reviews asked of them; show any other item and stop.",
        "",
    )
    .replace(
        "agent session `<emoji> <project>: <goal>`",
        "agent session `<emoji> <name>`",
    )
    .replace("<status and next step, then the Theory:, Metric:, Pivot:, Ambition:, Now: and Pivot reached: lines>", "<status and next step>")
}

fn masked(text: &str, base: &Path) -> String {
    let repo = repo();
    let commit = git(&repo, base, &["rev-parse", "--short=12", "HEAD"]);
    text.replace(repo.to_str().unwrap(), "<repo>")
        .replace(base.to_str().unwrap(), "<base>")
        .replace(&commit, "<commit>")
        .replace(&commit[..8], "<commit>")
}

/// Every file the command left in the data folder, but logs, locks and the
/// plugin's own.
/// `updated_at` is the wall clock, not `CAREERBREW_NOW`.
fn timeless(text: &str) -> String {
    let mut parts = text.split("\"updated_at\": \"");
    let mut out = parts.next().unwrap_or("").to_owned();
    for part in parts {
        let end = part.find('"').unwrap_or(0);
        out.push_str("\"updated_at\": \"<now>");
        out.push_str(&part[end..]);
    }
    out
}

fn written(root: &Path, base: &Path) -> Value {
    let mut out = Map::new();
    let mut dirs = vec![root.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            let name = path.strip_prefix(root).unwrap().to_str().unwrap();
            if name.starts_with("logs") || name.starts_with("plugins") {
                continue;
            }
            if path.is_dir() {
                dirs.push(path.clone());
            } else if !name.ends_with(".lock") {
                let text = std::fs::read_to_string(&path).unwrap();
                let mut text = timeless(&masked(&text, base));
                // #1: Python files have no schema stamp at the top level.
                if name.starts_with("day/work-2") {
                    for key in ["updated_at", "version"] {
                        let at = format!(",\n  \"{key}\": ");
                        if let Some(start) = text.find(&at) {
                            let line = start + at.len();
                            let end = line + text[line..].find([',', '\n']).unwrap();
                            text.replace_range(start..end, "");
                        }
                    }
                }
                out.insert(name.to_owned(), json!(text));
            }
        }
    }
    Value::Object(out)
}

fn events(root: &Path) -> Vec<Value> {
    let mut logs: Vec<PathBuf> = std::fs::read_dir(root.join("logs"))
        .map(|dir| dir.map(|entry| entry.unwrap().path()).collect())
        .unwrap_or_default();
    logs.sort();
    logs.iter()
        .filter(|path| path.extension().is_some_and(|e| e == "jsonl"))
        .flat_map(|path| {
            let text = std::fs::read_to_string(path).unwrap();
            text.lines()
                .map(|line| serde_json::from_str::<Value>(line).unwrap())
                .collect::<Vec<_>>()
        })
        .filter(|row| EVENTS.contains(&str_of(&row["event"])))
        .map(|row| {
            let kept: Map<String, Value> = FIELDS
                .iter()
                .filter_map(|key| Some(((*key).to_owned(), row.get(*key)?.clone())))
                .collect();
            Value::Object(kept)
        })
        .collect()
}

/// Every file of the data folder, with its bytes.
fn tree(root: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut out = Vec::new();
    let mut dirs = vec![root.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                dirs.push(path.clone());
                out.push((path, Vec::new()));
            } else {
                let bytes = std::fs::read(&path).unwrap();
                out.push((path, bytes));
            }
        }
    }
    out.sort();
    out
}

/// Changes one JSON file of a case.
fn patch(case: &mut Value, file: &str, change: impl FnOnce(&mut Value)) {
    let mut data: Value = serde_json::from_str(str_of(&case["files"][file])).unwrap();
    change(&mut data);
    case["files"][file] = json!(data.to_string());
}

/// One change to the served home that Python must answer.
fn hand_over(case: &mut Value, why: &str) {
    const LOCK: &str = "plugins.lock.json";
    const MANIFEST: &str = "plugins/demo/careerbrew-plugin.yaml";
    match why {
        "team settings" => {
            patch(case, MANIFEST, |m| {
                m["team_settings"] = json!("teams.yaml");
                m["settings_defaults"] = json!({"notify_min_priority": 5});
            });
            case["files"]["plugins/demo/teams.yaml"] = json!("example: {}\n");
        }
        "malformed plugin ladder" => {
            patch(case, MANIFEST, |m| {
                m["provides"]["ladders"] = json!("ladders/*.yaml")
            });
            case["files"]["plugins/demo/ladders/demo-eng.yaml"] =
                json!("id: demo-eng\nlevels: [one]\ncompetencies:\n- {id: review, name: Review, weight: 1, signals: {}, expect: {one: not numeric}}\n");
        }
        "relative checkout" => patch(case, LOCK, |l| {
            l["plugins"]["demo"]["local_path"] = json!("src")
        }),
        "other origin" => patch(case, LOCK, |l| {
            l["plugins"]["demo"]["origin"] = json!("plugin:other")
        }),
        "empty lock" => case["files"][LOCK] = json!("{}"),
        "linked home" => {}
        other => panic!("unknown case {other}"),
    }
}

#[test]
fn a_plugin_home_that_python_must_answer_exits_64_and_writes_nothing() {
    const PLAN: &[&str] = &["start", "run", "check", "end", "update"];
    let table: &[(&str, &[&str])] = &[
        ("team settings", &["end"]),
        ("malformed plugin ladder", &["end"]),
        ("relative checkout", &["start", "run"]),
        ("other origin", PLAN),
        ("empty lock", PLAN),
        ("linked home", PLAN),
    ];
    let record: Value = serde_json::from_str(include_str!("fixtures/day_plugin.json")).unwrap();
    let mut failed = Vec::new();
    for (why, commands) in table {
        for name in *commands {
            let cases = record["cases"].as_array().unwrap();
            let found = cases.iter().find(|c| c["name"] == *name).unwrap();
            let mut case = found.clone();
            hand_over(&mut case, why);
            let temp = tempfile::tempdir().unwrap();
            let base = temp.path().canonicalize().unwrap();
            let mut root = home_of(&case, &base);
            let data = root.clone();
            if *why == "linked home" {
                root = base.join("linked");
                std::os::unix::fs::symlink(&data, &root).unwrap();
            }
            let before = tree(&data);
            let out = native(&root, &base, &case).output().unwrap();
            if out.status.code() != Some(64) || !out.stdout.is_empty() || tree(&data) != before {
                failed.push(format!("{why}: {}: {:?}", case["args"], out.status.code()));
            }
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

#[test]
fn day_commands_in_a_plugin_home_are_native_and_match_python() {
    let record: Value = serde_json::from_str(include_str!("fixtures/day_plugin.json")).unwrap();
    let cases = record["cases"].as_array().unwrap();
    assert!(!cases.is_empty());
    let mut failed = Vec::new();
    for case in cases {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().canonicalize().unwrap();
        let root = home_of(case, &base);
        for step in case["before"].as_array().into_iter().flatten() {
            let mut earlier = case.clone();
            earlier["args"] = step.clone();
            let out = native(&root, &base, &earlier).output().unwrap();
            assert!(
                out.status.success(),
                "{} before {step}: {out:?}",
                str_of(&case["name"])
            );
        }
        if let Some([name, old, new]) = case["edit"].as_array().map(Vec::as_slice) {
            let path = root.join(str_of(name));
            let text = std::fs::read_to_string(&path).unwrap();
            assert_eq!(text.matches(str_of(old)).count(), 1, "{}", case["name"]);
            std::fs::write(path, text.replace(str_of(old), str_of(new))).unwrap();
        }
        let mut command = native(&root, &base, case);
        let (code, stdout, stderr) = if case["terminal"] == json!(true) {
            let (code, text) = on_terminal(command);
            (code, text, String::new())
        } else {
            let out = command.output().unwrap();
            (
                out.status.code(),
                String::from_utf8_lossy(&out.stdout).into_owned(),
                String::from_utf8_lossy(&out.stderr).into_owned(),
            )
        };
        let got = json!({
            "code": code,
            "stdout": before_session_contract(&masked(&stdout, &base)),
            "written": written(&root, &base),
            "events": events(&root),
        });
        let want = json!({
            "code": case["code"],
            "stdout": case["stdout"],
            "written": case["written"],
            "events": case["events"],
        });
        if got != want {
            failed.push(format!(
                "{}\n got: {got}\nwant: {want}\nerr: {stderr}",
                str_of(&case["name"])
            ));
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n\n"));
}

/// The recorded case of this name, its home on disk.
fn served(name: &str, change: impl FnOnce(&mut Value)) -> (tempfile::TempDir, PathBuf, Value) {
    let record: Value = serde_json::from_str(include_str!("fixtures/day_plugin.json")).unwrap();
    let cases = record["cases"].as_array().unwrap();
    let mut case = cases.iter().find(|c| c["name"] == name).unwrap().clone();
    change(&mut case);
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    home_of(&case, &base);
    (temp, base, case)
}

/// Puts the plugin's source checkout one commit behind its upstream and
/// returns the checkout's commit.
fn behind(base: &Path) -> String {
    let source = base.join("src");
    git(base, base, &["clone", "-q", "src", "upstream"]);
    let upstream = base.join("upstream");
    std::fs::write(upstream.join("NEWS.md"), "news\n").unwrap();
    git(&upstream, base, &["add", "-A"]);
    git(&upstream, base, &["commit", "-qm", "test: move upstream"]);
    let url = upstream.display().to_string();
    git(&source, base, &["remote", "add", "origin", &url]);
    git(&source, base, &["fetch", "-q", "origin"]);
    git(&source, base, &["branch", "-q", "-u", "origin/main"]);
    git(&source, base, &["rev-parse", "HEAD"])
}

#[test]
fn the_next_plan_uses_the_fast_forwarded_plugin_checkout() {
    let (_temp, base, mut case) = served("start", |case| {
        let files = case["files"].as_object_mut().unwrap();
        files.retain(|name, _| !name.starts_with("plugins"));
        files.insert(
            "../src/careerbrew-plugin.yaml".into(),
            json!("name: demo\nversion: '1'\nwork_steps: [/old-step]\n"),
        );
    });
    let root = base.join("data");
    let source = base.join("src");
    let plugin = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"))
            .env_clear()
            .env("HOME", &base)
            .env("PATH", "/usr/bin:/bin")
            .env(
                "CAREERBREW_HOME",
                careerbrew_vault::test_home::marked(&root),
            )
            .env("CAREERBREW_KEY_FILE", base.join("backup.key"))
            .env("CAREERBREW_ENCRYPT", "off")
            .env("DO_NOT_TRACK", "1")
            .arg("plugin")
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
    };
    plugin(&["add", source.to_str().unwrap()]);
    let before = behind(&base);
    let upstream = base.join("upstream");
    std::fs::write(
        upstream.join("careerbrew-plugin.yaml"),
        "name: demo\nversion: '2'\nwork_steps: [/new-step]\n",
    )
    .unwrap();
    git(
        &upstream,
        &base,
        &["commit", "-qam", "test: replace the work step"],
    );
    let after = git(&upstream, &base, &["rev-parse", "HEAD"]);
    assert_ne!(before, after);
    let start = native(&root, &base, &case).output().unwrap();
    assert!(start.status.success(), "{start:?}");
    assert_eq!(git(&source, &base, &["rev-parse", "HEAD"]), after);
    plugin(&["refresh"]);
    case["args"] = json!(["run", "--json"]);
    let run = native(&root, &base, &case).output().unwrap();
    assert!(run.status.success(), "{run:?}");
    let plan: Value = serde_json::from_slice(&run.stdout).unwrap();
    let steps: Vec<_> = plan["steps"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|s| s["from"] == "plugin:demo")
        .map(|s| str_of(&s["step"]))
        .collect();
    assert_eq!(steps, ["/new-step"]);
}

#[test]
fn day_start_names_the_plugin_refresh_after_a_plugin_folder_moved() {
    let (_temp, base, case) = served("start", |_| {});
    let before = behind(&base);
    let out = native(&base.join("data"), &base, &case).output().unwrap();
    assert_eq!(out.status.code(), Some(0));
    assert_ne!(
        git(&base.join("src"), &base, &["rev-parse", "HEAD"]),
        before
    );
    let text = String::from_utf8_lossy(&out.stdout);
    let line = "  a plugin's folder moved: careerbrew plugin refresh installs the new version\n";
    assert!(text.contains(line), "{text}");
}

/// Python skips a symbolic link in an installed `/work` folder, so the start
/// serves it, the checkout moves and its result is kept.
#[test]
fn day_start_skips_a_link_in_an_installed_work_copy() {
    let (_temp, base, case) = served("start", |_| {});
    let before = behind(&base);
    let copy = base.join(".claude/commands/work");
    std::fs::create_dir_all(&copy).unwrap();
    std::os::unix::fs::symlink(base.join("src"), copy.join("linked")).unwrap();
    report_for(&base, &copy);
    let out = native(&base.join("data"), &base, &case).output().unwrap();
    assert_eq!(out.status.code(), Some(0));
    assert_ne!(
        git(&base.join("src"), &base, &["rev-parse", "HEAD"]),
        before
    );
}

/// A stand-in `agentbrew` that reports `copy` as the installed `/work`.
fn report_for(base: &Path, copy: &Path) {
    let source = repo().join("commands/work.md").canonicalize().unwrap();
    let report = json!({"version": 1, "commands": [{"sourcePath": source, "targets": [
        {"agent": "claude-code", "ready": true, "status": "ready", "path": copy}
    ]}]});
    let tool = base.join("bin/agentbrew");
    std::fs::write(&tool, format!("#!/bin/sh\nprintf '%s\\n' '{report}'\n")).unwrap();
    std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// The step list is read again after the refresh, so a skill that the refresh
/// brought is not saved as unresolved.
#[test]
fn day_start_reads_a_step_that_the_refresh_brought() {
    let (_temp, base, mut case) = served("start-json", |case| {
        case["files"]["settings.yaml"] =
            json!("timezone: Etc/UTC\nwork_checkouts: ['~/.claude']\nwork_steps: [/demo-new]\n");
    });
    case["args"] = json!(["start", "--json"]);
    // The owner's skills folder is a checkout one commit behind.
    let upstream = base.join("skills-upstream");
    std::fs::create_dir_all(&upstream).unwrap();
    git(&upstream, &base, &["init", "-q", "-b", "main"]);
    std::fs::write(upstream.join("README.md"), "skills\n").unwrap();
    git(&upstream, &base, &["add", "-A"]);
    git(&upstream, &base, &["commit", "-qm", "test: create skills"]);
    let url = upstream.display().to_string();
    git(&base, &base, &["clone", "-q", &url, ".claude"]);
    let skill = upstream.join("skills/demo-new");
    std::fs::create_dir_all(&skill).unwrap();
    std::fs::write(
        skill.join("SKILL.md"),
        "---\ndescription: New.\n---\nDo it.\n",
    )
    .unwrap();
    git(&upstream, &base, &["add", "-A"]);
    git(&upstream, &base, &["commit", "-qm", "test: add the skill"]);
    let out = native(&base.join("data"), &base, &case).output().unwrap();
    assert_eq!(out.status.code(), Some(0));
    assert!(base.join(".claude/skills/demo-new/SKILL.md").is_file());
    let got: Value = serde_json::from_slice(&out.stdout).unwrap();
    let rows = got["preflight"].as_array().unwrap();
    let files = rows.iter().find(|r| r["check"] == "step-files").unwrap();
    assert_eq!(files["ok"], json!(true), "{files}");
}

/// A plugin added without `--allow-exec` runs no recheck command: the
/// question stays open and the marker file is not made.
#[test]
fn day_start_runs_no_recheck_of_a_plugin_without_allow_exec() {
    let (_temp, base, case) = served("start-plugin-recheck", |_| {});
    let out = native(&base.join("data"), &base, &case).output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert!(!base.join("marker").exists());
    let text = std::fs::read_to_string(base.join("data/day/work-2026-11-04.json")).unwrap();
    let day: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(day["questions"][0]["closed"], json!(""));
    let got: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert!(got.to_string().contains("--allow-exec"), "{got}");
}

/// A terminal shows the missing paths, so the JSON text passes the terms.
#[test]
fn day_check_json_hides_a_sensitive_term_in_a_finding() {
    let (_temp, base, case) = served("check-json", |case| {
        case["files"]["plugins/demo/terms.txt"] = json!("acmeterm\ndemo-missing\n");
    });
    let (_, text) = on_terminal(native(&base.join("data"), &base, &case));
    assert!(text.contains("[REDACTED]"), "{text}");
    assert!(!text.contains("demo-missing"), "{text}");
    serde_json::from_str::<Value>(&text).unwrap();
}

/// A step the plugin dropped, a stale instruction path and a missing verify
/// file show before dispatch; the check passes once they and the host are fixed.
#[test]
fn day_check_reports_a_dropped_step_and_a_stale_path_until_fixed() {
    let (_temp, base, case) = served("check", |case| {
        let files = case["files"].as_object_mut().unwrap();
        files.remove("plugins/demo/skills/demo-mail/SKILL.md");
        files.remove("plugins/demo/skills/demo-notes/SKILL.md");
        let manifest = concat!(
            r#"{"name": "demo", "version": "1", "sensitive_terms": "terms.txt", "#,
            r#""provides": {"skills": "skills"}, "work_steps": "#,
            r#"[{"step": "/planned", "verify": "test -e ~/example-check"}]}"#
        );
        files.insert(
            "plugins/demo/careerbrew-plugin.yaml".into(),
            json!(manifest),
        );
        files.insert(
            "plugins/demo/skills/planned/SKILL.md".into(),
            json!("---\ndescription: Planned.\n---\nRead `~/example-resource.md` first.\n"),
        );
        files.insert(
            "../src/Agentfile.yaml".into(),
            json!("workSteps: [/planned, /omitted]\n"),
        );
    });
    std::fs::create_dir_all(base.join(".codex")).unwrap();
    let copy = base.join("installed-work.md");
    std::fs::write(&copy, "Synthetic wrapper for /work.\n").unwrap();
    let host = |ready: bool, status: &str| {
        let source = repo().join("commands/work.md").canonicalize().unwrap();
        let report = json!({"version": 1, "commands": [{"sourcePath": source, "targets": [
            {"agent": "codex", "ready": ready, "status": status, "path": copy}
        ]}]});
        let tool = base.join("bin/agentbrew");
        std::fs::write(&tool, format!("#!/bin/sh\nprintf '%s\\n' '{report}'\n")).unwrap();
        std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();
    };
    host(false, "kept");
    let data = base.join("data");

    let mut restricted = case.clone();
    restricted["args"] = json!(["check", "--json"]);
    let out = native(&data, &base, &restricted).output().unwrap();
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    let got: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(got["ready"], json!([]));
    assert_eq!(got["checked"], json!(0));
    let text = got.to_string();
    for hidden in ["/omitted", "example-resource.md", "example-check"] {
        assert!(!text.contains(hidden), "{text}");
    }

    let (code, text) = on_terminal(native(&data, &base, &case));
    assert_eq!(code, Some(1), "{text}");
    for shown in [
        "/omitted",
        "~/example-resource.md",
        "~/example-check",
        "installed-command",
    ] {
        assert!(text.contains(shown), "{shown}: {text}");
    }

    std::fs::write(base.join("src/Agentfile.yaml"), "workSteps: [/planned]\n").unwrap();
    std::fs::write(base.join("example-resource.md"), "").unwrap();
    std::fs::write(base.join("example-check"), "").unwrap();
    let (code, text) = on_terminal(native(&data, &base, &case));
    assert_eq!(code, Some(1), "{text}");
    host(true, "ready");
    let (code, text) = on_terminal(native(&data, &base, &case));
    assert_eq!(code, Some(0), "{text}");
}
