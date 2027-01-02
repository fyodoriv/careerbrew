//! `day start --update-only` (#330): the repair calls in order,
//! a refused checkout, shell-only and foreign-launcher homes, and the lock.
mod common;
#[path = "common/oracle.rs"]
mod oracle;
#[cfg(target_os = "linux")]
mod port_home;
#[path = "common/update_checkout.rs"]
mod update_checkout;
#[path = "common/update_replay.rs"]
mod update_replay;
use common::*;
use oracle::prepare_setup;

const NOW: &str = "2026-11-20T09:00:00";
const ZONE: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\n");
const PLAIN: (&str, &str) = (".plaintext", "");
const MARK: &str = "#!/bin/sh\n# careerbrew launcher, written by scripts/install-launcher.sh\n";
const UPDATE: &[&str] = &["day", "start", "--update-only", "--json"];

/// careerbrew's own checkout: `FAKE_MODE` is `behind`, `current` or
/// `conflict` (an edit that git refuses to merge over).
const GIT: &str = r#"merged="$HOME/.fake-merged"
while [ "$1" = -C ]; do shift 2; done
case "$*" in
"rev-parse --show-toplevel") echo "$FAKE_TOP" ;;
"rev-parse --short=12 HEAD") if [ -f "$merged" ]; then echo 222222222222; else echo 111111111111; fi ;;
"symbolic-ref --quiet --short HEAD") echo main ;;
"rev-parse --abbrev-ref --symbolic-full-name @{u}") echo origin/main ;;
"status --porcelain --untracked-files=no") if [ "$FAKE_MODE" = conflict ]; then echo ' M notes.md'; fi ;;
"status --porcelain=v2 --branch --untracked-files=no") oid=1111111111111111111111111111111111111111; if [ -f "$merged" ]; then oid=2222222222222222222222222222222222222222; fi; printf '# branch.oid %s\n# branch.head main\n# branch.upstream origin/main\n# branch.ab +0 -0\n' "$oid" ;;
"fetch --quiet --no-tags") exit 0 ;;
"rev-list --left-right --count HEAD...@{u}") if [ -f "$merged" ] || [ "$FAKE_MODE" = current ]; then printf '0\t0\n'; else printf '0\t2\n'; fi ;;
"merge --ff-only --quiet @{u}"|"merge --ff-only --no-overwrite-ignore --quiet @{u}") if [ "$FAKE_MODE" = conflict ]; then exit 1; fi; : > "$merged" ;;
"diff --name-only 111111111111 222222222222") printf 'commands/work.md\nscripts/tool.sh\n' ;;
*) exit 1 ;;
esac"#;

/// Each repair tool appends its call to a data file, which the recorded
/// answer compares, and notes a wrong working folder.
///
/// The recorded Python predates `scripts/native-program.sh` (#2251), so its
/// calls are logged under the old script name. `map_native_build` proves that
/// the daily refresh runs the new script.
fn log(name: &str) -> String {
    format!(
        r#"call="$*"; case "$call" in scripts/native-program.sh*) call="scripts/build-native.sh${{call#scripts/native-program.sh}}" ;; esac
echo "{name} $call" >> "$CAREERBREW_HOME/calls"; [ . -ef "$FAKE_TOP" ] || echo wrong-folder >> "$CAREERBREW_HOME/calls""#
    )
}

fn home(id: &'static str, mode: &str, launcher: &str) -> Home {
    use std::os::unix::fs::PermissionsExt;
    let mut h = prepare_setup(&Setup {
        id,
        cli: &[],
        files: &[ZONE, PLAIN],
    });
    h.path = "/nonexistent".into();
    let (uv, bash, agentbrew) = (log("uv"), log("bash"), log("agentbrew"));
    fake_tools(
        &mut h,
        &[
            ("git", GIT),
            ("uv", &uv),
            ("bash", &bash),
            ("agentbrew", &agentbrew),
        ],
    );
    let bin = h._dir.path().join("launcher-bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::write(bin.join("careerbrew"), launcher).unwrap();
    let mode_bits = std::fs::Permissions::from_mode(0o755);
    std::fs::set_permissions(bin.join("careerbrew"), mode_bits).unwrap();
    let top = repo().display().to_string();
    h.aliases.push((top.clone(), "<repo>"));
    with_env(&mut h, "CAREERBREW_NATIVE_REPO", &top);
    with_env(&mut h, "FAKE_TOP", &top);
    with_env(&mut h, "FAKE_MODE", mode);
    with_env(&mut h, "CAREERBREW_BIN_DIR", &bin.display().to_string());
    update_checkout::linked_checkout(&mut h, &repo(), true);
    h
}

#[test]
fn update_repairs_run_in_order_and_refusals_run_none() {
    strict(NOW);
    let agent = home("map-update-agent", "behind", MARK);
    let snap = agent.home.parent().unwrap().with_file_name("snap");
    std::fs::create_dir_all(agent.home.join(".claude")).unwrap();
    std::fs::create_dir_all(snap.join("home/.claude")).unwrap();
    update_replay::check(&agent, UPDATE, "repairs with an agent");
    let shell = home("map-update-shell", "behind", MARK);
    update_replay::check(&shell, UPDATE, "shell-only repairs");
    let dirty = home("map-update-refused", "conflict", MARK);
    update_replay::check(&dirty, UPDATE, "refused checkout");
    let foreign = home("map-update-foreign", "current", "#!/bin/sh\necho other\n");
    update_replay::check(&foreign, UPDATE, "foreign launcher");
}

// Intentional difference from Python. Optional build failures must be visible
// to machines even when the working program still returns success.
#[test]
fn failed_native_repair_marks_a_working_update_stale() {
    strict(NOW);
    let mut h = home("map-update-stale-native", "current", MARK);
    fake_tools(
        &mut h,
        &[(
            "bash",
            r#"case "$1" in scripts/native-program.sh|scripts/build-native.sh) exit 1 ;; esac"#,
        )],
    );
    let result = observe(&h, UPDATE, &Side::Native);
    assert_eq!(result.code, Some(0), "{}", result.stdout);
    let update: serde_json::Value = serde_json::from_str(&result.stdout).unwrap();
    assert_eq!(update["ok"], true);
    assert_eq!(update["native_up_to_date"], false);
    let text = observe(&h, &UPDATE[..3], &Side::Native);
    assert_eq!(text.code, Some(0));
    assert!(text.stdout.contains("native program: not up to date"));
}

/// The repair child takes the data folder lock, so the update must not hold
/// it (#1949). The child is the real program, stopped after 20 seconds.
#[test]
fn a_repair_child_can_lock_the_data_folder() {
    strict(NOW);
    let mut h = home("map-update-child", "current", MARK);
    fake_tools(
        &mut h,
        &[(
            "bash",
            r#"case "$*" in "scripts/install-launcher.sh")
    "$NATIVE" plugin remove nobody-here > "$HOME/child" 2>&1 &
    child=$!
    (/bin/sleep 20; kill "$child") > /dev/null 2>&1 &
    watchdog=$!
    wait "$child"
    kill "$watchdog" 2> /dev/null
    /usr/bin/grep "not installed" "$HOME/child" || exit 9
    ;;
esac"#,
        )],
    );
    with_env(&mut h, "NATIVE", BIN);
    let out = observe(&h, UPDATE, &Side::Native);
    assert_eq!(out.code, Some(0), "{out:?}");
    // Without this, a run that starts no child passes too.
    let child = std::fs::read_to_string(h.home.join("child")).unwrap_or_default();
    assert!(child.contains("not installed"), "{child:?}");
}

#[test]
fn two_updates_do_not_run_at_once() {
    use std::os::unix::fs::PermissionsExt;
    strict(NOW);
    let mut h = home("map-update-twice", "current", MARK);
    fake_tools(
        &mut h,
        &[(
            "bash",
            r#"[ "$1" = scripts/install-launcher.sh ] || exit 0
echo sync >> "$HOME/seen"
tries=0
while [ ! -f "$HOME/go" ] && [ "$tries" -lt 400 ]; do /bin/sleep 0.05; tries=$((tries + 1)); done"#,
        )],
    );
    let spawn = || {
        let mut cmd = std::process::Command::new(BIN);
        base(&mut cmd, &h);
        cmd.args(["day", "start", "--update-only", "--force", "--json"])
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap()
    };
    let seen = || std::fs::read_to_string(h.home.join("seen")).unwrap_or_default();
    let mut first = spawn();
    while seen().is_empty() && first.try_wait().unwrap().is_none() {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let mut second = spawn();
    std::thread::sleep(std::time::Duration::from_secs(2));
    let while_first_runs = (seen(), second.try_wait().unwrap().is_none());
    std::fs::write(h.home.join("go"), "").unwrap();
    assert!(first.wait().unwrap().success());
    assert!(second.wait().unwrap().success());
    assert_eq!(while_first_runs, ("sync\n".to_owned(), true));
    let lock = std::fs::metadata(h.data.join(".update.lock")).unwrap();
    assert_eq!(lock.permissions().mode() & 0o777, 0o600);
}

/// A step declaration that no longer reads must not stop the refresh of the
/// source that can correct it. Such a success is not saved.
#[test]
fn a_stale_step_declaration_does_not_stop_the_refresh() {
    strict(NOW);
    let h = home("map-update-stale", "behind", MARK);
    let snap = h.home.parent().unwrap().with_file_name("snap");
    std::fs::write(
        snap.join("data/settings.yaml"),
        "timezone: Etc/UTC\nwork_steps:\n- {step: /a, timeout: 0}\n",
    )
    .unwrap();
    update_replay::check(&h, UPDATE, "stale step declaration");
}

fn local_plugin_home(old_step: &str) -> Home {
    strict(NOW);
    let h = home("map-update-plan", "behind", MARK);
    let snap = h.home.parent().unwrap().with_file_name("snap").join("data");
    let source = h._dir.path().join("source");
    let installed = snap.join("plugins/sample");
    for (folder, version, step) in [(&source, 2, "/new-step"), (&installed, 1, old_step)] {
        std::fs::create_dir_all(folder).unwrap();
        std::fs::write(
            folder.join("careerbrew-plugin.yaml"),
            format!("name: sample\nversion: '{version}'\nwork_steps: [{step}]\n"),
        )
        .unwrap();
    }
    let entry = serde_json::json!({
        "name": "sample", "version": "1", "origin": "plugin:sample",
        "source": "local-folder", "local_path": source,
        "exec_allowed": false, "extends": null, "commands": [],
        "installed_at": "2026-11-18T09:00:00+00:00",
        "first_installed_at": "2026-11-18T09:00:00+00:00",
    });
    let lock = serde_json::json!({"plugins": {"sample": entry}});
    std::fs::write(snap.join("plugins.lock.json"), lock.to_string()).unwrap();
    restore(&h);
    h
}

#[cfg(target_os = "linux")]
#[test]
fn evidence_watch_counts_a_read_that_leaves_the_file_unchanged() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("evidence.jsonl");
    std::fs::write(&file, b"{}\n").unwrap();
    let watch = port_home::watch_reads(&file);
    // As in the update test, wait for the reader to exit before counting closes.
    let read = std::process::Command::new("cat")
        .arg(&file)
        .output()
        .unwrap();
    assert!(read.status.success());
    assert_eq!(read.stdout, b"{}\n");
    assert_eq!(port_home::read_count(watch), 1);
}

#[test]
fn update_discovers_plugin_steps_without_reading_saved_evidence() {
    let h = local_plugin_home("/standup");
    let evidence = h.data.join("work/evidence.jsonl");
    std::fs::create_dir_all(evidence.parent().unwrap()).unwrap();
    let saved = "{\"id\":\"synthetic\"}\n";
    std::fs::write(&evidence, saved).unwrap();
    // Observe the child only. The parity harness reads saved files itself.
    #[cfg(target_os = "linux")]
    let watch = port_home::watch_reads(&evidence);
    let result = native_command(&h, &["update", "--force", "--json"])
        .output()
        .unwrap();
    #[cfg(target_os = "linux")]
    {
        let reads = port_home::read_count(watch);
        assert_eq!(
            reads, 0,
            "Expected 0 evidence-log reads during source discovery, received {reads}."
        );
    }
    let out = observation(&h, result);
    assert_eq!(out.code, Some(0), "{out:?}");
    let update: serde_json::Value = serde_json::from_str(&out.stdout).unwrap();
    assert_eq!(update["ok"], true);
    assert_eq!(
        update["changed_files"],
        serde_json::json!(["plugin:sample"])
    );
    assert_eq!(std::fs::read_to_string(evidence).unwrap(), saved);
}

/// The plan after an update reads the refreshed plugin's steps, not the old
/// ones.
#[test]
fn a_refreshed_plugin_changes_the_steps_of_the_plan() {
    let h = local_plugin_home("/old-step");
    let out = observe_current(&h, UPDATE, &Side::Native);
    assert_eq!(out.code, Some(0), "{}", out.stdout);
    let update: serde_json::Value = serde_json::from_str(&out.stdout).unwrap();
    assert_eq!(update["ok"], true);
    assert_eq!(update["updated"], true);
    // The git stand-in puts the plugin source in this checkout, so the list
    // names the plugin and not the folder. The recorded update without a
    // plugin (`map-update-agent`) proves the file name.
    assert_eq!(
        update["changed_files"],
        serde_json::json!(["plugin:sample"])
    );
    let plan = observe_current(&h, &["day", "run", "--json"], &Side::Native);
    assert_eq!(plan.code, Some(0), "{}", plan.stdout);
    let plan: serde_json::Value = serde_json::from_str(&plan.stdout).unwrap();
    let names: Vec<_> = plan["steps"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|s| s["from"] == "plugin:sample")
        .map(|s| s["step"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["/new-step"]);
}

#[test]
fn repairs_after_plugin_refresh_use_new_terms_and_hide_overlaps() {
    strict(NOW);
    let mut h = home("map-update-terms", "current", MARK);
    std::fs::create_dir_all(h.home.join(".claude")).unwrap();
    fake_tools(
        &mut h,
        &[
            (
                "bash",
                r#"[ "$1" = scripts/install-launcher.sh ] || exit 0
printf 'Zorblatt\nabc def\ndef ghi\n' > "$CAREERBREW_HOME/sensitive-terms.txt""#,
            ),
            (
                "agentbrew",
                r#"printf '%0195d Zorblatt\n' 0
echo 'abc def ghi'
exit 1"#,
            ),
        ],
    );
    let mut command = std::process::Command::new(BIN);
    base(&mut command, &h);
    let out = command
        .args(["day", "start", "--update-only"])
        .output()
        .unwrap();
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(
        text.contains("0000") && text.contains("[REDACTED]"),
        "{text}"
    );
    assert!(
        !["Zorb", "abc", "ghi"]
            .iter()
            .any(|part| text.contains(part)),
        "{text}"
    );
}

/// Intentional difference from Python (#2963). Label the whole checkout even
/// when the 200-character cut falls inside a sensitive directory name.
#[test]
fn failed_repair_labels_the_checkout_before_hiding_terms() {
    strict(NOW);
    let mut h = home("map-update-path", "current", MARK);
    std::fs::create_dir_all(h.home.join("canary-root/Zorblatt/tail")).unwrap();
    std::fs::write(
        h.data.join("settings.yaml"),
        "timezone: Etc/UTC\nwork_checkouts: [careerbrew, ~/canary-root/Zorblatt/tail]\n",
    )
    .unwrap();
    std::fs::write(h.data.join("sensitive-terms.txt"), "Zorblatt\n").unwrap();
    let git = format!("case \"$2\" in */canary-root/*) FAKE_TOP=$2 ;; esac\n{GIT}");
    fake_tools(
        &mut h,
        &[
            ("git", &git),
            (
                "bash",
                r#"[ "$1" = scripts/install-launcher.sh ] || exit 0
printf '%0182d %s\n' 0 "$HOME/canary-root/Zorblatt/tail"
echo 'retry Zorblatt'
exit 2"#,
            ),
        ],
    );
    for args in [UPDATE, &UPDATE[..3]] {
        let mut command = std::process::Command::new(BIN);
        base(&mut command, &h);
        let out = command.args(args).output().unwrap();
        let text = String::from_utf8(out.stdout).unwrap();
        assert_eq!(out.status.code(), Some(1), "{text}");
        assert!(
            text.contains("0000 setting") && text.contains("retry [REDACTED]"),
            "{text}"
        );
        assert!(
            !["canary-root", "Zorb", "/tail"]
                .iter()
                .any(|part| text.contains(part)),
            "{text}"
        );
    }
}

/// The last repair can change the profile after the plugin terms were read.
/// Intentional difference from Python: even the failing step's cut uses the new terms.
#[test]
fn repair_output_uses_terms_installed_by_the_failing_step() {
    strict(NOW);
    for (tool, script) in [
        (
            "agentbrew",
            r#"printf 'sensitive: [Zorblatt]\n' > "$CAREERBREW_HOME/profile.yaml"
echo 'late diagnostic Zorblatt'
printf '%0195d Zorblatt\n' 0
exit 1"#,
        ),
        (
            "bash",
            r#"[ "$1" = scripts/install-launcher.sh ] || exit 0
echo Zorblatt > "$CAREERBREW_HOME/sensitive-terms.txt"
echo 'late diagnostic Zorblatt'
printf '%0195d Zorblatt\n' 0
exit 1"#,
        ),
    ] {
        let mut h = home("map-update-late", "current", MARK);
        std::fs::create_dir_all(h.home.join(".claude")).unwrap();
        fake_tools(&mut h, &[(tool, script)]);
        let mut command = std::process::Command::new(BIN);
        base(&mut command, &h);
        let args = if tool == "bash" { UPDATE } else { &UPDATE[..3] };
        let out = command.args(args).output().unwrap();
        let text = String::from_utf8(out.stdout).unwrap();
        assert!(
            text.contains("late diagnostic [REDACTED]"),
            "{tool}: {text}"
        );
        assert!(
            text.contains("0000") && !text.contains("Zorb"),
            "{tool}: {text}"
        );
    }
}

#[test]
fn unreadable_final_terms_suppress_all_repair_details() {
    strict(NOW);
    let mut h = home("map-update-unreadable", "current", MARK);
    std::fs::create_dir_all(h.home.join(".claude")).unwrap();
    fake_tools(
        &mut h,
        &[(
            "agentbrew",
            r#"/bin/mkdir "$CAREERBREW_HOME/sensitive-terms.txt"
echo 'diagnostic-canary'
exit 1"#,
        )],
    );
    let mut command = std::process::Command::new(BIN);
    base(&mut command, &h);
    let out = command.args(UPDATE).output().unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        !out.status.success() && text.contains("sensitive-terms.txt") && text.contains("fix:"),
        "{text}"
    );
    assert!(
        !text.contains("diagnostic-canary") && !text.contains("repairs"),
        "{text}"
    );
}
