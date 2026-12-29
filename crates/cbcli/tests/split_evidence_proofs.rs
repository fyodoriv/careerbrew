//! `machine split-plugin-evidence` (issue #102) on the native program only.
//! Ports the asserts of tests/unit/test_split_plugin_evidence.py. Synthetic data only.

use serde_json::{json, Value};
use std::fs;
use std::path::PathBuf;
use std::process::Command;

const BIN: &str = env!("CARGO_BIN_EXE_careerbrew-native");
const NOW: &str = "2027-01-04T09:00:00+00:00";

const SHARED: &str = "{kind: gh, host: github.example.com}";
const REPO_A: &str = "{kind: git, path: /srv/repos/svc-a, authors: [owner@example.com]}";
// No authors: the home path makes it one person's.
const HAND_PICKED: &str = "{kind: git, path: '~/work/hand-picked'}";
const JIRA: &str = "{kind: jira, base_url: 'https://gateway.example.com/jira', jql: 'project = ZZ AND assignee = currentUser()', email: owner@example.com, token: 'keychain:careerbrew.p-old.jira'}";
const SLACK: &str = "{kind: slack, token: 'keychain:careerbrew.slack'}";
const COMMAND: &str = "{kind: command, run: bin/export, user: owner}";

const NOTHING: &str =
    "nothing to move: no plugin folder here holds per-person sources or connectors\n";
const DRY: &str = "dry run: nothing written; rerun without --dry-run to move them\n";
const CHECK: &str =
    "the company plugin evidence file holds no per-person values (emails, logins, home paths)";
const NEXT: &str = "next: commit the change in the plugin's own repo, so a coworker's copy holds shared entries only\n";

fn yaml(text: &str) -> Value {
    let canon = careerbrew_vault::json_yaml::yaml_read(text).unwrap();
    careerbrew_setup::value::from_canon(&canon)
}

fn list(rows: &[&str]) -> Value {
    yaml(&format!("[{}]", rows.join(", ")))
}

struct Home(tempfile::TempDir);

impl Home {
    fn new() -> Self {
        let home = Self(tempfile::tempdir().unwrap());
        fs::create_dir_all(home.data().join("work")).unwrap();
        fs::create_dir_all(home.0.path().join("home")).unwrap();
        fs::write(home.data().join(".plaintext"), "").unwrap();
        let settings = "timezone: UTC\nrun_pages: false\nweb_token_max_days: 36500\n";
        fs::write(home.data().join("settings.yaml"), settings).unwrap();
        home
    }

    fn data(&self) -> PathBuf {
        self.0.path().join("data")
    }

    fn source(&self) -> PathBuf {
        self.0.path().join("zqfixture-source")
    }

    /// Installs a plugin from a local folder that holds these evidence rows.
    fn plugin(&self, sources: &[&str], connectors: &[&str]) {
        let folder = self.source();
        fs::create_dir_all(&folder).unwrap();
        let manifest =
            "name: zqfixture\nversion: 0.1.0\nprovides: {evidence_sources: evidence.yaml}\n";
        fs::write(folder.join("careerbrew-plugin.yaml"), manifest).unwrap();
        let evidence = format!(
            "sources: [{}]\nconnectors: [{}]\n",
            sources.join(", "),
            connectors.join(", ")
        );
        fs::write(folder.join("evidence.yaml"), evidence).unwrap();
        self.run(&["plugin", "add", folder.to_str().unwrap()], 0);
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut cmd = Command::new(BIN);
        cmd.args(args)
            .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", self.0.path().join("home"))
            .env(
                "CAREERBREW_HOME",
                careerbrew_vault::test_home::marked(self.data()),
            )
            .env("CAREERBREW_KEY_FILE", self.0.path().join("backup.key"))
            .env("CAREERBREW_EVENTS", "off")
            .env("CAREERBREW_NOW", NOW)
            .env("DO_NOT_TRACK", "1")
            .env("TZ", "UTC");
        cmd
    }

    fn run(&self, args: &[&str], code: i32) -> String {
        let out = self.command(args).output().unwrap();
        assert_eq!(out.status.code(), Some(code), "{args:?}: {out:?}");
        String::from_utf8(out.stdout).unwrap()
    }

    fn split(&self, code: i32) -> String {
        self.run(&["machine", "split-plugin-evidence"], code)
    }

    fn dry(&self) -> String {
        self.run(&["machine", "split-plugin-evidence", "--dry-run"], 0)
    }

    fn mine(&self, kind: &str) -> Value {
        let path = self.data().join(format!("work/{kind}.yaml"));
        yaml(&fs::read_to_string(path).unwrap())[kind].clone()
    }

    fn shared(&self) -> Value {
        yaml(&fs::read_to_string(self.source().join("evidence.yaml")).unwrap())
    }

    /// The `machine ready` row for per-person values.
    fn ready_row(&self) -> String {
        let out = self.run(&["machine", "ready"], 1);
        let row = out.lines().find(|line| line.contains("per-person values"));
        row.unwrap_or_else(|| panic!("no row: {out}")).to_owned()
    }

    fn no_private_files(&self) {
        assert!(!self.data().join("work/sources.yaml").exists());
        assert!(!self.data().join("work/connectors.yaml").exists());
    }
}

/// The lines after the plugin rows: private counts, then the total.
fn counts(sources: (u8, u8), connectors: (u8, u8), total: (u8, u8)) -> String {
    format!(
        "your work/sources.yaml: {} -> {} source(s); work/connectors.yaml: {} -> {} connector(s)\nevidence sources work collect reads: {} -> {}\n",
        sources.0, sources.1, connectors.0, connectors.1, total.0, total.1
    )
}

fn row(before: u8, after: u8, verb: &str, sources: u8, connectors: u8) -> String {
    format!("plugin zqfixture evidence.yaml: {before} evidence entries -> {after} shared ({verb} {sources} source(s), {connectors} connector(s))\n")
}

#[test]
fn reinstall_checks_settings_before_refresh_or_move() {
    for args in [
        &["plugin", "refresh"],
        &["machine", "split-plugin-evidence"],
    ] {
        let home = Home::new();
        home.plugin(&[REPO_A], &[]);
        let source = home.source().join("careerbrew-plugin.yaml");
        let manifest = fs::read_to_string(&source).unwrap();
        fs::write(
            &source,
            format!("{manifest}settings_defaults: {{target_level: staff}}\n"),
        )
        .unwrap();
        let settings = home.data().join("settings.yaml");
        let text = "timezone: UTC\n\t\n";
        fs::write(&settings, text).unwrap();
        let lock = home.data().join("plugins.lock.json");
        let before = fs::read(&lock).unwrap();
        let evidence = home.source().join("evidence.yaml");
        let original = fs::read(&evidence).unwrap();
        let out = home.run(args, 2);
        assert!(out.contains("settings.yaml line 2 has a tab"), "{out}");
        assert_eq!(fs::read(&lock).unwrap(), before);
        assert_eq!(fs::read(&evidence).unwrap(), original);
        assert_eq!(fs::read_to_string(&settings).unwrap(), text);
        home.no_private_files();
        fs::write(&source, manifest).unwrap();
        home.run(args, 0);
        assert_eq!(fs::read_to_string(settings).unwrap(), text);
    }
}

#[test]
fn moves_per_person_entries_as_they_are_and_keeps_shared_ones() {
    let home = Home::new();
    let mine = home.data().join("work/connectors.yaml");
    fs::write(mine, format!("connectors: [{SLACK}]\n")).unwrap();
    home.plugin(&[REPO_A, HAND_PICKED, SHARED], &[JIRA]);

    let out = home.split(0);

    let expected = row(4, 1, "moved", 2, 1) + &counts((0, 2), (1, 2), (5, 5));
    assert_eq!(out, format!("{expected}ok    {CHECK}\n{NEXT}"));
    assert_eq!(home.mine("sources"), list(&[REPO_A, HAND_PICKED]));
    assert_eq!(home.mine("connectors"), list(&[SLACK, JIRA]));
    let left = home.shared();
    assert_eq!(left["sources"], list(&[SHARED]));
    assert_eq!(left["connectors"], json!([]));
    assert_eq!(home.run(&["plugin", "verify"], 0), "ok  zqfixture\n");
    let ready = home.ready_row();
    assert_eq!(ready.split_whitespace().next(), Some("ok"), "{ready}");
}

#[test]
fn dry_run_writes_nothing() {
    let home = Home::new();
    home.plugin(&[REPO_A, SHARED], &[JIRA]);
    let before = fs::read(home.source().join("evidence.yaml")).unwrap();

    let out = home.dry();

    let expected = row(3, 1, "would move", 1, 1) + &counts((0, 1), (0, 1), (3, 3));
    assert_eq!(out, expected + DRY);
    assert_eq!(
        fs::read(home.source().join("evidence.yaml")).unwrap(),
        before
    );
    home.no_private_files();
    let ready = home.ready_row();
    assert_eq!(ready.split_whitespace().next(), Some("FAIL"), "{ready}");
}

#[test]
fn retry_finishes_the_install_after_the_source_was_cleaned() {
    // Intentional difference from Python (#3216): resume even with zero new moves.
    let home = Home::new();
    home.plugin(&[HAND_PICKED], &[]);
    fs::write(
        home.data().join("work/sources.yaml"),
        format!("sources: [{HAND_PICKED}]\n"),
    )
    .unwrap();
    fs::write(
        home.source().join("evidence.yaml"),
        "sources: []\nconnectors: []\n",
    )
    .unwrap();
    let dry = home.dry();
    assert!(dry.contains("would reinstall"));
    assert!(dry.contains(&counts((1, 1), (0, 0), (2, 1))), "{dry}");
    assert!(home.ready_row().contains("FAIL"));
    assert!(home.split(0).contains("reinstalled"));
    assert_eq!(home.ready_row().split_whitespace().next(), Some("ok"));
    assert_eq!(home.run(&["plugin", "verify"], 0), "ok  zqfixture\n");
    assert!(home.split(0).starts_with(NOTHING));
    assert_eq!(home.mine("sources"), list(&[HAND_PICKED]));
}

#[test]
fn retry_keeps_a_personal_command_but_removes_the_saved_source() {
    let home = Home::new();
    home.plugin(&[COMMAND, REPO_A], &[]);
    fs::write(
        home.data().join("work/sources.yaml"),
        format!("sources: [{REPO_A}]\n"),
    )
    .unwrap();
    fs::write(
        home.source().join("evidence.yaml"),
        format!("sources: [{COMMAND}]\n"),
    )
    .unwrap();
    // Readiness still flags the command, but the saved source must disappear.
    assert!(home.split(1).contains("reinstalled"));
    let path = home.data().join("plugins/zqfixture/evidence.yaml");
    assert_eq!(
        yaml(&fs::read_to_string(path).unwrap())["sources"],
        list(&[COMMAND])
    );
    assert_eq!(home.mine("sources"), list(&[REPO_A]));
    assert!(!home.split(1).contains("reinstalled"));
}

#[cfg(target_os = "linux")]
fn stop_at_lock_write(home: &Home) {
    use std::os::unix::process::CommandExt;
    let mut cmd = home.command(&["machine", "split-plugin-evidence"]);
    // The staged files fit, but the registration exceeds this limit.
    // SAFETY: only async-signal-safe operations run in the child.
    unsafe {
        cmd.pre_exec(|| {
            let limit = libc::rlimit {
                rlim_cur: 300,
                rlim_max: 300,
            };
            if libc::signal(libc::SIGXFSZ, libc::SIG_IGN) == libc::SIG_ERR
                || libc::setrlimit(libc::RLIMIT_FSIZE, &limit) != 0
            {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let out = cmd.output().unwrap();
    assert_eq!(out.status.code(), Some(2), "{out:?}");
    home.run(&["plugin", "verify"], 1);
}

#[cfg(target_os = "linux")]
#[test]
fn headerless_retry_survives_a_second_stop_at_registration() {
    let home = Home::new();
    home.plugin(&[HAND_PICKED], &[]);
    fs::write(
        home.data().join("work/sources.yaml"),
        format!("sources: [{HAND_PICKED}]\n"),
    )
    .unwrap();
    fs::write(home.source().join("evidence.yaml"), "sources: []\n").unwrap();
    stop_at_lock_write(&home);
    let pending = home.data().join("work/split-install.json");
    assert!(pending.is_file());
    assert!(home.dry().contains("would reinstall"));
    assert!(pending.is_file());
    assert!(home.split(0).contains("reinstalled"));
    home.run(&["plugin", "verify"], 0);
    assert!(!pending.exists());
    assert_eq!(home.mine("sources"), list(&[HAND_PICKED]));
}

#[cfg(target_os = "linux")]
#[test]
fn retry_after_replacement_repairs_the_old_install_hash() {
    let home = Home::new();
    home.plugin(&[HAND_PICKED], &[]);
    let lock = home.data().join("plugins.lock.json");
    let old = fs::read(&lock).unwrap();
    stop_at_lock_write(&home);
    assert!(home.dry().contains("would reinstall"));
    assert_eq!(fs::read(&lock).unwrap(), old);
    assert!(home.split(0).contains("reinstalled"));
    assert_eq!(home.run(&["plugin", "verify"], 0), "ok  zqfixture\n");
    assert!(home.split(0).starts_with(NOTHING));
    assert_eq!(home.mine("sources"), list(&[HAND_PICKED]));
}

fn two_plugins() -> (Home, PathBuf) {
    let home = Home::new();
    home.plugin(&[HAND_PICKED], &[]);
    let other = home.0.path().join("other-source");
    fs::create_dir_all(&other).unwrap();
    fs::write(
        other.join("careerbrew-plugin.yaml"),
        "name: other\nversion: 0.1.0\nprovides: {evidence_sources: other.yaml}\n",
    )
    .unwrap();
    fs::write(other.join("other.yaml"), format!("sources: [{REPO_A}]\n")).unwrap();
    home.run(&["plugin", "add", other.to_str().unwrap()], 0);
    (home, other)
}

#[test]
fn commands_stay_native_after_finishing_another_plugins_removal() {
    for command in [
        "machine split-plugin-evidence",
        "plugin add",
        "plugin remove other",
    ] {
        let (home, other) = two_plugins();
        let marker = home.data().join("plugin-removal.json");
        fs::write(&marker, r#"["zqfixture",".remove-zqfixture"]"#).unwrap();
        let message = match command {
            "plugin add" => {
                // A missing folder with a .git sibling normally defers to Python.
                let source = home.0.path().join("missing");
                fs::create_dir(source.with_extension("git")).unwrap();
                home.run(&["plugin", "add", source.to_str().unwrap()], 2)
            }
            "plugin remove other" => {
                fs::create_dir_all(home.data().join("jobs/strategy.json")).unwrap();
                home.run(&["plugin", "remove", "other"], 2)
            }
            _ => {
                fs::remove_file(other.join("other.yaml")).unwrap();
                home.split(2)
            }
        };
        assert!(!marker.exists());
        assert!(!home.data().join("plugins/zqfixture").exists());
        assert!(
            message.contains(&format!("careerbrew {command}")),
            "{message}"
        );
    }
}

#[test]
fn removed_pending_plugin_does_not_block_another_split() {
    let (home, _) = two_plugins();
    // Stop immediately after saving the plan for the first plugin.
    let journal = home.data().join("work/split-install.json");
    fs::write(&journal, r#"["zqfixture"]"#).unwrap();
    let moved = home.0.path().join("moved");
    fs::rename(home.source(), &moved).unwrap();
    let message = home.split(2);
    assert!(
        message.contains("plugin remove zqfixture") && message.contains("evidence.yaml"),
        "{message}"
    );
    home.no_private_files();
    fs::rename(moved, home.source()).unwrap();
    home.run(&["plugin", "remove", "zqfixture"], 0);
    assert!(home.dry().contains("would move 1 source"));
    assert!(!journal.exists());
    home.no_private_files();
    assert!(home.split(0).contains("moved 1 source"));
    assert!(!journal.exists());
    assert_eq!(home.mine("sources"), list(&[REPO_A]));
    assert_eq!(home.run(&["plugin", "verify"], 0), "ok  other\n");
}

#[test]
fn a_reinstalled_name_does_not_inherit_a_stopped_split() {
    // A direct replacement used to inherit a split for a file it no longer provides.
    for remove_first in [false, true] {
        let home = Home::new();
        home.plugin(&[HAND_PICKED], &[]);
        // Stop after saving the install plan, before changing any evidence.
        let journal = home.data().join("work/split-install.json");
        fs::write(&journal, r#"["zqfixture"]"#).unwrap();
        if remove_first {
            home.run(&["plugin", "remove", "zqfixture"], 0);
        }
        let replacement = home.0.path().join("replacement");
        fs::create_dir_all(&replacement).unwrap();
        fs::write(
            replacement.join("careerbrew-plugin.yaml"),
            "name: zqfixture\nversion: 0.2.0\nprovides: {}\n",
        )
        .unwrap();
        home.run(&["plugin", "add", replacement.to_str().unwrap()], 0);
        assert!(home.split(0).starts_with(NOTHING));
        assert!(!journal.exists());
        assert_eq!(home.run(&["plugin", "verify"], 0), "ok  zqfixture\n");
        home.no_private_files();
    }
}

#[test]
fn refresh_retires_the_old_split_plan() {
    // Refresh used to leave a pending install for a resource the new manifest dropped.
    let home = Home::new();
    home.plugin(&[HAND_PICKED], &[]);
    let journal = home.data().join("work/split-install.json");
    fs::write(&journal, r#"["zqfixture"]"#).unwrap();
    fs::write(
        home.source().join("careerbrew-plugin.yaml"),
        "name: zqfixture\nversion: 0.2.0\nprovides: {}\n",
    )
    .unwrap();
    home.run(&["plugin", "refresh"], 0);
    assert!(!journal.exists());
    assert!(home.split(0).starts_with(NOTHING));
    home.no_private_files();
}

#[test]
fn retry_keeps_unsaved_personal_entries_in_a_second_file() {
    let home = Home::new();
    let source = home.source();
    fs::create_dir_all(&source).unwrap();
    fs::write(
        source.join("careerbrew-plugin.yaml"),
        "name: zqfixture\nversion: 0.1.0\nprovides: {evidence_sources: [one.yaml, two.yaml]}\n",
    )
    .unwrap();
    let first = format!("sources: [{HAND_PICKED}]\n");
    let other = format!("connectors: [{JIRA}]\n");
    fs::write(source.join("one.yaml"), &first).unwrap();
    fs::write(source.join("two.yaml"), &other).unwrap();
    home.run(&["plugin", "add", source.to_str().unwrap()], 0);
    fs::write(home.data().join("work/sources.yaml"), &first).unwrap();
    fs::write(source.join("one.yaml"), "sources: []\n").unwrap();
    fs::write(source.join("two.yaml"), "connectors: []\n").unwrap();
    let message = home.split(2);
    assert!(message.contains("unsaved"));
    assert!(
        message.contains("zqfixture") && message.contains("two.yaml"),
        "{message}"
    );
    let installed = home.data().join("plugins/zqfixture");
    assert_eq!(
        fs::read_to_string(installed.join("one.yaml")).unwrap(),
        first
    );
    assert_eq!(
        fs::read_to_string(installed.join("two.yaml")).unwrap(),
        other
    );
    home.run(&["plugin", "verify"], 0);
}

#[test]
fn a_rerun_moves_nothing_and_never_duplicates() {
    let home = Home::new();
    let mine = home.data().join("work/sources.yaml");
    fs::write(mine, format!("sources: [{REPO_A}]\n")).unwrap();
    home.plugin(&[REPO_A, HAND_PICKED], &[]);

    let first = home.split(0);
    let again = home.split(0);

    let expected = row(2, 0, "moved", 2, 0) + &counts((1, 2), (0, 0), (3, 2));
    assert_eq!(first, format!("{expected}ok    {CHECK}\n{NEXT}"));
    let expected = NOTHING.to_owned() + &counts((2, 2), (0, 0), (2, 2));
    assert_eq!(again, format!("{expected}ok    {CHECK}\n"));
    assert_eq!(home.mine("sources"), list(&[REPO_A, HAND_PICKED]));
}

#[test]
fn a_plugin_without_its_folder_here_is_skipped_with_the_fix() {
    let home = Home::new();
    home.plugin(&[REPO_A], &[]);
    fs::rename(home.source(), home.0.path().join("moved-away")).unwrap();

    let out = home.split(1);

    let skip = "skip  plugin zqfixture evidence.yaml: no plugin folder on this machine to edit (installed from a git URL, or the folder moved): run `careerbrew plugin add <its folder>` once, then rerun\n";
    let expected = skip.to_owned() + NOTHING + &counts((0, 0), (0, 0), (1, 1));
    let left = "  -> still in plugin:zqfixture:evidence.yaml\n";
    assert_eq!(out, format!("{expected}FAIL  {CHECK}{left}"));
    home.no_private_files();
}

#[test]
fn command_sources_stay_in_the_plugin() {
    let home = Home::new();
    home.plugin(&[COMMAND, REPO_A], &[]);

    let out = home.split(1);

    let expected = row(2, 1, "moved", 1, 0) + &counts((0, 1), (0, 0), (2, 2));
    let left = "  -> still in plugin:zqfixture:evidence.yaml\n";
    assert_eq!(out, format!("{expected}FAIL  {CHECK}{left}{NEXT}"));
    assert_eq!(home.shared()["sources"], list(&[COMMAND]));
    assert_eq!(home.mine("sources"), list(&[REPO_A]));
}

#[test]
fn cli_prints_the_counts_and_readiness_names_the_command() {
    let home = Home::new();
    home.plugin(&[REPO_A, HAND_PICKED, SHARED], &[JIRA]);
    let ready = home.ready_row();
    assert_eq!(ready.split_whitespace().next(), Some("FAIL"), "{ready}");
    assert!(
        ready.contains("careerbrew machine split-plugin-evidence"),
        "{ready}"
    );

    let dry = home.dry();
    let real = home.split(0);
    let again = home.split(0);

    let expected = row(4, 1, "would move", 2, 1) + &counts((0, 2), (0, 1), (4, 4));
    assert_eq!(dry, expected + DRY);
    let expected = row(4, 1, "moved", 2, 1) + &counts((0, 2), (0, 1), (4, 4));
    assert_eq!(real, format!("{expected}ok    {CHECK}\n{NEXT}"));
    let expected = NOTHING.to_owned() + &counts((2, 2), (1, 1), (4, 4));
    assert_eq!(again, format!("{expected}ok    {CHECK}\n"));
    for out in [ready, dry, real, again] {
        assert!(!out.contains("owner@example.com"), "{out}");
    }
}

/// The only test here that sets process variables: the web handler reads them.
/// Every other run clears its child's environment.
#[test]
fn web_app_runs_it_only_after_confirm() {
    let registry: Value = serde_json::from_str(include_str!("../registry/registry.json")).unwrap();
    let action = registry["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["name"] == "machine.split-plugin-evidence")
        .unwrap();
    assert!(action["confirm"].is_string(), "{action}");
    assert_eq!(action["ui"], true);

    let home = Home::new();
    // A web action runs natively only for the owner of a stored web token.
    fs::create_dir_all(home.data().join("day")).unwrap();
    fs::write(
        home.data().join("day/web-token.json"),
        r#"{"token":"synthetic-open-token-0123456789","created":"2026-11-20T09:00:00+00:00"}"#,
    )
    .unwrap();
    std::env::set_var("HOME", home.0.path().join("home"));
    std::env::set_var(
        "CAREERBREW_HOME",
        careerbrew_vault::test_home::marked(home.data()),
    );
    std::env::set_var("CAREERBREW_KEY_FILE", home.0.path().join("backup.key"));
    std::env::set_var("CAREERBREW_EVENTS", "off");
    std::env::set_var("CAREERBREW_NOW", NOW);
    std::env::set_var("CAREERBREW_NATIVE_BIN", BIN);
    let post = |body: Value| {
        let path = "/api/actions/machine.split-plugin-evidence";
        careerbrew_web::actions_run::post(path, &body).expect("forwarded to Python")
    };

    let refused = post(json!({"values": {"dry_run": true}}))
        .map(|_| ())
        .unwrap_err();
    assert_eq!(refused.0, 400, "{refused:?}");
    assert!(refused.1.ends_with(": confirm to run it"), "{refused:?}");

    let answer = post(json!({"values": {"dry_run": true}, "confirm": true}));
    let answer = careerbrew_web::json::dumps(&answer.unwrap());
    let answer: Value = serde_json::from_str(&answer).unwrap();
    assert_eq!(answer["exit"], 0, "{answer}");
    let output = answer["output"].as_str().unwrap();
    assert!(output.contains("nothing to move"), "{output}");
}
