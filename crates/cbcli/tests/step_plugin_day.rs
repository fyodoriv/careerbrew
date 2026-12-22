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

/// The empty-home half of #1483: here only the team check refuses.
#[test]
fn a_teams_work_start_stays_pythons_plan_in_an_empty_home() {
    let h = plugin_home(
        "team_settings: teams.yaml\nsettings_defaults:\n  work_start: '08:00'\n",
        &[("teams.yaml", "example: {}\n")],
        &[],
    );
    for args in [&["day", "next"][..], &["day", "plan"]] {
        refuses(&h, args, "team work start");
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
fn a_plugin_outlook_source_stays_pythons() {
    let h = plugin_home(
        "provides:\n  evidence_sources: sources.yaml\n",
        &[("sources.yaml", "sources:\n- kind: outlook\n  token: demo\n")],
        &[],
    );
    for args in [
        &["day", "next"][..],
        &["day", "plan"],
        &["day", "pm-grade"],
        &["day", "send"],
    ] {
        refuses(&h, args, "plugin outlook source");
    }
}

/// A plaintext home with one task and a plugin, so `day next` and `day plan`
/// run natively unless the plugin says otherwise (#1483).
fn task_home(manifest: &str, plugin: &[(&str, &str)]) -> Home {
    strict(NOW);
    let h = common::prepare_setup(&common::Setup {
        id: "plugin-day-tasks",
        cli: &[],
        files: &[
            (".plaintext", ""),
            (
                "plugins.lock.json",
                r#"{"plugins":{"demo":{"name":"demo","version":"1","origin":"plugin:demo"}}}"#,
            ),
            (
                "settings.yaml",
                "timezone: America/New_York\nrun_pages: false\n",
            ),
            (
                "work/tasks.yaml",
                "tasks:\n- {id: p-a, title: Synthetic task, estimate_h: 1}\n",
            ),
        ],
    });
    std::env::set_var("CAREERBREW_TEST_ZONE", ZONE);
    let root = h._dir.path().join("snap/data/plugins/demo");
    fs::create_dir_all(&root).unwrap();
    fs::write(
        root.join("careerbrew-plugin.yaml"),
        format!("name: demo\nversion: '1'\n{manifest}"),
    )
    .unwrap();
    for (name, body) in plugin {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, body).unwrap();
    }
    h
}

const PLANNER: &[&[&str]] = &[&["day", "next"], &["day", "plan"]];

/// The control of the cases below: the same home is served natively.
#[test]
fn a_task_home_with_a_plugin_is_planned_natively() {
    let h = task_home("", &[]);
    for args in PLANNER {
        assert_same(&h, args, true, "task home with a plugin");
    }
}

fn planner_refuses(manifest: &str, plugin: &[(&str, &str)], label: &str) {
    let h = task_home(manifest, plugin);
    for args in PLANNER {
        common::assert_refused(&h, args, label);
        assert!(!h.data.join("day/plan-2026-12-03.json").exists(), "{label}");
        refuses(&h, args, label);
    }
}

fn team_refuses(default: &str) {
    planner_refuses(
        &format!("team_settings: teams.yaml\nsettings_defaults:\n  {default}\n"),
        &[("teams.yaml", "example: {}\n")],
        default,
    );
}

#[test]
fn a_teams_work_start_stays_pythons_plan() {
    team_refuses("work_start: '08:00'");
}

#[test]
fn a_teams_ladder_stays_pythons_plan() {
    team_refuses("ladder: generic-swe");
}

#[test]
fn a_teams_project_priority_stays_pythons_plan() {
    team_refuses("project_priority: [alpha]");
}

#[test]
fn a_replaced_ladder_stays_pythons_plan() {
    let base =
        fs::read_to_string(common::repo().join("knowledge/ladders/generic-swe.yaml")).unwrap();
    planner_refuses(
        "provides:\n  ladders: ladders\n",
        &[("ladders/generic-swe.yaml", base.as_str())],
        "replaced ladder",
    );
}
