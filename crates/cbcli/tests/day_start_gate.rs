//! `day start --gate` (#54): it fast-forwards only the clean checkouts, runs
//! the sync command, names each failed part, and recalls the last work day.
//! Git and the sync program are fakes, one of them slow.
mod common;

use common::*;
use std::path::{Path, PathBuf};
use std::time::Instant;

const NOW: &str = "2026-11-20T09:00:00";

/// Logs each call as `<checkout> <args>`. The checkout's `mode` file picks
/// its state.
const GIT: &str = r#"repo=$2; shift 2
mode=; [ -f "$repo/mode" ] && read -r mode < "$repo/mode"
echo "${repo##*/} $*" >> "$HOME/git.log"
case "$*" in
"status "*) if [ "$mode" = dirty ]; then echo ' M notes.md'; fi ;;
"symbolic-ref --quiet --short HEAD") if [ "$mode" = branch ]; then echo topic; else echo main; fi ;;
"symbolic-ref --quiet --short refs/remotes/origin/HEAD") if [ "$mode" = nohead ]; then exit 1; fi; echo origin/main ;;
"fetch "*) if [ "$mode" = slow ]; then exec /bin/sleep 20; fi ;;
"rev-list "*) case "$mode" in ahead) echo '1 0' ;; current) echo '0 0' ;; *) echo '0 2' ;; esac ;;
"merge --ff-only --no-overwrite-ignore --quiet @{u}") ;;
*) exit 9 ;;
esac"#;

fn home(id: &'static str) -> Home {
    let mut h = prepare_setup(&Setup {
        id,
        cli: &[],
        files: &[(".plaintext", "")],
    });
    fake_tools(
        &mut h,
        &[
            ("git", GIT),
            (
                "careerbrew",
                "echo \"$*\" >> \"$HOME/launcher.log\"\nif [ -f \"$HOME/slow-launcher\" ]; then exec /bin/sleep 20; fi",
            ),
            ("good-sync", "exit 0"),
            (
                "loud-status",
                "echo synthetic-secret-out; echo synthetic-secret-err >&2; exit 3",
            ),
            ("bad-sync", "echo 'no network' >&2; exit 3"),
            (
                "slow-sync",
                "( /bin/sleep 3; : > \"$HOME/late\" ) &\nexec /bin/sleep 20",
            ),
        ],
    );
    h
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// One fake checkout for each mode, in `$HOME/code`.
fn checkouts(h: &Home, modes: &[&str]) -> PathBuf {
    let folder = h.home.join("code");
    for mode in modes {
        write(&folder.join(mode).join("mode"), &format!("{mode}\n"));
        std::fs::create_dir_all(folder.join(mode).join(".git")).unwrap();
    }
    folder
}

fn settings(h: &Home, text: &str) {
    write(&h.data.join("settings.yaml"), text);
}

/// The exit code and stdout of one command.
fn run(h: &Home, args: &[&str]) -> (i32, String) {
    let out = native_command(h, args)
        .env("CAREERBREW_NOW", NOW)
        .env("TZ", "UTC")
        .output()
        .unwrap();
    (
        out.status.code().unwrap(),
        String::from_utf8(out.stdout).unwrap(),
    )
}

fn has(text: &str, part: &str) {
    assert!(text.contains(part), "missing {part:?} in:\n{text}");
}

fn log(h: &Home) -> String {
    std::fs::read_to_string(h.home.join("git.log")).unwrap_or_default()
}

#[test]
fn only_a_clean_checkout_on_its_default_branch_is_fast_forwarded() {
    let h = home("day-gate-checkouts");
    let modes = ["ahead", "behind", "branch", "current", "dirty", "nohead"];
    checkouts(&h, &modes);
    settings(&h, "work_gate_root: ~/code\n");
    let (code, out) = run(&h, &["day", "start", "--gate"]);
    assert_eq!(code, 0, "{out}");
    has(&out, "~/code/behind: fast-forwarded 2 commit(s)");
    has(&out, "~/code/current: current");
    has(&out, "~/code/dirty: local changes: fetched only");
    has(&out, "~/code/ahead: 1 local commit(s): fetched only");
    has(&out, "~/code/branch: on branch topic: fetched only");
    has(&out, "~/code/nohead: default branch unknown: fetched only");
    let calls = log(&h);
    for name in ["ahead", "branch", "dirty", "nohead"] {
        has(&calls, &format!("{name} fetch"));
    }
    let merged: Vec<&str> = calls.lines().filter(|l| l.contains(" merge")).collect();
    assert_eq!(
        merged,
        ["behind merge --ff-only --no-overwrite-ignore --quiet @{u}"]
    );
    for never in [" reset", " switch", " checkout", " clean", " stash"] {
        assert!(!calls.contains(never), "{never}:\n{calls}");
    }
    let fixes = std::fs::read_to_string(h.data.join("out/day-gate/fixes-2026-11-20.md")).unwrap();
    assert_eq!(fixes.lines().filter(|l| l.starts_with("- ")).count(), 4);
    has(&fixes, "checkout ~/code/dirty: local changes");
}

#[test]
fn a_failed_sync_is_named_and_the_recall_still_prints() {
    let h = home("day-gate-sync");
    settings(&h, "work_gate_sync: bad-sync\n");
    write(
        &h.data.join("day/handoff-2026-11-19.json"),
        r#"{"items":[{"id":"a1","section":"waiting","text":"review of the draft"}]}"#,
    );
    let memory = h.home.join(".claude/projects/demo/memory");
    write(&memory.join("fresh.md"), "x\n");
    write(&memory.join("old.md"), "x\n");
    std::fs::File::options()
        .write(true)
        .open(memory.join("old.md"))
        .unwrap()
        .set_modified(std::time::SystemTime::UNIX_EPOCH)
        .unwrap();
    let (code, out) = run(&h, &["day", "start", "--gate", "--json"]);
    assert_eq!(code, 0, "{out}");
    let body: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(body["sync"]["ok"], false);
    assert_eq!(body["problems"][0], "sync: exit 3: no network");
    assert_eq!(body["last_day"], "2026-11-19");
    // Intentional difference from Python: captured recall contains IDs only.
    assert_eq!(body["handoff"][0], "[a1]");
    assert!(!out.contains("review of the draft"));
    let (_, plain) = run(&h, &["day", "start", "--gate"]);
    has(&plain, "[a1]");
    assert!(!plain.contains("review of the draft"));
    assert_eq!(
        body["memory"],
        serde_json::json!(["~/.claude/projects/demo/memory/fresh.md"])
    );
    has(body["fixes"].as_str().unwrap(), "fixes-2026-11-20.md");
}

#[test]
fn a_slow_part_stops_at_its_limit_and_the_day_still_starts() {
    let h = home("day-gate-slow");
    checkouts(&h, &["slow"]);
    settings(
        &h,
        "work_gate_root: ~/code\nwork_gate_sync: slow-sync\nwork_gate_seconds: 1\n",
    );
    let started = Instant::now();
    let (code, out) = run(&h, &["day", "start", "--gate"]);
    assert!(started.elapsed().as_secs() < 15, "{out}");
    assert_eq!(code, 0, "{out}");
    has(&out, "~/code/slow: not finished: the time limit passed");
    has(&out, "sync: failed (stopped at the time limit of 1 s)");
    has(&out, "last work day: none saved yet");
    // A process that the sync started is stopped with it.
    std::thread::sleep(std::time::Duration::from_secs(4));
    assert!(!h.home.join("late").exists());
}

#[test]
fn successful_start_checks_use_the_web_status_word() {
    let h = home("day-gate-labels");
    settings(
        &h,
        "work_gate_sync: good-sync\nwork_gate_status: good-sync\n",
    );
    let (code, out) = run(&h, &["day", "start", "--gate"]);
    assert_eq!(code, 0, "{out}");
    assert_eq!(out.matches(": ok").count(), 0, "{out}");
    has(&out, "sync: OK");
    has(&out, "status: OK");
    let (_, raw) = run(&h, &["day", "start", "--gate", "--json"]);
    let body: serde_json::Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(body["status"]["ok"], true);
}

#[test]
fn a_slow_launcher_and_a_failing_status_command_each_add_one_line() {
    let h = home("day-gate-health");
    write(&h.home.join("slow-launcher"), "");
    settings(&h, "work_gate_status: bad-sync\nwork_gate_seconds: 1\n");
    let started = Instant::now();
    let (code, out) = run(&h, &["day", "start", "--gate", "--json"]);
    // The launcher sleeps 20 s, so it was stopped at its limit of 5 s.
    let seconds = started.elapsed().as_secs();
    assert!((5..15).contains(&seconds), "{seconds} s: {out}");
    assert_eq!(code, 0, "{out}");
    let asked = std::fs::read_to_string(h.home.join("launcher.log")).unwrap();
    assert_eq!(asked, "--version\n");
    let body: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(body["status"]["ok"], false);
    let file = h.data.join("out/day-gate/fixes-2026-11-20.md");
    let fixes = std::fs::read_to_string(file).unwrap();
    let lines: Vec<&str> = fixes.lines().filter(|l| l.starts_with("- ")).collect();
    assert_eq!(
        lines,
        [
            "- status: exit 3; to see more, run the command of \
             `careerbrew config show`",
            "- launcher: stopped at the time limit of 5 s; to see more, run \
             `careerbrew --version`",
        ]
    );
}

#[test]
fn a_health_check_never_copies_the_output_of_its_command() {
    let mut h = home("day-gate-secret");
    fake_tools(
        &mut h,
        &[(
            "careerbrew",
            "echo synthetic-secret-out; echo synthetic-secret-err >&2; exit 4",
        )],
    );
    settings(&h, "work_gate_status: loud-status\n");
    let file = h.data.join("out/day-gate/fixes-2026-11-20.md");
    for args in [
        &["day", "start", "--gate"][..],
        &["day", "start", "--gate", "--json"],
    ] {
        let (code, out) = run(&h, args);
        assert_eq!(code, 0, "{out}");
        let fixes = std::fs::read_to_string(&file).unwrap();
        for text in [&out, &fixes] {
            has(text, "status: exit 3");
            has(text, "launcher: exit 4");
            assert!(!text.contains("synthetic-secret"), "{text}");
        }
    }
}

#[test]
fn day_run_names_the_fixes_file_only_when_it_exists() {
    let h = home("day-gate-run");
    let plan = || {
        let (code, out) = run(&h, &["day", "run", "--json"]);
        assert_eq!(code, 0, "{out}");
        serde_json::from_str::<serde_json::Value>(&out).unwrap()
    };
    assert!(plan().get("fixes").is_none());
    settings(&h, "work_gate_status: bad-sync\n");
    let (code, out) = run(&h, &["day", "start", "--gate"]);
    assert_eq!(code, 0, "{out}");
    let fixes = plan()["fixes"].as_str().unwrap().to_owned();
    has(&fixes, "out/day-gate/fixes-2026-11-20.md");
}

/// The system git, on two synthetic repositories.
fn git(dir: &Path, args: &[&str]) {
    let done = std::process::Command::new("/usr/bin/git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .unwrap();
    assert!(done.status.success(), "{args:?}: {done:?}");
}

#[test]
fn an_ignored_local_file_survives_the_update() {
    let h = prepare_setup(&Setup {
        id: "day-gate-ignored",
        cli: &[],
        files: &[(".plaintext", "")],
    });
    let origin = h.home.join("origin");
    write(&origin.join("a.txt"), "a\n");
    git(&origin, &["init", "--quiet", "-b", "main"]);
    git(&origin, &["add", "a.txt"]);
    git(&origin, &["commit", "--quiet", "-m", "a"]);
    let folder = h.home.join("code");
    std::fs::create_dir_all(&folder).unwrap();
    git(&folder, &["clone", "--quiet", "../origin", "real"]);
    let local = folder.join("real/local.env");
    write(&folder.join("real/.git/info/exclude"), "local.env\n");
    write(&local, "mine\n");
    write(&origin.join("local.env"), "theirs\n");
    git(&origin, &["add", "local.env"]);
    git(&origin, &["commit", "--quiet", "-m", "b"]);
    settings(
        &h,
        "work_gate_root: ~/code\nwork_checkouts: [\"~/code/real\"]\n",
    );
    let (code, out) = run(&h, &["day", "start", "--gate"]);
    assert_eq!(code, 0, "{out}");
    has(&out, "~/code/real: fast-forward refused");
    assert_eq!(std::fs::read_to_string(&local).unwrap(), "mine\n");
    // Intentional difference from Python: ordinary start protects it too.
    let (_, out) = run(&h, &["day", "start"]);
    assert_eq!(std::fs::read_to_string(&local).unwrap(), "mine\n");
    has(&out, "local changes");
}

#[test]
fn with_no_setting_the_gate_only_recalls() {
    let h = home("day-gate-recall");
    let (code, out) = run(&h, &["day", "start", "--gate"]);
    assert_eq!(code, 0, "{out}");
    has(&out, "last work day: none saved yet");
    assert_eq!(log(&h), "");
    assert!(!h.data.join("out/day-gate").exists());
}

#[test]
fn the_gate_runs_alone() {
    let h = home("day-gate-alone");
    let (code, out) = run(&h, &["day", "start", "--gate", "--fix"]);
    assert_eq!(code, 2, "{out}");
    has(&out, "run --gate alone");
}

#[test]
fn the_new_settings_save_and_show_their_help() {
    let h = home("day-gate-settings");
    let (code, out) = run(&h, &["config", "set", "sessions_merge_own_approved", "yes"]);
    assert_eq!(code, 0, "{out}");
    has(&out, "sessions_merge_own_approved = True");
    let (code, out) = run(&h, &["config", "set", "work_gate_seconds", "0"]);
    assert_ne!(code, 0, "{out}");
    let (code, out) = run(&h, &["config", "show"]);
    assert_eq!(code, 0, "{out}");
    has(&out, "a project session merges its own pull request");
    assert!(!out.contains("not a known setting"), "{out}");
}
