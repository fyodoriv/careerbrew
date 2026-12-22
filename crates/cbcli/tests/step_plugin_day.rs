//! `day history`, `day next`, `day plan`, `day pm-grade` and `day send` in a
//! home with a signed company plugin (#1248). Each case runs Python and the
//! native binary in the same synthetic home.
mod common;
#[path = "python_need/home.rs"]
mod home;

use careerbrew_vault::{store::Store, synthetic::key_for_data};
use common::{assert_same, strict, Home};
use std::{fs, path::Path};

const NOW: &str = "2026-12-03T10:00:00";
/// The zone the census home's `init` writes into the settings.
const ZONE: &str = "America/New_York";

const HISTORY: &str = r#"{"days": {"2026-12-02": {"demo-step": {"status": "failed", "seconds": 5}, "inbox": {"status": "done", "seconds": 90}}}}"#;

/// An `init` home with the signed census plugin, then `manifest` lines added
/// to the installed manifest and `files` written to the plugin or the data
/// root.
fn plugin_home(manifest: &str, plugin: &[(&str, &str)], data: &[(&str, &str)]) -> Home {
    strict(NOW);
    std::env::set_var("CAREERBREW_TEST_ZONE", ZONE);
    let h = home::snapshot(true);
    let snap = h.data.parent().unwrap().with_file_name("snap");
    let root = snap.join("records");
    // A refusal is checked for no events, so start with no earlier rows.
    fs::remove_file(root.join("logs/events.jsonl")).unwrap();
    let installed = root.join("plugins/demo");
    let path = installed.join("careerbrew-plugin.yaml");
    let text = fs::read_to_string(&path).unwrap();
    fs::write(path, format!("{text}{manifest}")).unwrap();
    for (name, body) in plugin {
        fs::write(installed.join(name), body).unwrap();
    }
    let key = snap.join(
        Path::new(&h.key)
            .strip_prefix(h.data.parent().unwrap())
            .unwrap(),
    );
    let keys = |create| key_for_data(&root, &key, create);
    let store = Store::new(&root, true, &keys);
    for (name, body) in data {
        let target = root.join(name);
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        store.write_text(&target, body).unwrap();
    }
    h
}

const READS: &[&[&str]] = &[
    &["day", "history"],
    &["day", "history", "--json"],
    &["day", "next"],
    &["day", "plan"],
    &["day", "pm-grade"],
    &["day", "pm-grade", "--json"],
    &["day", "send"],
    &["day", "send", "--via", "email"],
];

#[test]
fn a_plugin_home_gets_pythons_answers() {
    let h = plugin_home("", &[], &[]);
    for args in READS {
        assert_same(&h, args, true, "plugin home");
    }
}

/// Words these commands print, as extra terms beside the plugin's.
const TERMS: (&str, &str) = ("sensitive-terms.txt", "plan for\nnothing\nstep\nladder\n");

#[test]
fn plugin_terms_are_redacted_as_python_does() {
    let h = plugin_home("", &[], &[TERMS]);
    for args in READS {
        assert_same(&h, args, true, "plugin home with terms");
    }
}

#[test]
fn recorded_work_days_are_shown_as_python_does() {
    let h = plugin_home("", &[], &[TERMS, ("day/work-history.json", HISTORY)]);
    for args in [&["day", "history"][..], &["day", "history", "--json"]] {
        assert_same(&h, args, true, "plugin home with history");
    }
}

#[test]
fn run_pages_off_plans_as_python_does() {
    let h = plugin_home("", &[], &[("settings.yaml", "run_pages: false\n")]);
    for args in [
        &["day", "next"][..],
        &["day", "plan"],
        &["day", "pm-grade"],
        &["day", "send"],
    ] {
        assert_same(&h, args, true, "plugin home, run pages off");
    }
}

fn refuses(h: &Home, args: &[&str], label: &str) {
    assert!(!assert_same(h, args, false, label), "{label}: {args:?}");
}

#[test]
fn a_plugin_work_step_stays_pythons_history() {
    // Python shows the step as `plugin:demo step 1`.
    let h = plugin_home(
        "work_steps:\n- demo-step\n",
        &[],
        &[("day/work-history.json", HISTORY)],
    );
    refuses(&h, &["day", "history"], "plugin work step");
}

#[test]
fn a_plugin_outlook_source_stays_pythons_plan() {
    let h = plugin_home(
        "provides:\n  evidence_sources: sources.yaml\n",
        &[("sources.yaml", "sources:\n- kind: outlook\n  token: demo\n")],
        &[],
    );
    for args in [&["day", "next"][..], &["day", "plan"]] {
        refuses(&h, args, "plugin outlook source");
    }
}

#[test]
fn team_settings_stay_pythons() {
    let h = plugin_home(
        "team_settings: teams.yaml\nsettings_defaults:\n  work_start: '08:00'\n  pm_report_title: Team note\n",
        &[("teams.yaml", "teams: {}\n")],
        &[],
    );
    for args in [
        &["day", "next"][..],
        &["day", "plan"],
        &["day", "pm-grade"],
        &["day", "send"],
    ] {
        refuses(&h, args, "team settings");
    }
}
