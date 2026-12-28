//! `day history`, `day next`, `day plan`, `day pm-grade` and `day send` in a
//! home with a signed company plugin (#1248). Each case runs Python and the
//! native binary in the same synthetic home.
mod common;
#[path = "python_need/home.rs"]
mod home;
#[path = "common/oracle.rs"]
mod oracle;
#[path = "common/terminal.rs"]
mod terminal;

use careerbrew_vault::{store::Store, synthetic::key_for_data};
use common::{strict, Home};
use oracle::assert_same;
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
    let mut h = home::snapshot(true);
    common::with_env(&mut h, "TZ", ZONE);
    home::stable_release(&mut h);
    let snap = h.data.parent().unwrap().with_file_name("snap");
    let root = snap.join("records");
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
fn a_plugins_own_terms_are_redacted_as_python_does() {
    let terms = "plan for\nnothing\nsent\nSlack\n";
    let h = plugin_home("", &[("terms.txt", terms)], &[]);
    for args in READS {
        let (want, _) = oracle::compare_live(&h, args, true, "plugin terms");
        if args[1] == "send" {
            assert!(want.stdout.contains("[REDACTED]"), "{args:?}");
        }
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

const LOCK: (&str, &str) = (
    "plugins.lock.json",
    r#"{"plugins":{"demo":{"name":"demo","version":"1","origin":"plugin:demo"}}}"#,
);
const MANIFEST: &str = "plugins/demo/careerbrew-plugin.yaml";
const HEAD: &str = "name: demo\nversion: '1'\n";
const SETTINGS: (&str, &str) = ("settings.yaml", "timezone: America/New_York\n");
const TEAMS: (&str, &str) = ("plugins/demo/teams.yaml", "example: {}\n");

/// A plaintext home that holds only `files`.
fn written_home(files: &[(&str, &str)]) -> Home {
    strict(NOW);
    let mut h = oracle::prepare_setup(&common::Setup {
        id: "plugin-day-written",
        cli: &[],
        files: &[(".plaintext", "")],
    });
    common::with_env(&mut h, "TZ", ZONE);
    common::native_checkout(&mut h);
    for (name, body) in files {
        let path = h._dir.path().join("snap/data").join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, body).unwrap();
    }
    h
}

/// Every read refuses the home and writes nothing.
fn all_refuse(h: &Home, reads: &[&[&str]], label: &str) {
    for args in reads {
        common::assert_refused_unwritten(h, args, label);
    }
}

fn team_manifest(default: &str) -> String {
    format!("{HEAD}team_settings: teams.yaml\nsettings_defaults:\n  {default}\n")
}

/// Python stops on this default. For `day history` only the team layers
/// see it: the home holds nothing else that Rust refuses.
#[test]
fn a_bad_team_default_stays_pythons() {
    let manifest = team_manifest("work_days: [sat]");
    let h = written_home(&[LOCK, SETTINGS, TEAMS, (MANIFEST, &manifest)]);
    all_refuse(&h, READS, "bad team default");
}

#[test]
fn a_missing_selected_team_uses_pythons_defaults() {
    let settings = "timezone: America/New_York\nselected_team: nosuch\n";
    let h = written_home(&[LOCK, (MANIFEST, HEAD), ("settings.yaml", settings)]);
    for args in READS {
        oracle::assert_same(&h, args, true, "saved team is missing");
    }
}

#[test]
fn a_broken_manifest_or_lock_stays_pythons() {
    let h = written_home(&[LOCK, SETTINGS, (MANIFEST, "name: [\n")]);
    all_refuse(&h, READS, "broken manifest");
    let lock = ("plugins.lock.json", "{not json");
    let h = written_home(&[lock, SETTINGS, (MANIFEST, HEAD)]);
    all_refuse(&h, READS, "broken lock");
}

/// The plan reads no plugin file that no lock names, so it is Python's plan.
#[test]
fn plugin_files_without_a_lock_stay_pythons() {
    let h = written_home(&[SETTINGS, ("plugins/demo/x.yaml", "a: 1\n")]);
    let label = "plugin file without a lock";
    for args in READS {
        if matches!(args[1], "next" | "plan") {
            assert_same(&h, args, true, label);
        } else {
            all_refuse(&h, &[args], label);
        }
    }
}

#[test]
fn a_lock_without_its_plugin_folder_stays_pythons() {
    // Rust hands over before the plugin reader would create the folder.
    let h = written_home(&[LOCK, SETTINGS]);
    all_refuse(&h, READS, "lock without a plugin folder");
}

/// Python's manifest check stops on an absolute pattern, before any glob.
#[test]
fn an_absolute_skills_pattern_stays_pythons() {
    let manifest = format!("{HEAD}provides:\n  skills: /tmp/*\n");
    let h = written_home(&[LOCK, SETTINGS, (MANIFEST, &manifest)]);
    all_refuse(&h, READS, "absolute skills pattern");
}

/// The team's work days set the date of the PM lock that `day history` makes.
#[test]
fn native_history_uses_the_teams_work_days() {
    let manifest = team_manifest("work_days: [5, 6]");
    let h = written_home(&[LOCK, SETTINGS, TEAMS, (MANIFEST, &manifest)]);
    assert_same(&h, &["day", "history"], true, "team work days");
}

#[test]
fn history_prefers_saved_work_days_over_the_team() {
    let manifest = team_manifest("work_days: [5, 6]");
    let h = written_home(&[
        LOCK,
        (
            "settings.yaml",
            "timezone: America/New_York\nwork_days: [1]\n",
        ),
        TEAMS,
        (MANIFEST, &manifest),
    ]);
    let out = common::observe(&h, &["day", "history", "--json"], &common::Side::Native);
    assert_eq!(out.code, Some(0), "{}", out.stdout);
    assert!(h.data.join("day/.pm-sent-2026-12-01.lock").exists());
}

#[test]
fn competency_answers_use_the_team_ladder_unless_overridden() {
    let manifest = team_manifest("ladder: generic-swe");
    let ladder = fs::read_to_string(common::repo().join("knowledge/ladders/generic-swe.yaml"))
        .unwrap()
        .replace("id: generic-swe", "id: sample-team")
        .replace("id: delivery", "id: sample-delivery");
    for (local, answer) in [
        ("", "sample-delivery"),
        ("ladder: generic-swe\n", "delivery"),
    ] {
        let settings = format!("timezone: America/New_York\nselected_team: example\n{local}");
        let h = written_home(&[
            LOCK,
            (MANIFEST, &manifest),
            (TEAMS.0, "example:\n  ladder: sample-team\n"),
            ("settings.yaml", &settings),
            ("ladders/sample-team.yaml", &ladder),
            (
                "work/tasks.yaml",
                "tasks:\n- id: t001\n  title: Synthetic task\n",
            ),
            (
                "day/inbox.json",
                r#"{"items":[{"data":{"task":"t001"},"id":"competency-aaaa0000","kind":"competency","status":"open","type":"question"}]}"#,
            ),
        ]);
        let out = common::observe(
            &h,
            &["day", "answer", "competency-aaaa0000", answer],
            &common::Side::Native,
        );
        assert_eq!(out.code, Some(0), "{}", out.stdout);
        let tasks = fs::read_to_string(h.data.join("work/tasks.yaml")).unwrap();
        assert!(tasks.contains(&format!("- {answer}")), "{tasks}");
    }
}

#[test]
fn a_lock_entry_without_an_origin_stays_pythons_history() {
    let lock = (
        "plugins.lock.json",
        r#"{"plugins":{"demo":{"name":"demo","version":"1"}}}"#,
    );
    let h = written_home(&[lock, SETTINGS, (MANIFEST, HEAD)]);
    refuses(&h, &["day", "history"], "lock without origin");
}

#[test]
fn an_escaped_outlook_source_is_read_like_python() {
    let manifest = format!("{HEAD}provides:\n  evidence_sources: s.yaml\n");
    let source = "connectors:\n- {kind: \"\\x6futlook\", name: a, token: env:DEMO}\n";
    let h = written_home(&[
        LOCK,
        SETTINGS,
        (MANIFEST, &manifest),
        ("plugins/demo/s.yaml", source),
    ]);
    for args in SERVED {
        // The grade and the send of a day not yet saved stay Python's.
        let plan = matches!(args[1], "next" | "plan");
        assert_same(&h, args, plan, "escaped outlook");
    }
}

#[test]
fn the_planner_skips_a_plugin_outlook_source_without_credentials() {
    let manifest = format!("{HEAD}provides:\n  evidence_sources: sources\n");
    let source = "sources:\n- {kind: outlook, name: a}\n";
    let h = written_home(&[
        LOCK,
        SETTINGS,
        (MANIFEST, &manifest),
        ("plugins/demo/sources/a.yaml", source),
    ]);
    for args in PLANNER {
        let got = common::observe(&h, args, &common::Side::Native);
        assert_eq!(got.code, Some(0), "{args:?}");
        let mut files = Vec::new();
        let input = h._dir.path().join("snap/data");
        common::walk(&input, &input, &mut files);
        files.push("day/plan-2026-12-03.json 204 6176a0f20d1d259e".to_owned());
        let mut events =
            vec![r#"event": "day.plan";meetings": 0;status": "ok";tasks": 0;v": "0.1.0";"#];
        if args[1] == "next" {
            assert_eq!(
                got.stdout,
                "next: 450 min free and nothing fits: review a PR or clear your inbox.\n"
            );
            events.push(
                r#"command": "day.next";event": "cli.run";status": "ok";v": "0.1.0";via": "cli";"#,
            );
        } else {
            assert_eq!(got.stdout, concat!(
                "page: <root>/live/data/out/reports/day-plan-20261203-100000.html\n",
                "day-plan: ok: plan for 2026-12-03: 0 meeting(s), 450 free min, 360 focus min, estimates x1.0; ",
                "1 done, 0 blocker(s), 1 next action(s); next: careerbrew data edit day/calendars.yaml (agents: careerbrew report latest --json)\n"
            ));
            files.extend(
                [
                    "out/reports/day-plan-20261203-100000.html 4615 bd8db0918cfa3c60",
                    "out/reports/day-plan-20261203-100000.json 892 b783dfd2bfaf0859",
                    "out/reports/latest.html 4615 bd8db0918cfa3c60",
                    "out/reports/latest.json 892 b783dfd2bfaf0859",
                ]
                .map(str::to_owned),
            );
            events.extend([
                r#"blockers": 0;command": "day-plan";done": 1;event": "report.write";next": 1;status": "ok";v": "0.1.0";"#,
                r#"command": "day.plan";event": "cli.run";saves": "day_plan";status": "ok";v": "0.1.0";via": "cli";"#,
            ]);
        }
        files.sort();
        assert_eq!(got.files, files, "{args:?}");
        assert_eq!(got.events, events, "{args:?}");
    }
}

#[test]
fn a_broken_plugin_ladder_stays_pythons_plan() {
    let manifest = format!("{HEAD}provides:\n  ladders: ladders\n");
    let h = written_home(&[
        LOCK,
        SETTINGS,
        (MANIFEST, &manifest),
        ("plugins/demo/ladders/x.yaml", "name: [\n"),
    ]);
    all_refuse(&h, PLANNER, "broken ladder");
}

/// Team work-hour defaults, including a user's start beside a team's end.
const HOURS: &[(&str, &str)] = &[
    ("work_start: '08:00'", ""),
    ("work_end: '15:00'", ""),
    ("work_days: [5, 6]", ""),
    ("work_wrap_minutes: 90", ""),
    ("work_end: '15:00'", "work_start: '08:00'\n"),
];

/// A Saturday, a work day only for the weekend team.
const SATURDAY: &str = "2026-12-05T10:00:00";

fn team_home(default: &str, personal: &str, tasks: bool) -> Home {
    let manifest = team_manifest(default);
    let settings = format!("timezone: America/New_York\nrun_pages: false\n{personal}");
    let mut files = vec![LOCK, TEAMS, (MANIFEST, manifest.as_str())];
    files.push(("settings.yaml", settings.as_str()));
    if tasks {
        files.push(TASKS);
    }
    let mut h = written_home(&files);
    if default.starts_with("work_days") {
        common::with_env(&mut h, "CAREERBREW_NOW", SATURDAY);
    }
    h
}

#[test]
fn wrap_with_a_business_grant_matches_python() {
    let manifest = format!(
        "{HEAD}team_settings: teams.yaml\nsettings_defaults:\n  work_end: '15:00'\npolicy:\n  agent_may_read_business: true\n"
    );
    let home = written_home(&[LOCK, TEAMS, (MANIFEST, &manifest), SETTINGS]);
    for args in [
        &["day", "wrap", "--json"][..],
        &["day", "wrap", "--hold"],
        &["day", "wrap", "--at", "16:30"],
    ] {
        assert_same(
            &home,
            args,
            true,
            "team wrap with an explicit business grant",
        );
    }
}

#[test]
fn a_teams_wrap_hold_matches_python_and_is_saved() {
    let h = plugin_home(
        "team_settings: teams.yaml\nsettings_defaults:\n  work_end: '15:00'\n  notify_min_priority: 2",
        &[("teams.yaml", "example: {}\n")],
        &[],
    );
    let args = ["day", "wrap", "--hold"];
    assert_same(&h, &args, true, "plugin wrap hold");
    let path = h.data.join("day/work-2026-12-03.json");
    let keys = |create| key_for_data(&h.data, Path::new(&h.key), create);
    let stored = Store::new(&h.data, true, &keys);
    let text = stored.read_text(&path, None, false).unwrap().unwrap();
    let row: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(row["wrap_control"]["hold"], true);
}

#[test]
fn a_teams_work_hours_match_python_in_an_empty_home() {
    for (default, personal) in HOURS {
        let h = team_home(default, personal, false);
        for args in PLANNER {
            assert_same(&h, args, true, default);
        }
    }
}

fn refuses(h: &Home, args: &[&str], label: &str) {
    assert!(!assert_same(h, args, false, label), "{label}: {args:?}");
}

#[test]
fn a_plugin_work_step_is_labelled_as_python_does() {
    // Python shows the step as `plugin:demo step 1`.
    let h = plugin_home(
        "work_steps:\n- demo-step\n",
        &[],
        &[("day/work-history.json", HISTORY)],
    );
    oracle::assert_same(&h, &["day", "history"], true, "plugin work step");
}

/// `day next` and `day plan` read the plugin's Outlook source natively. The
/// other two commands still leave that home to Python.
#[test]
fn a_plugin_outlook_source_is_planned_as_python_does() {
    let h = plugin_home(
        "provides:\n  evidence_sources: sources.yaml\n",
        &[("sources.yaml", "sources:\n- kind: outlook\n  token: demo\n")],
        &[],
    );
    for args in [&["day", "next"][..], &["day", "plan"]] {
        assert_same(&h, args, true, "plugin outlook source");
    }
    for args in [&["day", "pm-grade"][..], &["day", "send"]] {
        refuses(&h, args, "plugin outlook source");
    }
}

const TASKS: (&str, &str) = (
    "work/tasks.yaml",
    "tasks:\n- {id: p-a, title: Synthetic task, estimate_h: 1}\n",
);

/// A plaintext home with one task and a plugin, so the planner runs natively
/// unless the plugin says otherwise (#1483).
fn task_home(manifest: &str, plugin: &[(&str, &str)]) -> Home {
    let manifest = format!("{HEAD}{manifest}");
    let paths: Vec<String> = plugin
        .iter()
        .map(|(name, _)| format!("plugins/demo/{name}"))
        .collect();
    let settings = "timezone: America/New_York\nrun_pages: false\n";
    let mut files = vec![
        LOCK,
        TASKS,
        ("settings.yaml", settings),
        (MANIFEST, manifest.as_str()),
    ];
    let bodies = plugin.iter().map(|file| file.1);
    files.extend(paths.iter().map(String::as_str).zip(bodies));
    written_home(&files)
}

const PLANNER: &[&[&str]] = &[&["day", "next"], &["day", "plan"]];
/// The planner and the two reads that rank and grade its day.
const SERVED: &[&[&str]] = &[
    &["day", "next"],
    &["day", "plan"],
    &["day", "pm-grade"],
    &["day", "send"],
];

/// The control of the cases below: the same home is served natively.
#[test]
fn a_task_home_with_a_plugin_is_planned_natively() {
    let h = task_home("", &[]);
    for args in SERVED {
        assert_same(&h, args, true, "task home with a plugin");
    }
}

fn team_matches(default: &str, personal: &str) {
    let home = team_home(default, personal, true);
    for args in PLANNER.iter().copied().chain([&["day", "pm-grade"][..]]) {
        assert_same(&home, args, true, default);
    }
    assert_same(&home, &["day", "send"], true, default);
}

#[test]
fn a_teams_work_start_matches_python() {
    team_matches(HOURS[0].0, HOURS[0].1);
}

#[test]
fn a_teams_work_end_matches_python() {
    team_matches(HOURS[1].0, HOURS[1].1);
}

#[test]
fn a_weekend_team_matches_python() {
    team_matches(HOURS[2].0, HOURS[2].1);
}

#[test]
fn a_teams_wrap_time_matches_python() {
    team_matches(HOURS[3].0, HOURS[3].1);
}

#[test]
fn a_personal_start_beside_a_teams_end_matches_python() {
    team_matches(HOURS[4].0, HOURS[4].1);
}

#[test]
fn a_team_using_the_builtin_ladder_matches_python() {
    team_matches("ladder: generic-swe", "");
}

#[test]
fn a_team_plan_for_another_date_matches_python() {
    let home = team_home(HOURS[0].0, HOURS[0].1, true);
    for date in ["2026-12-02", "2026-12-03", "2026-12-04"] {
        assert_same(
            &home,
            &["day", "plan", "--date", date],
            true,
            "a dated plan with team hours and a task",
        );
    }
}

#[test]
fn a_teams_project_priority_matches_python() {
    team_matches("project_priority: ['alpha=*task*']", "");
    let home = team_home("project_priority: ['alpha=*task*']", "", true);
    terminal::assert_same_tty(
        &home,
        &["day", "next"],
        "the next task title on an owner's terminal with a team",
    );
}

#[test]
fn a_team_email_preview_uses_the_saved_draft_and_settings() {
    let home = team_home(
        "pm_report_title: Team update",
        "pm_email: owner@example.com\npm_send_via: email\n",
        true,
    );
    let draft = home._dir.path().join("snap/data/day/pm-2026-12-03.md");
    fs::create_dir_all(draft.parent().unwrap()).unwrap();
    fs::write(draft, "Today:\n- Shipped a synthetic fix.\n").unwrap();
    for args in [&["day", "send", "--via", "email"][..], &["day", "send"][..]] {
        let (want, _) = oracle::compare_live(
            &home,
            args,
            true,
            "a saved team PM draft becomes a mailto link",
        );
        assert!(
            want.stdout.contains("owner%40example.com")
                || want.stdout.contains("owner@example.com"),
            "{want:?}"
        );
        assert!(want.stdout.contains("Team%20update"));
    }
}

#[test]
fn standup_uses_the_teams_saved_window() {
    let home = team_home("standup_time: '08:30'", "", false);
    let args = &["work", "standup"];
    let (want, _) = oracle::compare_live(&home, args, true, "team standup time");
    assert!(want.stdout.contains("08:30"), "{want:?}");
    let personal = team_home("standup_time: '08:30'", "standup_time: '09:15'\n", false);
    let (want, _) = oracle::compare_live(&personal, args, true, "personal standup time");
    assert!(want.stdout.contains("09:15"), "{want:?}");
}

#[test]
fn a_teams_work_plan_uses_inherited_project_priority() {
    let home = team_home("project_priority: ['alpha=*task**']", "", true);
    assert_same(&home, &["work", "plan"], true, "team work plan");
    let personal = team_home(
        "project_priority: ['alpha=*task**']",
        "project_priority: []\n",
        true,
    );
    assert_same(
        &personal,
        &["work", "plan"],
        true,
        "personal project priority overrides the team",
    );
}

#[test]
fn a_work_plan_uses_the_team_target_and_business_policy() {
    let team = team_home("target_level: staff", "", true);
    assert_same(&team, &["work", "plan"], true, "the team promotion target");

    let manifest = format!("{HEAD}policy:\n  agent_may_read_business: true\n");
    let grant = written_home(&[LOCK, (MANIFEST, &manifest), SETTINGS, TASKS]);
    let (expected, _) = oracle::compare_live(
        &grant,
        &["work", "plan"],
        true,
        "the explicit business grant shows work plan titles",
    );
    assert!(expected.stdout.contains("Synthetic task"), "{expected:?}");
}

#[test]
fn an_unclosed_priority_bracket_matches_a_literal_bracket() {
    let home = team_home("project_priority: ['alpha=*[draft']", "", true);
    let path = home._dir.path().join("snap/data/work/tasks.yaml");
    fs::write(path, TASKS.1.replace("Synthetic task", "'Review [draft'")).unwrap();
    let (expected, _) = oracle::compare_live(
        &home,
        &["work", "plan"],
        true,
        "unclosed bracket from a team priority",
    );
    let control = team_home("project_priority: []", "", true);
    let path = control._dir.path().join("snap/data/work/tasks.yaml");
    fs::write(path, TASKS.1.replace("Synthetic task", "'Review [draft'")).unwrap();
    let (unranked, _) = oracle::compare_live(&control, &["work", "plan"], true, "unranked control");
    assert_ne!(
        expected.stdout, unranked.stdout,
        "the pattern must add a bonus"
    );
}

#[test]
fn grading_with_inherited_project_priorities_matches_pythons_grade_events() {
    let home = team_home("project_priority: ['alpha=*task*']", "", true);
    let projects = home._dir.path().join("snap/data/work/projects.yaml");
    fs::write(projects, "projects: {alpha: {tasks: [p-a], sources: []}}\n").unwrap();
    let (expected, _) = oracle::compare_live(
        &home,
        &["day", "pm-grade", "--json", "--record"],
        true,
        "grade an inherited project priority through the full day log",
    );
    assert_eq!(
        expected
            .events
            .iter()
            .filter(|row| row.contains("work.ladder_grade"))
            .count(),
        2,
        "{expected:?}",
    );
}

#[test]
fn a_replaced_ladder_plans_and_grades_as_python_does() {
    let base =
        fs::read_to_string(common::repo().join("knowledge/ladders/generic-swe.yaml")).unwrap();
    let h = task_home(
        "provides:\n  ladders: ladders\n",
        &[("ladders/generic-swe.yaml", base.as_str())],
    );
    for args in PLANNER.iter().copied().chain([&["day", "pm-grade"][..]]) {
        assert_same(&h, args, true, "replaced ladder");
    }
    common::assert_refused_unwritten(&h, &["day", "send"], "replaced ladder send");
}
