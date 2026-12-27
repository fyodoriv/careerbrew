//! Older commands must stop before they rewrite hand-edited settings.
mod common;
#[allow(dead_code)]
#[path = "common/oracle.rs"]
mod oracle;

use common::*;
use oracle::prepare_setup;
use std::{fs, path::PathBuf, process::Command};

const NOW: &str = "2026-11-30T09:00:00";
const PLAIN: (&str, &str) = (".plaintext", "");
const TAB: &str = "timezone: 'Etc/UTC'\n  \t\n";
const MESSAGE: &str =
    "settings.yaml line 2 has a tab in its indentation, so replace the tab with spaces.";
const DEFAULTS_PLUGIN: &str =
    "name: sample\nversion: '1'\nsettings_defaults: {target_level: staff}\n";
const COMPANY_PLUGIN: &str = "name: sample\nversion: '1'\npolicy:\n  allowed_hosts: [127.0.0.1]\n  telemetry_sink: {kind: splunk-hec, url: 'http://127.0.0.1:9/hec', token: 'env:CB_SAMPLE_HEC', consent: managed}\n";

fn home(id: &'static str, files: &'static [(&'static str, &'static str)]) -> Home {
    strict(NOW);
    prepare_setup(&Setup {
        id,
        cli: &[],
        files,
    })
}

fn source(home: &Home, manifest: &str) -> PathBuf {
    let path = home.home.join("sample-plugin");
    fs::create_dir_all(&path).unwrap();
    fs::write(path.join("careerbrew-plugin.yaml"), manifest).unwrap();
    path
}

fn reject(home: &Home, args: &[&str]) {
    keep(home);
    let got = observe(home, args, &Side::Native);
    assert_eq!(got.code, Some(2), "{args:?}: {}", got.stdout);
    assert_eq!(got.stdout, format!("{MESSAGE}\n"), "{args:?}");
    assert_stopped_unwritten(home, args, MESSAGE);
}

#[test]
fn team_selection_stops_before_locking_settings() {
    strict(NOW);
    let h = prepare_setup(&Setup {
        id: "team-settings-tabs",
        cli: &[],
        files: &[
            PLAIN,
            (
                concat!("../home", "/sample-plugin/careerbrew-plugin.yaml"),
                "name: sample\nversion: '1'\nteam_settings: teams.yaml\n",
            ),
            (
                concat!("../home", "/sample-plugin/teams.yaml"),
                "sample-team: {work_end: '16:30'}\n",
            ),
        ],
    });
    let args = &["plugin", "add", "~/sample-plugin"];
    let expected = oracle::control(&h, args);
    let installed = observe(&h, args, &Side::Native);
    assert_eq!(installed, expected, "native team plugin setup");
    assert_eq!(installed.code, Some(0), "{installed:?}");
    assert!(h.data.join("plugins/sample/teams.yaml").is_file());
    fs::write(h.data.join("settings.yaml"), TAB).unwrap();
    reject(&h, &["settings", "team", "sample-team"]);
}

#[test]
fn sync_import_leaves_the_paired_settings_alone() {
    let h = home(
        "sync-settings-tabs",
        &[
            PLAIN,
            ("settings.yaml", TAB),
            ("machine.yaml", "role: corporate\n"),
        ],
    );
    let pair = h.home.join(".config/careerbrew/pair.key");
    let key = careerbrew_vault::sync::pair_init(&pair, &h.data).unwrap();
    let sealed = careerbrew_vault::seal(
        &key,
        br#"{"from":"personal","payload":{"settings":{"target_level":"staff"}}}"#,
    )
    .unwrap();
    let bundle = h.home.join("in.cbsync");
    fs::write(
        &bundle,
        sealed.strip_prefix(careerbrew_vault::MAGIC).unwrap(),
    )
    .unwrap();
    reject(&h, &["sync", "import", bundle.to_str().unwrap()]);
}

#[test]
fn plugin_add_with_defaults_leaves_no_installed_copy() {
    let h = home("plugin-add-settings-tabs", &[PLAIN, ("settings.yaml", TAB)]);
    let plugin = source(&h, DEFAULTS_PLUGIN);
    reject(&h, &["plugin", "add", plugin.to_str().unwrap()]);
}

#[test]
fn git_plugin_add_with_defaults_leaves_no_installed_copy() {
    let h = home("git-add-settings-tabs", &[PLAIN, ("settings.yaml", TAB)]);
    let plugin = source(&h, DEFAULTS_PLUGIN);
    for args in [
        &["init", "-q"][..],
        &["add", "careerbrew-plugin.yaml"],
        &["commit", "-qm", "synthetic plugin"],
    ] {
        let result = Command::new("git")
            .current_dir(&plugin)
            .args([
                "-c",
                "user.name=Synthetic",
                "-c",
                "user.email=s@example.invalid",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(args)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
    }
    let url = format!("file://{}", plugin.display());
    reject(&h, &["plugin", "add", &url]);
}

#[test]
fn company_sink_add_checks_settings_only_when_replacing_consent() {
    let h = home("sink-add-settings-tabs", &[PLAIN, ("settings.yaml", TAB)]);
    let plugin = source(&h, COMPANY_PLUGIN);
    let args = &["plugin", "add", plugin.to_str().unwrap()];
    keep(&h);
    let installed = observe(&h, args, &Side::Native);
    assert_eq!(installed.code, Some(0), "{}", installed.stdout);
    assert!(h
        .data
        .join("plugins/sample/careerbrew-plugin.yaml")
        .is_file());
    assert_eq!(
        fs::read_to_string(h.data.join("settings.yaml")).unwrap(),
        TAB
    );

    restore(&h);
    fs::write(
        h.data.join("settings.yaml"),
        format!("{TAB}telemetry_consent: 'yes'\n"),
    )
    .unwrap();
    reject(&h, args);
}

#[test]
fn plugin_new_stops_before_creating_the_scaffold() {
    let h = home("plugin-new-settings-tabs", &[PLAIN, ("settings.yaml", TAB)]);
    let dest = h.home.join("new-plugin");
    reject(
        &h,
        &[
            "plugin",
            "new",
            "Sample",
            "--dir",
            dest.to_str().unwrap(),
            "--no-prompt",
        ],
    );
    assert!(!dest.exists());
}

#[test]
fn setup_component_add_checks_defaults_before_installing() {
    // The component command adapter runs in a child with its own synthetic home.
    if let Some(source) = std::env::var_os("CB_SETTINGS_REWRITE_COMPONENT_SOURCE") {
        let added = careerbrew_setup::cli::cmd_plugin_add(&PathBuf::from(source), false);
        if std::env::var_os("CB_SETTINGS_REWRITE_EMPTY_DEFAULTS").is_some() {
            assert!(added.unwrap().contains("added plugin sample"));
        } else {
            assert_eq!(added.unwrap_err().message, MESSAGE);
        }
        return;
    }
    let h = home("component-settings-tabs", &[PLAIN, ("settings.yaml", TAB)]);
    let plugin = source(&h, DEFAULTS_PLUGIN);
    let mut cmd = Command::new(std::env::current_exe().unwrap());
    base(&mut cmd, &h);
    let result = cmd
        .args([
            "--exact",
            "setup_component_add_checks_defaults_before_installing",
        ])
        .env("CB_SETTINGS_REWRITE_COMPONENT_SOURCE", &plugin)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stdout)
    );
    assert!(String::from_utf8_lossy(&result.stdout).contains("1 passed"));
    assert!(!h.data.join("plugins").exists());
    assert!(!h.data.join("plugins.lock.json").exists());
    assert_eq!(
        fs::read_to_string(h.data.join("settings.yaml")).unwrap(),
        TAB
    );
    fs::write(
        plugin.join("careerbrew-plugin.yaml"),
        "name: sample\nversion: '1'\nsettings_defaults: {}\n",
    )
    .unwrap();
    let result = cmd
        .env("CB_SETTINGS_REWRITE_EMPTY_DEFAULTS", "1")
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stdout)
    );
    assert!(h
        .data
        .join("plugins/sample/careerbrew-plugin.yaml")
        .is_file());
    assert_eq!(
        fs::read_to_string(h.data.join("settings.yaml")).unwrap(),
        TAB
    );
}

fn company_home(id: &'static str) -> Home {
    let mut h = home(id, &[PLAIN, ("machine.yaml", "role: corporate\n")]);
    with_env(&mut h, "DO_NOT_TRACK", "0");
    let plugin = source(&h, COMPANY_PLUGIN);
    keep(&h);
    let args = &["plugin", "add", plugin.to_str().unwrap()];
    let installed = observe(&h, args, &Side::Native);
    assert_eq!(installed.code, Some(0), "{}", installed.stdout);
    h
}

#[test]
fn company_telemetry_on_leaves_the_consent_cursor_alone() {
    let h = company_home("company-on-settings-tabs");
    fs::write(
        h.data.join("settings.yaml"),
        format!("{TAB}telemetry_consent: 'no'\ntelemetry: false\n"),
    )
    .unwrap();
    reject(&h, &["telemetry", "on"]);
}

#[test]
fn company_commands_can_initialize_a_cursor_without_rewriting_settings() {
    let h = company_home("company-send-settings-tabs");
    fs::write(h.data.join("settings.yaml"), TAB).unwrap();
    keep(&h);
    for action in ["send", "on"] {
        let got = observe(&h, &["telemetry", action], &Side::Native);
        assert_eq!(got.code, Some(0), "{action}: {}", got.stdout);
        assert!(h.data.join("telemetry-hec.json").is_file());
        assert_eq!(
            fs::read_to_string(h.data.join("settings.yaml")).unwrap(),
            TAB
        );
    }
}
