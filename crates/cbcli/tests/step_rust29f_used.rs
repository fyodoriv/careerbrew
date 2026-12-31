//! `careerbrew start` in a home in daily use (#1835): parity with the Python
//! CLI in synthetic homes with tasks, goals and open inbox items.
//!
//! Its own suite, so the answers record on Linux.
mod common;
// Refresh supplies its own comparison for clock and usage fields.
#[allow(dead_code)]
#[path = "common/oracle.rs"]
mod oracle;
#[allow(dead_code)]
#[path = "common/refresh.rs"]
mod refresh;

use common::*;
use refresh::*;

const NOW: &str = "2026-11-30T09:00:00";
const PLAIN: (&str, &str) = (".plaintext", "");
const ARGS: &[&str] = &["start", "--no-watch", "--no-web"];

const USED_TASKS: (&str, &str) = (
    "work/tasks.yaml",
    "tasks:\n- id: t1\n  title: Ship the parser cleanup\n  status: open\n  due: '2026-11-27'\n  estimate_h: 2\n  source: user\n- id: t2\n  title: Synthetic follow-up\n  status: open\n  source: user\n",
);
const USED_QUESTION: (&str, &str) = (
    "day/inbox.json",
    "{\"items\": [{\"id\": \"q1\", \"type\": \"question\", \"kind\": \"competency\", \"text\": \"Synthetic?\", \"status\": \"open\"}]}",
);
const USED_GOALS: (&str, &str) = (
    "goals.yaml",
    "queue:\n- {id: g1, kind: learn, title: Synthetic graphs, topics: [graphs], minutes_per_day: 90}\n",
);

const LINE_TERMS: (&str, &str) = ("profile.yaml", "sensitive: [default, verify]\n");
const CHECKLIST_TERM: (&str, &str) = ("profile.yaml", "sensitive: [checklist]\n");
const PROFILE: (&str, &str) = (
    "profile.yaml",
    "name: Synthetic Person\nemployer: Globexum\ncurrent_level: 3\n",
);
/// A profile term that the printed `next:` command holds.
const COMMAND_TERM: (&str, &str) = ("profile.yaml", "employer: answer\n");
/// Two spaces, a profile term and more than 300 characters.
const LONG_TASK: (&str, &str) = (
    "work/tasks.yaml",
    "tasks:\n- id: t1\n  title: 'Ship  the Globexum parser xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx'\n  status: open\n  due: '2026-11-27'\n  estimate_h: 2\n  source: user\n",
);
const BROKEN_QUESTION: (&str, &str) = (
    "day/inbox.json",
    "{\"items\": [{\"id\": \"q1\", \"type\": \"question\", \"kind\": \"competency\", \"text\": \"Synthetic  Globexum\\nsecond line?\", \"status\": \"open\"}]}",
);
const MANY_PROPOSALS: (&str, &str) = (
    "day/inbox.json",
    "{\"items\": [{\"id\": \"p1\", \"type\": \"proposal\", \"kind\": \"task-done\", \"text\": \"Synthetic proposal 1\", \"why\": \"Synthetic\", \"status\": \"open\"},{\"id\": \"p2\", \"type\": \"proposal\", \"kind\": \"task-done\", \"text\": \"Synthetic proposal 2\", \"why\": \"Synthetic\", \"status\": \"open\"},{\"id\": \"p3\", \"type\": \"proposal\", \"kind\": \"task-done\", \"text\": \"Synthetic proposal 3\", \"why\": \"Synthetic\", \"status\": \"open\"},{\"id\": \"p4\", \"type\": \"proposal\", \"kind\": \"task-done\", \"text\": \"Synthetic proposal 4\", \"why\": \"Synthetic\", \"status\": \"open\"},{\"id\": \"p5\", \"type\": \"proposal\", \"kind\": \"task-done\", \"text\": \"Synthetic proposal 5\", \"why\": \"Synthetic\", \"status\": \"open\"},{\"id\": \"p6\", \"type\": \"proposal\", \"kind\": \"task-done\", \"text\": \"Synthetic proposal 6\", \"why\": \"Synthetic\", \"status\": \"open\"},{\"id\": \"p7\", \"type\": \"proposal\", \"kind\": \"task-done\", \"text\": \"Synthetic proposal 7\", \"why\": \"Synthetic\", \"status\": \"open\"},{\"id\": \"p8\", \"type\": \"proposal\", \"kind\": \"task-done\", \"text\": \"Synthetic proposal 8\", \"why\": \"Synthetic\", \"status\": \"open\"},{\"id\": \"p9\", \"type\": \"proposal\", \"kind\": \"task-done\", \"text\": \"Synthetic proposal 9\", \"why\": \"Synthetic\", \"status\": \"open\"},{\"id\": \"p10\", \"type\": \"proposal\", \"kind\": \"task-done\", \"text\": \"Synthetic proposal 10\", \"why\": \"Synthetic\", \"status\": \"open\"},{\"id\": \"p11\", \"type\": \"proposal\", \"kind\": \"task-done\", \"text\": \"Synthetic proposal 11\", \"why\": \"Synthetic\", \"status\": \"open\"},{\"id\": \"p12\", \"type\": \"proposal\", \"kind\": \"task-done\", \"text\": \"Synthetic proposal 12\", \"why\": \"Synthetic\", \"status\": \"open\"},{\"id\": \"p13\", \"type\": \"proposal\", \"kind\": \"task-done\", \"text\": \"Synthetic proposal 13\", \"why\": \"Synthetic\", \"status\": \"open\"},{\"id\": \"goal-1\", \"type\": \"proposal\", \"kind\": \"goal\", \"text\": \"Synthetic goal proposal\", \"why\": \"Synthetic\", \"status\": \"open\"}]}",
);
const DONE_TODAY: (&str, &str) = (
    "work/tasks.yaml",
    "tasks:\n- id: t1\n  title: Synthetic shipped task\n  status: done\n  done_at: '2026-11-30T08:00:00'\n  source: user\n- id: t2\n  title: Synthetic follow-up\n  status: open\n  source: user\n",
);
const DONE_RESULTS: (&str, &str) = (
    "day/2026-11-30.jsonl",
    "{\"id\": \"r1\", \"kind\": \"note\", \"title\": \"Synthetic shipped thing\", \"at\": \"2026-11-30T08:00:00\"}\n",
);
const SHIPPED_TODAY: (&str, &str) = (
    "day/2026-11-30.jsonl",
    "{\"id\": \"pr:sample/demo#1\", \"kind\": \"pr\", \"title\": \"A sample change\", \"at\": \"2026-11-30T08:00:00\"}\n",
);
const DISMISSED_GOALS: (&str, &str) = (
    "day/inbox.json",
    "{\"items\": [{\"id\": \"a\", \"type\": \"proposal\", \"kind\": \"goal\", \"status\": \"dismissed\", \"data\": {}, \"decided_at\": \"2026-11-18T10:00:00+00:00\"}, {\"id\": \"b\", \"type\": \"proposal\", \"kind\": \"goal\", \"status\": \"dismissed\", \"data\": {}, \"decided_at\": \"2026-11-18T10:00:00+00:00\"}, {\"id\": \"c\", \"type\": \"proposal\", \"kind\": \"goal\", \"status\": \"dismissed\", \"data\": {}, \"decided_at\": \"2026-11-18T10:00:00+00:00\"}]}",
);
const RESET_GOALS: (&str, &str) = (
    "day/signal-resets.json",
    "{\"resets\": {\"goal|careerbrew\": \"2026-11-20T10:00:00+00:00\"}}",
);
const PAUSED: (&str, &str) = ("day/watch.json", "{\"state\": \"paused\"}");

const SAVED_NOTICES: (&str, &str) = (
    "day/notifications.json",
    "{\"items\": [{\"id\": \"n1\", \"key\": \"synthetic:1\", \"status\": \"dismissed\"}]}",
);

/// The pinned Python runs from another checkout than the built program.
fn used(
    id: &'static str,
    cli: &'static [&'static [&'static str]],
    files: &'static [(&'static str, &'static str)],
) -> Home {
    let mut h = home(Setup { id, cli, files }, false);
    native_checkout(&mut h);
    h
}

fn chosen_team(id: &'static str, selected: &str, teams: Option<&str>) -> Home {
    let h = used(id, &[&["init"]], &[PLAIN, USED_TASKS]);
    std::fs::write(h.data.join("settings.yaml"), selected).unwrap();
    if let Some(text) = teams {
        let root = h.data.join("plugins/demo");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(
            h.data.join("plugins.lock.json"),
            r#"{"plugins":{"demo":{"name":"demo","version":"1","origin":"plugin:demo"}}}"#,
        )
        .unwrap();
        std::fs::write(root.join("careerbrew-plugin.yaml"),
            "name: demo\nversion: '1'\nteam_settings: teams.yaml\nsettings_defaults:\n  work_start: '10:00'\n").unwrap();
        std::fs::write(root.join("teams.yaml"), text).unwrap();
    }
    keep(&h);
    h
}

const SELECTED: &str = "selected_team: example\n";
const HOURS: &str = "example:\n  work_start: '11:00'\n  work_end: '15:00'\n";

fn start_reason(h: &Home) -> std::process::Output {
    let mut cmd = std::process::Command::new(BIN);
    base(&mut cmd, h);
    cmd.args(ARGS)
        .env("CAREERBREW_NATIVE_REASON", "1")
        .output()
        .unwrap()
}

#[test]
fn start_uses_personal_then_team_then_plugin_hours() {
    strict(NOW);
    for (id, selected, teams) in [
        ("chosen-no-plugin", SELECTED, None),
        ("future-team", SELECTED, Some("example:\n  future_setting: enabled\n")),
        ("chosen-hours", SELECTED, Some(HOURS)),
        ("chosen-missing-hours", "selected_team: absent\n", Some(HOURS)),
        ("chosen-workflow", SELECTED, Some("example:\n  work_days: [0, 2, 4]\n  standup_minutes: 10\n  notify_min_priority: 2\n")),
        ("chosen-null", "selected_team: null\n", Some(HOURS)),
        (
            "chosen-personal",
            "selected_team: example\nwork_start: '12:00'\n",
            Some(HOURS),
        ),
    ] {
        let h = chosen_team(id, selected, teams);
        let got = start_reason(&h);
        assert!(got.status.success(), "{id}: {got:?}");
        restore(&h);
        same(&h, ARGS, false, id);
    }
}

#[test]
fn start_accepts_an_empty_lock_without_a_plugin_directory() {
    strict(NOW);
    let h = chosen_team("empty-plugin-lock", "", None);
    std::fs::write(h.data.join("plugins.lock.json"), r#"{"plugins":{}}"#).unwrap();
    keep(&h);
    same(&h, ARGS, false, "empty-plugin-lock");
}

#[test]
fn a_start_warns_only_about_project_links_the_plugin_tracks() {
    strict(NOW);
    let args = &["start", "--no-watch", "--no-web", "--no-refresh"];
    for (id, pages) in [("plugin-links-text", false), ("plugin-links-page", true)] {
        let h = chosen_team(id, &format!("{SELECTED}run_pages: {pages}\n"), Some(HOURS));
        std::fs::write(h.data.join("plugins/demo/careerbrew-plugin.yaml"),
            "name: demo\nversion: '1'\nteam_settings: teams.yaml\npolicy:\n  allowed_hosts: [read.example.org]\n").unwrap();
        std::fs::write(h.data.join("work/projects.yaml"),
            "projects:\n  parser:\n    tasks: [t1]\n    sources:\n    - {kind: url, ref: 'https://read.example.org/a', checked_at: null, status: ''}\n    - {kind: url, ref: 'https://skip.example.org/b', checked_at: null, status: ''}\n").unwrap();
        keep(&h);
        let (result, _) = oracle::compare_live(&h, args, true, id);
        assert_eq!(result.code, Some(0), "{result:?}");
        if pages {
            let summary = report(&h, "latest.json");
            assert_eq!(
                serde_json::from_str::<serde_json::Value>(&summary).unwrap()["counts"]
                    ["stale_sources"],
                1,
                "{summary}"
            );
        } else {
            assert!(result.stdout.contains("read.example.org/a"), "{result:?}");
            assert!(!result.stdout.contains("skip.example.org/b"), "{result:?}");
        }
    }
}

#[test]
fn the_team_target_changes_the_leadership_gap_on_the_plan() {
    strict(NOW);
    for (id, selected, gap) in [
        ("chosen-missing", "selected_team: absent\n", false),
        ("chosen-target", SELECTED, true),
    ] {
        let h = chosen_team(id, selected, Some("example:\n  target_level: staff\n"));
        // The same notes meet the senior bar but fall short of staff.
        std::fs::write(h.data.join("work/evidence.jsonl"), concat!(
            r#"{"id":"e1","kind":"note","title":"First session","tags":["leadership"],"at":"2026-11-20T09:00:00+00:00"}"#, "\n",
            r#"{"id":"e2","kind":"note","title":"Second session","tags":["leadership"],"at":"2026-11-23T09:00:00+00:00"}"#, "\n",
        )).unwrap();
        std::fs::write(
            h.data.join(USED_TASKS.0),
            USED_TASKS
                .1
                .replace("id: t2", "id: t2\n  competencies: [leadership]"),
        )
        .unwrap();
        keep(&h);
        let got = start_reason(&h);
        assert!(got.status.success(), "{id}: {got:?}");
        let plan: serde_json::Value = serde_json::from_slice(
            &std::fs::read(h.data.join("day/plan-2026-11-30.json")).unwrap(),
        )
        .unwrap();
        let task = plan["schedule"]
            .as_array()
            .unwrap()
            .iter()
            .find(|slot| slot["task"] == "t2")
            .unwrap();
        assert_eq!(
            task["reason"]
                .as_str()
                .unwrap()
                .contains("closes promotion gap leadership"),
            gap,
            "{id}: {task}"
        );
        restore(&h);
        same(&h, ARGS, false, id);
    }
}

#[test]
fn a_start_uses_the_team_without_tasks_or_a_refresh() {
    strict(NOW);
    let id = "chosen-plain";
    let h = used(id, &[&["init"]], &[PLAIN, ("settings.yaml", SELECTED)]);
    same(&h, ARGS, false, id);
    let h = chosen_team("chosen-no-refresh", SELECTED, Some(HOURS));
    oracle::assert_same(
        &h,
        &["start", "--no-watch", "--no-web", "--no-refresh"],
        true,
        "chosen-no-refresh",
    );
}

#[test]
fn a_start_reads_only_the_sources_list() {
    strict(NOW);
    for (id, text) in [
        ("chosen-empty-sources", "# No sources yet\n"),
        ("chosen-skip-source", "sources:\n- kind: future_source\n"),
        (
            "chosen-source-notes",
            "notes: plugin settings\nsources: []\n",
        ),
    ] {
        let h = chosen_team(id, SELECTED, None);
        std::fs::write(h.data.join("work/sources.yaml"), text).unwrap();
        keep(&h);
        same(&h, ARGS, false, id);
    }
}

/// The terms overlap each other but only one occurs in the summary.
#[test]
fn a_chosen_team_keeps_run_page_redaction() {
    strict(NOW);
    let id = "chosen-redaction";
    let h = chosen_team(id, SELECTED, Some(HOURS));
    std::fs::write(h.data.join("sensitive-terms.txt"), "planned\nnedwork\n").unwrap();
    keep(&h);
    same(&h, ARGS, false, id);
}

#[test]
fn start_checks_the_other_saved_inputs_with_a_chosen_team() {
    strict(NOW);
    let h = chosen_team(
        "chosen-inputs",
        "selected_team: example\nladder: local-example\n",
        Some(HOURS),
    );
    let ladder = std::fs::read_to_string(repo().join("knowledge/ladders/generic-swe.yaml"))
        .unwrap()
        .replacen("id: generic-swe", "id: local-example", 1);
    std::fs::create_dir_all(h.data.join("ladders")).unwrap();
    std::fs::write(h.data.join("ladders/local-example.yaml"), ladder).unwrap();
    std::fs::write(
        h.data.join("work/team.yaml"),
        "team:\n- name: sample-mate\n",
    )
    .unwrap();
    std::fs::write(h.data.join("machine.yaml"), "role: personal\n").unwrap();
    std::fs::write(h.data.join("work/sources.yaml"), "sources: []\n").unwrap();
    keep(&h);
    let got = start_reason(&h);
    assert!(got.status.success(), "{got:?}");
    restore(&h);
    same(&h, ARGS, false, "chosen-inputs");
}

#[test]
fn start_serves_extra_keys_and_a_failed_source_natively() {
    strict(NOW);
    for (id, file, text) in [
        (
            "future-setting",
            "settings.yaml",
            "future_setting: enabled\n",
        ),
        (
            "untyped-source",
            "work/sources.yaml",
            "sources:\n- kind: []\n",
        ),
    ] {
        let h = chosen_team(id, SELECTED, Some(HOURS));
        std::fs::write(h.data.join(file), text).unwrap();
        let got = start_reason(&h);
        assert!(got.status.success(), "{id}: {got:?}");
        assert!(got.stderr.is_empty(), "{id}: {got:?}");
        assert!(h.data.join("day/plan-2026-11-30.json").is_file());
    }
}

#[test]
fn start_stops_before_writes_on_a_damaged_team_file() {
    strict(NOW);
    let h = chosen_team(
        "chosen-broken",
        SELECTED,
        Some("example:\n  work_start: [\n"),
    );
    assert_damage(&h, ARGS, "error: plugins/demo/teams.yaml, line 2: invalid team_settings mapping (fix: restore the team file from a backup). Nothing was changed.");
    let h = chosen_team(
        "chosen-bad-hour",
        SELECTED,
        Some("example:\n  work_start: unreadable\n"),
    );
    assert_damage(&h, ARGS, "error: plugins/demo/teams.yaml, line 2: invalid team setting work_start (fix: restore the team file from a backup). Nothing was changed.");
}

/// A home in daily use: the refresh is the watcher's work turn and the page
/// lists the overdue task and the open inbox items.
#[test]
fn a_start_in_a_used_home_is_like_python() {
    strict(NOW);
    for (id, files) in [
        ("rust29f-used-tasks", &[PLAIN, USED_TASKS][..]),
        (
            "rust29f-used-question",
            &[PLAIN, USED_TASKS, USED_QUESTION][..],
        ),
        ("rust29f-used-goals", &[PLAIN, USED_TASKS, USED_GOALS][..]),
        ("rust29f-used-goals-only", &[PLAIN, USED_GOALS][..]),
    ] {
        let h = used(id, &[&["init"]], files);
        same(&h, ARGS, false, id);
    }
    // The second start of the day: the log and the cursors are there.
    let again = used(
        "rust29f-used-again",
        &[&["init"], ARGS],
        &[PLAIN, USED_TASKS],
    );
    same(&again, ARGS, false, "used again");
}

/// The reset forgets three dismissed goals, so the start's inbox puts the new
/// goal before the impact question.
#[test]
fn a_start_in_a_used_home_weighs_signal_resets_like_python() {
    strict(NOW);
    let h = used(
        "rust29f-used-resets",
        &[&["init"]],
        &[
            PLAIN,
            DONE_TODAY,
            SHIPPED_TODAY,
            DISMISSED_GOALS,
            RESET_GOALS,
        ],
    );
    same(&h, ARGS, false, "used resets");
    let inbox = std::fs::read_to_string(h.data.join("day/inbox.json")).unwrap();
    let goal = inbox.find("\"goal-").expect(&inbox);
    let impact = inbox.find("\"impact-").expect(&inbox);
    assert!(goal < impact, "{inbox}");
}

/// Missing credentials fail the connector before a request. Startup continues.
#[test]
fn start_keeps_a_connector_error_local() {
    strict(NOW);
    let id = "rust29f-used-connector";
    let h = used(id, &[&["init"]], &[PLAIN, USED_TASKS, JIRA]);
    same(&h, ARGS, false, id);
}

/// The refresh checks the other kept work records as a watcher turn does.
#[test]
fn a_start_with_a_kept_work_record_is_like_python() {
    strict(NOW);
    for (id, files) in [
        (
            "rust29f-used-evidence",
            &[
                PLAIN,
                USED_TASKS,
                (
                    "work/evidence.jsonl",
                    "{\"id\": \"e1\", \"kind\": \"note\", \"title\": \"Synthetic note\", \"at\": \"2026-11-20T09:00:00+00:00\"}\n",
                ),
            ][..],
        ),
        (
            "rust29f-used-events",
            &[
                PLAIN,
                USED_TASKS,
                ("work/feed/events.jsonl", "{\"id\": \"synthetic:1\"}\n"),
            ][..],
        ),
        (
            "rust29f-used-rules",
            &[PLAIN, USED_TASKS, ("work/feed-rules.yaml", "rules: []\n")][..],
        ),
        (
            "rust29f-used-saved-notices",
            &[PLAIN, USED_TASKS, SAVED_NOTICES][..],
        ),
        // Python reads notices without a list as none.
        (
            "rust29f-used-notices",
            &[PLAIN, USED_TASKS, ("day/notifications.json", "{}")][..],
        ),
    ] {
        let h = used(id, &[&["init"]], files);
        same(&h, ARGS, false, id);
    }
}

/// A later start and a single turn both visit the connector.
#[test]
fn a_later_start_keeps_the_connector_error_local() {
    strict(NOW);
    const LOG: (&str, &str) = ("day/log-2026-11-30.md", "# Synthetic log\n");
    // Without a record the same home is served.
    let plain = used("rust29f-later-plain", &[&["init"]], &[PLAIN, LOG]);
    restore(&plain);
    let served = observe(&plain, ARGS, &Side::Native);
    assert_eq!(served.code, Some(0), "a later plain start");
    for (id, args) in [
        ("rust29f-later-connector", ARGS),
        ("rust29f-once-connector", ONCE),
    ] {
        let h = used(id, &[&["init"]], &[PLAIN, LOG, JIRA]);
        same(&h, args, false, id);
    }
}

/// Stale sources in two projects: the page lists three and counts all.
/// The order is never checked first, then oldest, then the file's order.
const STALE_PROJECTS: (&str, &str) = (
    "work/projects.yaml",
    "projects:\n  parser:\n    sources:\n    - {kind: tracker, ref: PAR-1, checked_at: null, status: ''}\n    - {kind: tracker, ref: PAR-2, checked_at: null, status: ''}\n    - {kind: tracker, ref: PAR-3, checked_at: '2026-11-01T09:00:00+00:00', status: ''}\n    - {kind: tracker, ref: PAR-4, checked_at: null, status: ''}\n    tasks: [t1]\n  alpha:\n    sources:\n    - {kind: tracker, ref: ALP-1, checked_at: null, status: ''}\n    tasks: []\n",
);

/// A project file next to tasks, on the first start of a day.
#[test]
fn a_start_beside_a_project_file_is_like_python() {
    strict(NOW);
    let h = used(
        "rust29f-used-projects",
        &[&["init"]],
        &[PLAIN, USED_TASKS, STALE_PROJECTS],
    );
    same(&h, ARGS, false, "used projects");
    let summary = report(&h, "latest.json");
    assert!(summary.contains("stale-parser"), "{summary}");
}

/// A later start of a day, and `day watch once`, beside a project file.
#[test]
fn a_later_start_beside_a_project_file_is_like_python() {
    strict(NOW);
    const LOG: (&str, &str) = ("day/log-2026-11-30.md", "# Synthetic log\n");
    let id = "rust29f-later-projects";
    let h = used(id, &[&["init"]], &[PLAIN, LOG, STALE_PROJECTS]);
    same(&h, ARGS, false, id);
    let id = "rust29f-once-projects";
    let h = used(id, &[&["init"]], &[PLAIN, LOG, STALE_PROJECTS]);
    same(&h, ONCE, false, id);
}

const ONCE: &[&str] = &["day", "watch", "once"];

#[test]
fn saved_log_turn_skips_unused_inputs() {
    strict(NOW);
    for state in [r#"{"state":"on"}"#, PAUSED.1] {
        for (file, damage) in [
            ("day/signal-resets.json", Some("[1]")),
            ("day/signal-resets.json", Some("{")),
            ("day/inbox.json", Some("[1]")),
            ("day/inbox.json", Some("{")),
            ("metrics.jsonl", Some("{")),
            ("work/checks.yaml", None),
            ("day/work-today.json", None),
            ("day/pm-edits.jsonl", None),
            ("day/pm-resets.json", None),
            ("day/cursors.json", Some("{")),
        ] {
            let mut h = prepare_setup(&Setup {
                id: "saved-log-turn",
                cli: &[],
                files: &[PLAIN, USED_TASKS],
            });
            native_checkout(&mut h);
            std::fs::create_dir_all(h.data.join("day")).unwrap();
            std::fs::write(h.data.join("day/watch.json"), state).unwrap();
            let turn = |expected: i32, prefix: &str| {
                let out = native_command(&h, ONCE).output().unwrap();
                let text = String::from_utf8_lossy(if expected == 0 {
                    &out.stdout
                } else {
                    &out.stderr
                });
                assert!(
                    out.status.code() == Some(expected)
                        && text.lines().any(|s| s.starts_with(prefix)),
                    "{state} {file} {damage:?}: expected {expected} {prefix}, got {out:?}"
                );
            };
            turn(0, "cycle: ");
            turn(0, "cycle: ");
            assert!(h.data.join("day/log-2026-11-30.md").is_file());
            let path = h.data.join(file);
            match damage {
                Some(text) => std::fs::write(path, text).unwrap(),
                None => std::fs::create_dir(path).unwrap(),
            }
            if file == "day/cursors.json" {
                turn(1, "error: day/cursors.json");
            } else {
                turn(0, "cycle: 0 new result(s)");
            }
        }
    }
}

#[test]
fn manual_turn_reader_contract() {
    strict(NOW);
    const FEED: &str = "work/feed/events.jsonl";
    let mut failures = Vec::new();
    let mut check = |file: &str, value: &str, connector: bool, expected: i32, line: &str| {
        let mut h = prepare_setup(&Setup {
            id: "manual-watch-records",
            cli: &[],
            files: &[PLAIN],
        });
        native_checkout(&mut h);
        for (name, text) in [USED_TASKS, (file, value)] {
            let path = h.data.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        if connector {
            std::fs::write(
                h.data.join("work/connectors.yaml"),
                "connectors:\n- kind: github\n  user: sample\n  token: env:CB_SYNTH_ITEM\n",
            )
            .unwrap();
        }
        let out = native_command(&h, ONCE)
            .env_remove("CB_SYNTH_ITEM")
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        let found = if expected == 0 {
            stdout
                .lines()
                .any(|s| s.starts_with(line) && s.contains(" new result(s)"))
        } else {
            stderr.lines().any(|s| s.starts_with(line))
        };
        if out.status.code() != Some(expected) || !found {
            failures.push(format!("{file} {value:?} connector={connector}: expected {expected} {line}, got {} {stdout} {stderr}", out.status));
        }
        if connector {
            assert_eq!(std::fs::read_to_string(h.data.join(FEED)).unwrap(), value);
        }
    };
    for file in [
        "day/cursors.json",
        "day/watch.json",
        "day/signal-resets.json",
        "day/inbox.json",
        "profile.yaml",
        "machine.yaml",
        "work/team.yaml",
    ] {
        check(file, "[]", false, 0, "cycle: ");
    }
    for file in ["day/cursors.json", "day/watch.json"] {
        for empty in [r#""""#, "false", "0"] {
            check(file, empty, false, 0, "cycle: ");
        }
    }
    check("settings.yaml", "[]", false, 1, "error: settings.yaml");
    check(
        FEED,
        r#"{"evidence":true,"kind":"review","title":"Sample","source":"chat","at":"2026-11-29T08:00:00Z"}"#,
        false,
        1,
        "error: work/feed/events.jsonl, line 1: id must be text",
    );
    for connector in [false, true] {
        check(
            FEED,
            r#"{"kind":"review","title":"Sample","source":"chat","at":"2026-11-29T08:00:00Z"}"#,
            connector,
            0,
            "cycle: ",
        );
    }
    for value in ["{", "", "[]"] {
        check("day/work-today.json", value, false, 1, "error: day/work-today.json, item 1, key record: cannot parse the file (fix: restore it from a backup). Nothing was changed.");
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// #3488. Exercise the manual turn directly, with no console fallback.
#[test]
fn native_watcher_inputs() {
    strict(NOW);
    let skipped = (0..4)
        .map(|n| {
            serde_json::json!({
                "id": format!("old-{n}"), "type":"question", "kind":"impact",
                "status":"dismissed", "data":{"source":"pr"},
                "decided_at":format!("2026-11-29T12:00:0{n}Z")
            })
        })
        .collect::<Vec<_>>();
    let inbox = serde_json::json!({"items":skipped}).to_string();
    // Background turn coverage in step_rust29f_changes (__day-watch):
    // "turn" connector: a_work_turn_runs_a_configured_connector_like_python
    // "turn" plugin: a_plugin_connector_keeps_its_origin_like_python
    // "turn" settings: a_work_turn_reads_edited_settings_like_python
    // "turn" quiet evidence: a_turn_with_no_work_reads_kept_evidence_alone_like_python
    // "turn" quiet feed: a_turn_with_no_work_keeps_a_marked_event_like_python
    // "turn" resets: watch_once_reads_signal_resets_like_python
    // "turn" daily scan: a_work_turn_runs_the_daily_scan_like_python
    // "turn" missing title, time or kind: a_work_turn_with_bare_evidence_rows_is_like_python
    // "turn" new evidence today: a_work_turn_reads_local_evidence_like_python
    // "turn" repeated evidence id: a_work_turn_with_an_evidence_id_kept_twice_is_like_python
    // "turn" new and changed marked events: a_work_turn_keeps_new_evidence_like_python
    // "turn" non-text feed places: a_turn_names_odd_feed_places_like_python
    // Existing direct native rows in broken_inputs:
    // "names" PM edits and resets: watch_once_names_each_damaged_sent_input
    // "names" settings and resets: watch_once_names_each_damaged_file
    // "names" missing result id: watch_once_checks_results
    // "names" numeric notice refs: watch_once_checks_notifications
    // "names" broken plan: watch_once_checks_plan
    const TASKS: &str = "work/tasks.yaml";
    const NOTES: &str = "work/evidence.jsonl";
    const ASK: (&str, &str) = (
        "day/suggestions.jsonl",
        r#"{"origin":"plugin:demo","plugin":"demo","ref":"one","what":"Review sample","why":"Check output","accept":"sample","task":"","link":"","at":"2026-11-29T13:00:00Z"}"#,
    );
    const LOCK: (&str, &str) = (
        "plugins.lock.json",
        r#"{"plugins":{"demo":{"name":"demo","version":"1","origin":"plugin:demo"}}}"#,
    );
    const MANIFEST: (&str, &str) = (
        "plugins/demo/careerbrew-plugin.yaml",
        "name: demo\nversion: '1'\n",
    );
    let rows = [
        ("installed plugin", "turn", vec![LOCK, MANIFEST, ASK]),
        ("saved PM text", "turn", vec![USED_TASKS, ("day/pm-sent-2026-11-29.md", "sample: shipped.\n")]),
        ("shown draft", "turn", vec![USED_TASKS, ("day/pm-shown-2026-11-29.json", r#"{"raw":"sample: shipped.","shown":"sample: shipped."}"#), ("day/pm-sent-2026-11-29.md", "sample: shipped.\n")]),
        ("feed without id", "turn", vec![USED_TASKS, ("work/feed/events.jsonl", r#"{"kind":"review","title":"Sample","source":"chat"}"#)]),
        ("mapping evidence", "turn", vec![(TASKS, "tasks: [{id: t1, title: First, status: done, measured_impact: {result: saved, evidence: {link: 1}}}]")]),
        ("upcoming date", "names", vec![("goals.yaml", "long_term: []\nupcoming: {id: graphs, title: Graphs, kind: learn, date: 2026-01-05}")]),
        ("completed review", "turn", vec![LOCK, MANIFEST, ASK, ("work/feed/events.jsonl", r#"{"id":"e1","thread":"one","source":"chat","kind":"review","actor":"me","title":"Synthetic review"}"#)]),
        ("other source", "turn", vec![("work/tasks.yaml", "tasks: [{id: t1, title: Check output, status: proposed, source: user, why: Review}]")]),
        ("missing reason", "turn", vec![("work/tasks.yaml", "tasks: [{id: t2, title: Check output, status: proposed, source: agent}]")]),
        ("four skips", "turn", vec![SHIPPED_TODAY, ("day/inbox.json", inbox.as_str())]),
        ("removed plugin", "turn", vec![ASK]),
        ("broken suggestion", "names", vec![("day/suggestions.jsonl", "{")]),
        ("no source", "turn", vec![(TASKS, "tasks: [{id: custom, title: Check output, status: proposed, why: ''}]")]),
        ("bad title", "names", vec![(TASKS, "tasks: [{id: t1, title: 1, status: proposed}]")]),
        ("repeated id", "names", vec![(TASKS, "tasks: [{id: t1, title: First, status: proposed}, {id: t1, title: Second, status: open}]")]),
        ("multiline id", "names", vec![(TASKS, r#"tasks: [{id: "t\n1", title: First, status: proposed}]"#)]),
        ("quiet rules", "turn", vec![("work/feed-rules.yaml", "rules: []")]),
        ("quiet connectors", "turn", vec![("work/connectors.yaml", "connectors: []")]),
        ("quiet notices", "turn", vec![("day/notifications.json", r#"{"items":[]}"#)]),
        ("no zone", "turn", vec![USED_TASKS, (NOTES, r#"{"id":"a","title":"Sample","at":"2026-01-05T08:00:00"}"#)]),
        ("unquoted goal date", "names", vec![("goals.yaml", "long_term: []\nqueue: [{id: graphs, title: Graphs, kind: learn, date: 2026-01-05}]")]),
        ("scalar impact", "names", vec![(TASKS, "tasks: [{id: t1, title: First, status: done, measured_impact: saved}]")]),
        ("mixed links", "turn", vec![(TASKS, "tasks: [{id: t1, title: First, status: done, measured_impact: {result: saved, evidence: [3, link]}}]")]),
        ("text links", "turn", vec![(TASKS, "tasks: [{id: t1, title: First, status: done, measured_impact: {result: saved, evidence: link}}]")]),
        ("noniterable links", "names", vec![(TASKS, "tasks: [{id: t1, title: First, status: done, measured_impact: {result: saved, evidence: 3}}]")]),
        ("broken scan", "names", vec![USED_TASKS, ("settings.yaml","jobs_scan_daily: true"), ("jobs/daily-scan.json", r#"{"runs":3}"#)]),
        ("missing evidence id", "names", vec![USED_TASKS, (NOTES, r#"{"title":"Sample"}"#)]),
        ("bad review", "names", vec![USED_TASKS, ("work/feed/events.jsonl", r#"{"id":"e1","agent_analysis":null}"#)]),
        ("bad rule", "names", vec![USED_TASKS, ("work/feed-rules.yaml", "rules: [{when: {kind: review}, personal: 'yes'}]")]),
        ("bad notice list", "names", vec![USED_TASKS, ("day/notifications.json", r#"{"items":3}"#)]),
        ("other pr id", "turn", vec![(TASKS, "tasks: [{id: t1, title: Check output, status: proposed, source: agent, why: Review}]"), (NOTES, r#"{"id":"custom","kind":"pr","title":"Sample","at":"2026-11-29T08:00:00Z"}"#)]),
        ("numeric note impact", "turn", vec![SHIPPED_TODAY, (NOTES, r#"{"id":"n1","kind":"note","impact":5,"title":"Sample","at":"2026-11-29T08:00:00Z"}"#)]),
    ];
    let mut failures = Vec::new();
    for (name, expected, files) in rows {
        let mut h = prepare_setup(&Setup {
            id: name,
            cli: &[],
            files: &[PLAIN],
        });
        native_checkout(&mut h);
        let target = files.last().unwrap().0;
        for (file, text) in files {
            let path = h.data.join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        let out = native_command(&h, ONCE).output().unwrap();
        let code = out.status.code().unwrap();
        eprintln!("{name}: expected {expected}, exit {code}");
        let error = String::from_utf8_lossy(&out.stderr);
        assert!(
            !error.contains("refused: possible causes") && error.matches("refused: -").count() <= 1,
            "{name}: {error}"
        );
        let cause = match name {
            "scalar impact" | "noniterable links" => Some("cannot use a measured impact (fix: write measured_impact as a mapping with a list of evidence links)"),
            "unquoted goal date" | "upcoming date" => Some("cannot use a goal date (fix: put the date in quotes)"),
            "broken scan" => Some("Cannot check whether the daily scan is due"),
            _ => None,
        };
        let ok = match expected {
            "turn" => {
                code == 0
                    && String::from_utf8_lossy(&out.stdout)
                        .lines()
                        .any(|line| line.starts_with("cycle: ") && line.contains(" new result(s)"))
            }
            "names" => {
                error.contains(target)
                    && match cause {
                        Some(reason) => code == 64 && error.contains(reason),
                        None => matches!(code, 1 | 64) && error.contains("fix:"),
                    }
            }
            _ => panic!("unknown outcome {expected}"),
        };
        if !ok {
            failures.push(format!("{name}: expected {expected}, exit {code}: {error}"));
            continue;
        }
        if expected == "turn" {
            let saved = std::fs::read(h.data.join("day/inbox.json")).unwrap();
            let saved: serde_json::Value = serde_json::from_slice(&saved).unwrap();
            let items = saved["items"].as_array().unwrap();
            let wanted = match name {
                "installed plugin" => "Review sample (suggested by plugin demo)",
                "completed review" => {
                    assert!(
                        items
                            .iter()
                            .any(|i| i["kind"] == "plugin" && i["status"] == "expired"),
                        "{items:?}"
                    );
                    continue;
                }
                "other source" => "Plan t1: Check output (added by user: Review)",
                "missing reason" => "Plan t2: Check output (added by agent: no reason given)",
                "no source" => "Plan custom: Check output (added by agent: no reason given)",
                "removed plugin" => {
                    assert!(!items.iter().any(|i| i["kind"] == "plugin"));
                    continue;
                }
                "four skips" => {
                    assert_eq!(
                        items.iter().filter(|i| i["status"] == "dismissed").count(),
                        4
                    );
                    assert!(!items
                        .iter()
                        .any(|i| i["kind"] == "impact" && i["status"] == "open"));
                    continue;
                }
                _ => continue,
            };
            assert!(
                items.iter().any(|i| i["text"] == wanted),
                "{name}: {items:?}"
            );
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn a_legacy_link_expires_a_proposal_in_both_inboxes() {
    strict(NOW);
    for args in [ONCE, &["day", "inbox"]] {
        let mut h = prepare_setup(&Setup {
            id: "legacy-proposal-link",
            cli: &[],
            files: &[PLAIN,
                ("work/tasks.yaml", "tasks: [{id: t1, title: Merge the fix, source: user, status: proposed, link: 'https://code.example.org/sample/demo/pull/7'}]"),
                ("work/evidence.jsonl", r#"{"kind":"pr","id":"pr:sample/demo#7","state":"merged","title":"Sample","at":"2026-11-28T09:00:00Z","tags":[]}"#)],
        });
        native_checkout(&mut h);
        let out = native_command(&h, args).output().unwrap();
        assert!(out.status.success(), "{args:?}: {out:?}");
        let saved: serde_json::Value =
            serde_json::from_slice(&std::fs::read(h.data.join("day/inbox.json")).unwrap()).unwrap();
        assert!(
            saved["items"]
                .as_array()
                .unwrap()
                .iter()
                .any(|i| i["kind"] == "agent-task" && i["status"] == "expired"),
            "{args:?}: {saved}"
        );
    }
}

#[test]
fn native_inbox_keeps_proposal_sources_and_default_reasons() {
    strict(NOW);
    let mut h = prepare_setup(&Setup {
        id: "inbox-proposal-sources",
        cli: &[],
        files: &[PLAIN, ("work/tasks.yaml", "tasks:\n- {id: t1, title: First, source: user, status: proposed, why: Review}\n- {id: t2, title: Second, status: proposed}\n")],
    });
    native_checkout(&mut h);
    let out = native_command(&h, &["day", "inbox"]).output().unwrap();
    assert!(out.status.success(), "{out:?}");
    let saved: serde_json::Value =
        serde_json::from_slice(&std::fs::read(h.data.join("day/inbox.json")).unwrap()).unwrap();
    let items = saved["items"].as_array().unwrap();
    for (source, reason, text) in [
        (
            "user",
            "user added it: Review",
            "Plan t1: First (added by user: Review)",
        ),
        (
            "agent",
            "an agent added it: no reason given",
            "Plan t2: Second (added by agent: no reason given)",
        ),
    ] {
        assert!(
            items
                .iter()
                .any(|i| i["text"] == text && i["why"] == reason && i["data"]["source"] == source),
            "{items:?}"
        );
    }
}

/// The first cycle of a day builds the log, with and without tasks.
#[test]
fn a_first_watch_once_beside_a_project_file_is_like_python() {
    strict(NOW);
    for (id, files) in [
        ("rust29f-first-once", &[PLAIN, STALE_PROJECTS][..]),
        (
            "rust29f-first-once-tasks",
            &[PLAIN, USED_TASKS, STALE_PROJECTS][..],
        ),
    ] {
        let h = used(id, &[&["init"]], files);
        same(&h, ONCE, false, id);
    }
}

/// With no tasks and the log saved, a later start reads the kept records.
#[test]
fn a_later_start_with_no_tasks_and_kept_records_is_like_python() {
    strict(NOW);
    const LOG: (&str, &str) = ("day/log-2026-11-30.md", "# Synthetic log\n");
    for (id, files) in [
        (
            "rust29f-later-evidence",
            &[
                PLAIN,
                LOG,
                (
                    "work/evidence.jsonl",
                    "{\"id\": \"e1\", \"kind\": \"note\", \"title\": \"Synthetic note\", \"at\": \"2026-11-20T09:00:00+00:00\"}\n",
                ),
            ][..],
        ),
        (
            "rust29f-later-events",
            &[
                PLAIN,
                LOG,
                ("work/feed/events.jsonl", "{\"id\": \"synthetic:1\"}\n"),
            ][..],
        ),
        (
            "rust29f-later-rules",
            &[PLAIN, LOG, ("work/feed-rules.yaml", "rules: []\n")][..],
        ),
        (
            "rust29f-later-notices",
            &[PLAIN, LOG, SAVED_NOTICES][..],
        ),
    ] {
        let h = used(id, &[&["init"]], files);
        same(&h, ARGS, false, id);
    }
}

/// Open promises add a step with their count and how many are late. A closed
/// one and an archived one do not count.
const PROMISES: (&str, &str) = (
    "work/projects.yaml",
    "projects:\n  promise-late:\n    kind: promise\n    title: Send the synthetic numbers\n    created_at: '2026-11-01T09:00:00+00:00'\n    sources:\n    - {kind: url, ref: 'https://chat.example.com/p1', checked_at: null, status: ''}\n    tasks: []\n    promise: {event: '', to: Sam Example, due: '2026-11-10', made_at: '2026-11-01T09:00:00+00:00', steps: {}}\n  promise-open:\n    kind: promise\n    title: Read the synthetic draft\n    sources: []\n    tasks: []\n    promise: {event: '', to: '', due: '', made_at: '2026-11-02T09:00:00+00:00', steps: {research: done}}\n  promise-closed:\n    kind: promise\n    title: A closed synthetic one\n    archived_at: '2026-11-03T09:00:00+00:00'\n    sources: []\n    tasks: []\n    promise: {due: '2026-11-02', made_at: '2026-11-01T09:00:00+00:00', closed: done}\n",
);

#[test]
fn a_start_beside_a_promise_is_like_python() {
    strict(NOW);
    for (id, files) in [
        ("rust29f-promise", &[PLAIN, USED_TASKS, PROMISES][..]),
        ("rust29f-promise-no-tasks", &[PLAIN, PROMISES][..]),
    ] {
        let h = used(id, &[&["init"]], files);
        same(&h, ARGS, false, id);
        let summary = report(&h, "latest.json");
        assert!(
            summary.contains("2 open, 1 late") || summary.contains("2 open, 1 overdue"),
            "{summary}"
        );
    }
    let id = "rust29f-promise-no-refresh";
    let h = used(id, &[&["init"]], &[PLAIN, USED_TASKS, PROMISES]);
    let args = &["start", "--no-watch", "--no-web", "--no-refresh"];
    oracle::assert_same(&h, args, false, id);
}

/// `int()` reads the saved text of `stale_after_days`.
const TEXT_LIMITS: (&str, &str) = (
    "work/projects.yaml",
    "projects:\n  seven:\n    stale_after_days: '7'\n    sources:\n    - {kind: tracker, ref: SEV-1, checked_at: '2026-11-20T09:00:00+00:00', status: ''}\n    tasks: []\n  wide:\n    stale_after_days: ' +3_0 '\n    sources:\n    - {kind: tracker, ref: WID-1, checked_at: '2026-11-20T09:00:00+00:00', status: ''}\n    tasks: []\n  other-digits:\n    stale_after_days: \"\\u0661\\u0664\"\n    sources:\n    - {kind: tracker, ref: DIG-1, checked_at: '2026-11-20T09:00:00+00:00', status: ''}\n    tasks: []\n  below:\n    stale_after_days: '-1'\n    sources:\n    - {kind: tracker, ref: NEG-1, checked_at: '2026-11-20T09:00:00+00:00', status: ''}\n    tasks: []\n",
);

#[test]
fn a_start_beside_a_limit_saved_as_text_is_like_python() {
    strict(NOW);
    for (id, args) in [
        ("rust29f-text-limit", ARGS),
        ("rust29f-text-limit-once", ONCE),
    ] {
        let h = used(id, &[&["init"]], &[PLAIN, TEXT_LIMITS]);
        same(&h, args, false, id);
    }
}

/// Without the refresh the page lists the same items, with no Python.
#[test]
fn a_start_in_a_used_home_with_no_refresh_is_like_python() {
    strict(NOW);
    let h = used(
        "rust29f-used-no-refresh",
        &[&["init"]],
        &[PLAIN, USED_TASKS, USED_QUESTION],
    );
    let args = &["start", "--no-watch", "--no-web", "--no-refresh"];
    oracle::assert_same(&h, args, true, "used no refresh");
}

const HANDOFF: (&str, &str) = (
    "day/handoff-2026-11-27.json",
    "{\"day\": \"2026-11-27\", \"items\": [{\"id\": \"h-1\", \"section\": \"waiting\", \"text\": \"Synthetic review\"}, {\"id\": \"h-2\", \"section\": \"gotchas\", \"text\": \"Synthetic gotcha\"}]}",
);
/// Newer and empty, so the older one is named.
const EMPTY_HANDOFF: (&str, &str) = (
    "day/handoff-2026-11-29.json",
    "{\"day\": \"2026-11-29\", \"items\": []}",
);
/// Today's own handoff is not an earlier one.
const TODAYS_HANDOFF: (&str, &str) = (
    "day/handoff-2026-11-30.json",
    "{\"day\": \"2026-11-30\", \"items\": [{\"id\": \"h-3\", \"section\": \"waiting\", \"text\": \"Synthetic today\"}]}",
);

/// The start names the newest non-empty handoff of an earlier day first
/// (#2232), in a home just set up and in a home in daily use.
#[test]
fn a_start_with_an_earlier_handoff_is_like_python() {
    strict(NOW);
    let args = &["start", "--no-watch", "--no-web", "--no-refresh"];
    for (id, files) in [
        ("rust29f-handoff", &[PLAIN, HANDOFF][..]),
        (
            "rust29f-handoff-used",
            &[PLAIN, USED_TASKS, HANDOFF, EMPTY_HANDOFF, TODAYS_HANDOFF][..],
        ),
        ("rust29f-handoff-today", &[PLAIN, TODAYS_HANDOFF][..]),
    ] {
        let h = used(id, &[&["init"]], files);
        oracle::assert_same(&h, args, true, id);
    }
}

fn report(h: &Home, name: &str) -> String {
    std::fs::read_to_string(h.data.join("out/reports").join(name)).unwrap()
}

/// The page keeps each text as it is stored; only the JSON summary, which an
/// agent reads, is redacted and cut.
#[test]
fn the_page_keeps_the_raw_text_and_the_summary_does_not() {
    strict(NOW);
    let h = used(
        "rust29f-used-raw",
        &[&["init"]],
        &[PLAIN, PROFILE, LONG_TASK, BROKEN_QUESTION],
    );
    // A refresh hands this home to Python, so the case has none.
    let args = &["start", "--no-watch", "--no-web", "--no-refresh"];
    oracle::assert_same(&h, args, true, "used raw");
    let page = report(&h, "latest.html");
    assert!(page.contains("Ship  the Globexum parser"), "{page}");
    assert!(page.contains(&"x".repeat(400)), "{page}");
    let summary = report(&h, "latest.json");
    assert!(!summary.contains("Globexum"), "{summary}");
    assert!(!summary.contains(&"x".repeat(301)), "{summary}");
}

/// Each printed line is redacted, the summary line too.
#[test]
fn the_printed_lines_are_redacted_like_python() {
    strict(NOW);
    let h = used(
        "rust29f-used-printed",
        &[&["init"]],
        &[PLAIN, COMMAND_TERM, USED_QUESTION],
    );
    let args = &["start", "--no-watch", "--no-web", "--no-refresh"];
    oracle::assert_same(&h, args, true, "used printed");
    let printed = observe(&h, args, &Side::Native).stdout;
    assert!(printed.contains("day [REDACTED] q1"), "{printed}");
}

/// Open proposals, more next actions than the page holds, and a task done today.
#[test]
fn a_full_page_is_like_python() {
    strict(NOW);
    let h = used(
        "rust29f-used-full",
        &[&["init"]],
        &[PLAIN, DONE_TODAY, DONE_RESULTS, MANY_PROPOSALS],
    );
    let args = &["start", "--no-watch", "--no-web", "--no-refresh"];
    oracle::assert_same(&h, args, true, "used full page");
    let page = report(&h, "latest.html");
    assert!(page.contains("more in the inbox"), "{page}");
    assert!(page.contains("1 task(s) done today"), "{page}");
}

/// A title as long as careerbrew writes it, with a profile term, two spaces
/// and a letter outside ASCII. The refresh serves it.
const LONG_WRITTEN_TASK: (&str, &str) = (
    "work/tasks.yaml",
    r#"tasks:
- id: t1
  title: Ship  the Globexum parser, then write the café note word word word word word
    word word word word word word word word word word word word word word
  status: open
  due: '2026-11-27'
  source: user
"#,
);

#[test]
fn a_start_with_a_long_title_and_a_profile_term_is_like_python() {
    strict(NOW);
    let h = used(
        "rust29f-used-long",
        &[&["init"]],
        &[PLAIN, PROFILE, LONG_WRITTEN_TASK],
    );
    same(&h, ARGS, false, "used long");
}

/// A paused watcher stays paused with `--no-watch`.
#[test]
fn a_paused_watcher_stays_paused_like_python() {
    strict(NOW);
    let h = used(
        "rust29f-used-paused",
        &[&["init"]],
        &[PLAIN, USED_TASKS, PAUSED],
    );
    same(&h, ARGS, false, "used paused");
}

/// A start that turns a paused watcher on ends the pause, then refreshes.
/// The held lock stands for the running watcher, so the test starts none.
#[test]
fn a_start_that_turns_a_paused_watcher_on_is_like_python() {
    strict(NOW);
    let h = used(
        "rust29f-used-resumed",
        &[&["init"]],
        &[PLAIN, USED_TASKS, PAUSED],
    );
    same(&h, &["start", "--no-web"], true, "used resumed");
}

/// The voice practice settings, which a start never reads.
#[test]
fn a_start_with_the_voice_practice_settings_is_like_python() {
    strict(NOW);
    let h = used(
        "rust29f-used-voice",
        &[
            &["init"],
            &["config", "set", "stt_command", "synthetic-stt -f {audio}"],
            &["config", "set", "stt_model", "~/synthetic-model.bin"],
        ],
        &[PLAIN, USED_TASKS],
    );
    same(&h, ARGS, true, "used voice settings");
}

/// Python reads an empty `day/watch.json` value as off, and starts.
#[test]
fn a_start_with_an_empty_watch_value_is_like_python() {
    strict(NOW);
    for (id, value) in [
        ("rust29f-watch-list", "[]"),
        ("rust29f-watch-zero", "0"),
        ("rust29f-watch-false", "false"),
    ] {
        let files = vec![PLAIN, USED_TASKS, ("day/watch.json", value)];
        let h = used(id, &[&["init"]], Box::leak(files.into_boxed_slice()));
        same(&h, &["start", "--no-web"], true, id);
    }
}

/// Python reads the version with `int()`, so number text starts too. Text
/// below 2 gets the version 2 keys; other text stays as saved.
#[test]
fn a_start_with_a_text_watch_version_is_like_python() {
    strict(NOW);
    for (id, value) in [
        (
            "rust29f-watch-version-text",
            r#"{"state":"on","version":"2"}"#,
        ),
        (
            "rust29f-watch-version-old-text",
            r#"{"state":"off","version":" 1 "}"#,
        ),
    ] {
        let files = vec![PLAIN, USED_TASKS, ("day/watch.json", value)];
        let h = used(id, &[&["init"]], Box::leak(files.into_boxed_slice()));
        same(&h, &["start", "--no-web"], true, id);
    }
}

/// A start prints no pid, so any saved one is served, and `int()` takes a bool
/// or a float version (#1835).
#[test]
fn a_start_with_an_odd_watch_state_is_like_python() {
    strict(NOW);
    for (id, value) in [
        ("rust29f-watch-pid-text", r#"{"state":"off","pid":"123"}"#),
        ("rust29f-watch-pid-zero", r#"{"state":"off","pid":0}"#),
        (
            "rust29f-watch-version-float",
            r#"{"state":"off","version":2.0}"#,
        ),
        (
            "rust29f-watch-version-bool",
            r#"{"state":"off","version":true}"#,
        ),
    ] {
        let files = vec![PLAIN, USED_TASKS, ("day/watch.json", value)];
        let h = used(id, &[&["init"]], Box::leak(files.into_boxed_slice()));
        same(&h, &["start", "--no-web"], true, id);
    }
}

/// The browser-test home sets `CAREERBREW_EXTRA_KNOWLEDGE=0` (#2167). Python
/// reads it only for company files, so the planner serves such a home.
#[test]
fn a_start_with_extra_knowledge_off_is_like_python() {
    strict(NOW);
    let off = |id| {
        let mut h = used(id, &[&["init"]], &[PLAIN, USED_TASKS]);
        with_env(&mut h, "CAREERBREW_EXTRA_KNOWLEDGE", "0");
        h
    };
    let id = "rust29f-used-no-extra-knowledge";
    same(&off(id), ARGS, false, id);
    for (id, args) in [
        ("rust29f-next-no-extra-knowledge", &["day", "next"]),
        ("rust29f-plan-no-extra-knowledge", &["day", "plan"]),
        ("rust29f-log-no-extra-knowledge", &["day", "log"]),
    ] {
        oracle::assert_same(&off(id), args, true, id);
    }
}

/// Settings that daily use saves and that neither a turn nor a start reads.
const DAILY_SETTINGS: &[&[&str]] = &[
    &["init"],
    &["config", "set", "pm_send_via", "email"],
    &["config", "set", "pm_email", "pm@example.invalid"],
    &["config", "set", "work_steps", "/sample-step"],
    &["config", "set", "feed_tool_sources", "mcp__chat__*=chat"],
];

#[test]
fn a_start_with_daily_settings_is_like_python() {
    strict(NOW);
    let h = used(
        "rust29f-used-settings",
        DAILY_SETTINGS,
        &[PLAIN, USED_TASKS],
    );
    same(&h, ARGS, false, "used settings");
}

const GIT_SOURCE: (&str, &str) = (
    "work/sources.yaml",
    "sources:\n- {kind: git, path: ~/sample-repo, authors: [sample@example.invalid]}\n",
);
const TWO_AUTHORS: &str = "sources:\n- {kind: git, path: ~/sample-repo, authors: [other@example.invalid]}\n- {kind: git, path: ~/sample-repo, authors: [sample@example.invalid]}\n";
const MISSING_REPO: (&str, &str) = (
    "work/sources.yaml",
    "sources:\n- {kind: git, path: ~/no-such-repo}\n",
);

const TWO_GITS: (&str, &str) = (
    "work/sources.yaml",
    "sources:\n- {kind: git, path: ~/sample-repo}\n- {kind: git, path: ~/sample-repo, authors: 5}\n",
);
const JIRA: (&str, &str) = (
    "work/connectors.yaml",
    "connectors:\n- {name: synthetic, kind: jira, base_url: 'https://jira.example.com'}\n",
);

/// A missing token does not lose the earlier git results.
#[test]
fn a_later_connector_error_keeps_git_results() {
    strict(NOW);
    let id = "rust29f-used-git-connector";
    let h = used(id, &[&["init"]], &[PLAIN, USED_TASKS, GIT_SOURCE, JIRA]);
    git_home(&h);
    same(&h, ARGS, false, id);
}

/// Python records the argument type error on the evidence cursor.
#[test]
fn a_later_source_error_keeps_the_earlier_git_call() {
    strict(NOW);
    let id = "rust29f-used-git-unsupported";
    let h = watched_git(
        id,
        &[
            PLAIN,
            USED_TASKS,
            (
                "work/sources.yaml",
                "sources:\n- {kind: git, path: ~/sample-repo}\n- {kind: gh, author: []}\n",
            ),
        ],
    );
    let got = start_reason(&h);
    assert!(got.status.success(), "{id}: {got:?}");
    assert!(std::fs::read_to_string(h.home.join("git-calls"))
        .unwrap()
        .contains("sample-repo"));
    let cursors = std::fs::read_to_string(h.data.join("day/cursors.json")).unwrap();
    assert!(cursors.contains("TypeError"), "{cursors}");
}

/// The second repository has invalid authors. Only the first starts Git.
#[test]
fn a_later_bad_author_field_keeps_the_first_git_call() {
    strict(NOW);
    let id = "rust29f-used-git-user";
    let h = watched_git(id, &[PLAIN, USED_TASKS, TWO_GITS]);
    let out = start_reason(&h);
    assert!(out.status.success(), "{out:?}");
    let calls = std::fs::read_to_string(h.home.join("git-calls")).unwrap();
    assert_eq!(calls.lines().count(), 1, "{calls}");
    assert!(h.data.join("day/plan-2026-11-30.json").is_file());
}

/// A home whose git only writes down how it was called.
fn watched_git(id: &'static str, files: &'static [(&'static str, &'static str)]) -> Home {
    let mut h = used(id, &[&["init"]], files);
    git_home(&h);
    fake_tools(
        &mut h,
        &[(
            "git",
            "printf '%s\\n' \"$*\" >> \"$HOME/git-calls\"; exit 1",
        )],
    );
    h
}

/// A malformed cache entry fails only its repository.
#[test]
fn a_bad_cache_entry_keeps_the_other_git_source() {
    strict(NOW);
    let mut h = used(
        "rust29f-used-git-cache",
        &[&["init"]],
        &[PLAIN, USED_TASKS, GIT_SOURCE],
    );
    git_home(&h);
    fake_tools(
        &mut h,
        &[(
            "git",
            "printf '%s\\n' \"$*\" >> \"$HOME/git-calls\"; PATH=/usr/bin:/bin exec git \"$@\"",
        )],
    );
    let first = observe(&h, ARGS, &Side::Native);
    assert_eq!(first.code, Some(0), "{first:?}");
    for entry in std::fs::read_dir(h.data.join("cache")).unwrap() {
        std::fs::write(entry.unwrap().path(), "{").unwrap();
    }
    std::fs::write(h.data.join("work/sources.yaml"), TWO_AUTHORS).unwrap();
    std::fs::remove_file(h.home.join("git-calls")).unwrap();
    age_cursors(&h);
    let got = observe(&h, ARGS, &Side::Native);
    assert_eq!(got.code, Some(0), "{got:?}");
    assert!(
        got.events
            .iter()
            .any(|event| event.contains("work.collect.error")),
        "{got:?}"
    );
    let calls = std::fs::read_to_string(h.home.join("git-calls")).unwrap();
    assert_eq!(
        calls.lines().filter(|line| line.contains(" log ")).count(),
        1,
        "{calls}"
    );
}

/// A home with no work still collects its repository at a start.
#[test]
fn a_start_with_a_git_source_and_no_work_is_like_python() {
    strict(NOW);
    let h = used(
        "rust29f-used-git-no-work",
        &[&["init"]],
        &[PLAIN, GIT_SOURCE],
    );
    git_home(&h);
    same(&h, ARGS, false, "rust29f-used-git-no-work");
}

/// A log that is not UTF-8 fails its source, as Python's decode does, and
/// the start goes on. Git itself rewrites bad commit bytes, so a stand-in
/// prints them.
#[test]
fn a_start_with_a_log_that_is_not_utf8_is_like_python() {
    strict(NOW);
    let mut h = used(
        "rust29f-used-git-bytes",
        &[&["init"]],
        &[PLAIN, USED_TASKS, GIT_SOURCE],
    );
    git_home(&h);
    let collect = &["work", "collect"];
    let native = |h: &Home| {
        restore(h);
        observe_configured(h, collect, &Side::Native, |cmd| {
            cmd.env("CAREERBREW_NATIVE_PYTHON", "none");
        })
    };
    let readable = native(&h);
    assert_eq!(readable.code, Some(0), "{readable:?}");
    restore(&h);
    fake_tools(
        &mut h,
        &[(
            "git",
            "case \"$*\" in *--no-merges*) printf 'caf\\351\\n';; *) PATH=/usr/bin:/bin exec git \"$@\";; esac",
        )],
    );
    same(&h, ARGS, false, "rust29f-used-git-bytes");
    // `work collect` prints the reason, in Python's words.
    let refused = native(&h);
    assert_eq!(refused.code, Some(64), "{refused:?}");
}

/// A repository path relative to the working folder of the test, which is
/// this checkout.
const RELATIVE_REPO: &str = "target/rust29f-odd-git";

fn odd_git(id: &'static str, sources: &'static str) -> Home {
    let files: &'static [(&'static str, &'static str)] =
        Box::leak(vec![PLAIN, USED_TASKS, ("work/sources.yaml", sources)].into_boxed_slice());
    let h = used(id, &[&["init"]], files);
    git_home(&h);
    h
}

/// A relative path, another user's home folder and odd `authors` read as
/// Python reads them.
#[test]
fn a_start_with_an_odd_git_source_is_like_python() {
    strict(NOW);
    let relative = crate::common::repo().join(RELATIVE_REPO);
    let _ = std::fs::remove_dir_all(&relative);
    for (id, sources) in [
        (
            "rust29f-used-git-relative",
            "sources:\n- {kind: git, path: ./target//rust29f-odd-git/sample-repo/}\n- {kind: git, path: no-such-folder/repo}\n",
        ),
        (
            "rust29f-used-git-user-home",
            "sources:\n- {kind: git, path: ~nobody/repo}\n- {kind: git, path: ~no-such-user-here/repo}\n",
        ),
        (
            "rust29f-used-git-text-authors",
            "sources:\n- {kind: git, path: ~/sample-repo, authors: 'sample@example.invalid and more'}\n",
        ),
        (
            "rust29f-used-git-mixed-authors",
            "sources:\n- {kind: git, path: ~/sample-repo, authors: [5, true, null, sample@example.invalid]}\n",
        ),
        (
            "rust29f-used-git-map-authors",
            "sources:\n- {kind: git, path: ~/sample-repo, authors: {sample@example.invalid: yes, other: [1]}}\n",
        ),
        (
            "rust29f-used-git-dated-authors",
            "sources:\n- {kind: git, path: ~/sample-repo, authors: [2026-01-02, '2026-01-02 10:00:00', 2026-01-02 10:00:00, 1.5, [a], {b: 2}, sample@example.invalid]}\n",
        ),
        (
            "rust29f-used-git-zero-authors",
            "sources:\n- {kind: git, path: ~/sample-repo, authors: 0}\n",
        ),
    ] {
        let h = odd_git(id, sources);
        if id == "rust29f-used-git-relative" {
            // The same commits, at a path inside this checkout.
            std::fs::create_dir_all(&relative).unwrap();
            crate::common::copy_tree(&h.home.join("sample-repo"), &relative.join("sample-repo"));
        }
        same(&h, ARGS, false, id);
        // `work collect` prints the reason of a source that fails. Where a
        // source is read, its cache entry holds the clock, so only a case
        // with no cache entry compares it.
        if id == "rust29f-used-git-user-home" {
            oracle::assert_same(&h, &["work", "collect"], true, id);
        }
    }
    std::fs::remove_dir_all(&relative).unwrap();
}

/// A map key that is not text in a later source hands over before the
/// earlier `gh` source runs its command, so Python does not run it twice.
#[test]
fn an_author_map_with_a_number_key_hands_over_before_any_command() {
    strict(NOW);
    for (id, sources) in [
        (
            "rust29f-used-git-number-key",
            "sources:\n- {kind: gh}\n- {kind: git, path: ~/sample-repo, authors: {1: x}}\n",
        ),
        (
            "rust29f-used-git-listed-number-key",
            "sources:\n- {kind: gh}\n- {kind: git, path: ~/sample-repo, authors: [{1: x}]}\n",
        ),
    ] {
        let mut h = odd_git(id, sources);
        fake_tools(
            &mut h,
            &[
                ("gh", "echo \"$*\" >> \"$HOME/tool-calls\"; echo '[]'"),
                ("git", "echo \"$*\" >> \"$HOME/tool-calls\"; exit 1"),
            ],
        );
        assert_refused_unwritten(&h, &["work", "collect"], id);
        let calls = std::fs::read_to_string(h.home.join("tool-calls")).unwrap_or_default();
        assert!(calls.is_empty(), "{id}: {calls}");
    }
}

/// The cache file of a map as `authors` has Python's name. The comparisons
/// of a start mask that name, and the path here is relative, so the name
/// holds no temporary folder.
#[test]
fn a_git_author_map_names_its_cache_like_python() {
    strict(NOW);
    let place = crate::common::repo().join("target/rust29f-map-git");
    let _ = std::fs::remove_dir_all(&place);
    let h = odd_git(
        "rust29f-used-git-map-name",
        "sources:\n- {kind: git, path: target/rust29f-map-git/sample-repo, authors: {sample@example.invalid: yes, other: [1]}}\n",
    );
    std::fs::create_dir_all(&place).unwrap();
    crate::common::copy_tree(&h.home.join("sample-repo"), &place.join("sample-repo"));
    let names = |side: &Side| {
        let got = observe(&h, &["work", "collect"], side);
        let mut names: Vec<String> = std::fs::read_dir(h.data.join("cache"))
            .unwrap_or_else(|error| panic!("{error}: {got:?}"))
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        serde_json::json!(names)
    };
    let want = oracle::answer(
        "cache-name/rust29f-used-git-map-name",
        serde_json::json!(["work", "collect"]),
        || names(&Side::Python),
    );
    assert_eq!(names(&Side::Native), want);
    std::fs::remove_dir_all(&place).unwrap();
}

/// A repository read through another user's home folder. `daemon` has a home
/// that every user may pass through on Linux, so the path leads on to `/tmp`.
/// On a Mac that home is closed, so the test ends there.
#[test]
fn a_start_reads_a_repository_through_a_users_home_like_python() {
    if std::env::consts::OS != "linux" {
        eprintln!("not run: only Linux lets a test pass through the home of daemon");
        return;
    }
    strict(NOW);
    const PLACE: &str = "/tmp/careerbrew-rust29f-user-repo";
    /// Removes the fixed folder, also when the test fails.
    struct Cleared;
    impl Drop for Cleared {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(PLACE);
        }
    }
    let _ = std::fs::remove_dir_all(PLACE);
    let _cleared = Cleared;
    let h = odd_git(
        "rust29f-used-git-user-repo",
        "sources:\n- {kind: git, path: ~daemon/../../tmp/careerbrew-rust29f-user-repo}\n",
    );
    // The same commits, outside the home.
    crate::common::copy_tree(&h.home.join("sample-repo"), std::path::Path::new(PLACE));
    same(&h, ARGS, false, "rust29f-used-git-user-repo");
    let got = observe(&h, ARGS, &Side::Native);
    assert!(
        got.files
            .iter()
            .any(|line| line.starts_with("work/evidence.jsonl")),
        "{got:?}"
    );
}

/// A corporate machine plans no job-hunt study, and its start is native.
#[test]
fn a_start_on_a_corporate_machine_is_like_python() {
    strict(NOW);
    const CORPORATE: (&str, &str) = ("machine.yaml", "role: corporate\n");
    const INTERVIEW: (&str, &str) = (
        "goals.yaml",
        "queue:\n- {id: g1, kind: interview, title: Synthetic loop, date: '2026-12-20', minutes_per_day: 90}\n",
    );
    for (id, files) in [
        ("rust29f-corporate", &[PLAIN, CORPORATE][..]),
        (
            "rust29f-corporate-used",
            &[PLAIN, CORPORATE, USED_TASKS, USED_GOALS][..],
        ),
        (
            "rust29f-corporate-interview",
            &[PLAIN, CORPORATE, USED_TASKS, INTERVIEW][..],
        ),
    ] {
        let h = used(id, &[&["init"]], files);
        same(&h, ARGS, false, id);
    }
}

/// The turn of a start collects a local repository, and counts one that fails.
#[test]
fn a_start_with_a_git_source_is_like_python() {
    strict(NOW);
    for (id, files) in [
        ("rust29f-used-git", &[PLAIN, USED_TASKS, GIT_SOURCE][..]),
        (
            "rust29f-used-git-missing",
            &[PLAIN, USED_TASKS, MISSING_REPO][..],
        ),
    ] {
        let h = used(id, &[&["init"]], files);
        git_home(&h);
        same(&h, ARGS, false, id);
    }
}

const PAGES_OFF: &[&[&str]] = &[&["init"], &["config", "set", "run_pages", "false"]];

/// With `run_pages` off a start writes no page and prints its step lines.
#[test]
fn a_start_with_run_pages_off_is_like_python() {
    strict(NOW);
    for (id, files) in [
        ("rust29f-pages-off", &[PLAIN][..]),
        (
            "rust29f-pages-off-used",
            &[PLAIN, USED_TASKS, USED_QUESTION, HANDOFF][..],
        ),
    ] {
        let h = used(id, PAGES_OFF, files);
        same(&h, ARGS, false, id);
    }
    let h = used(
        "rust29f-pages-off-no-refresh",
        PAGES_OFF,
        &[PLAIN, USED_TASKS],
    );
    let args = &["start", "--no-watch", "--no-web", "--no-refresh"];
    oracle::assert_same(&h, args, true, "pages off no refresh");
    let h = used(
        "rust29f-pages-on",
        &[&["init"], &["config", "set", "run_pages", "true"]],
        &[PLAIN, USED_TASKS],
    );
    same(&h, ARGS, false, "pages on, saved");
}

/// A profile term that only the printed step lines hold is redacted.
#[test]
fn a_start_with_run_pages_off_redacts_its_lines_like_python() {
    strict(NOW);
    let h = used(
        "rust29f-pages-off-terms",
        PAGES_OFF,
        &[PLAIN, USED_TASKS, HANDOFF, LINE_TERMS],
    );
    same(&h, ARGS, false, "rust29f-pages-off-terms");
}

/// The same in a home with no work, which takes the other native path.
#[test]
fn a_start_with_run_pages_off_and_no_work_redacts_its_lines_like_python() {
    strict(NOW);
    let h = used(
        "rust29f-pages-off-checklist",
        PAGES_OFF,
        &[PLAIN, CHECKLIST_TERM],
    );
    same(&h, ARGS, false, "rust29f-pages-off-checklist");
}

/// The same start with `run_pages` off prints the web app's line.
#[test]
fn the_usual_start_with_run_pages_off_prints_like_python() {
    strict(NOW);
    let peer = fake_web();
    let port = peer.port;
    let set: &'static [&'static str] =
        Box::leak(vec!["config", "set", "serve_port", leak(port.to_string())].into_boxed_slice());
    let cli: &'static [&'static [&'static str]] = Box::leak(
        vec![&["init"][..], set, &["config", "set", "run_pages", "false"]].into_boxed_slice(),
    );
    let files: &'static [(&'static str, &'static str)] = Box::leak(
        vec![
            PLAIN,
            ("day/web-token.json", TOKEN),
            (
                "day/web.json",
                leak(format!("{{\n  \"pid\": 1,\n  \"port\": {port}\n}}")),
            ),
        ]
        .into_boxed_slice(),
    );
    let mut h = home(
        Setup {
            id: "rust29f-usual-pages-off",
            cli,
            files,
        },
        false,
    );
    native_checkout(&mut h);
    h.aliases.push((port.to_string(), "<port>"));
    peer.track(h._dir.path(), &mut h.aliases);
    same(&h, &["start"], true, "usual pages off");
    same(
        &h,
        &["start", "--no-watch"],
        true,
        "usual pages off no watch",
    );
}

const NO_PAGES: &[&[&str]] = &[&["init"], &["config", "set", "run_pages", "false"]];

/// The web server ends at once: the lines printed before it stay, those of
/// `cmd_init` too. Native only, as the server is a stand-in.
#[test]
fn a_start_with_run_pages_off_and_a_failed_web_app_keeps_its_first_lines() {
    strict(NOW);
    for (id, fresh) in [
        ("rust29f-pages-off-web-fails", false),
        ("rust29f-pages-off-web-fails-new", true),
    ] {
        let mut h = used(id, NO_PAGES, &[PLAIN, USED_TASKS, HANDOFF]);
        fake_tools(&mut h, &[("front", "exit 3")]);
        // The home is restored first: a restore would remove the page.
        restore(&h);
        if fresh {
            std::fs::remove_file(h.data.join("profile.yaml")).unwrap();
            keep(&h);
        }
        let dist = h.home.join("dist");
        std::fs::create_dir_all(&dist).unwrap();
        std::fs::write(dist.join("index.html"), "<!doctype html>").unwrap();
        let front = h._dir.path().join("fake-bin/front");
        let args = &["start", "--no-watch", "--no-refresh"];
        let got = observe_configured(&h, args, &Side::Native, |cmd| {
            cmd.env("CAREERBREW_WEB_BIN", &front)
                .env("CAREERBREW_WEB_DIST", &dist)
                .env("CAREERBREW_NATIVE_PYTHON", &front);
        });
        assert_eq!(got.code, Some(2), "{id}: {got:?}");
        let lines: Vec<&str> = got.stdout.lines().collect();
        assert!(
            lines[0].starts_with("handoff from 2026-11-27: 2 item(s)"),
            "{id}: {got:?}"
        );
        let error = if fresh {
            assert!(lines[1].starts_with("data root: "), "{id}: {got:?}");
            assert!(
                lines[2].starts_with("created 1 file(s): profile.yaml"),
                "{got:?}"
            );
            assert!(lines[3].starts_with("next: "), "{id}: {got:?}");
            4
        } else {
            1
        };
        assert!(
            lines[error].starts_with("error: the web app did not start on port "),
            "{id}: {got:?}"
        );
    }
}

/// An active job search saves `jobs/search.json`, which a start reads none of.
#[test]
fn a_start_with_an_active_job_search_is_like_python() {
    strict(NOW);
    let h = used(
        "rust29f-used-search",
        &[&["init"], &["jobs", "search-start", "--date", "2026-11-02"]],
        &[PLAIN, USED_TASKS],
    );
    same(&h, ARGS, false, "used job search");
}

/// Accented names and files, links with other scripts in the host or path, a
/// `%` host and an outer space: each is read, listed and saved as Python does.
const OTHER_TEXT: (&str, &str) = (
    "work/projects.yaml",
    "projects:\n  caf\u{e9}:\n    sources:\n    - {kind: tracker, ref: \"CAF\\u00c9-1\", checked_at: null, status: ''}\n    - {kind: repo, ref: \"\\u00fcber/r\\u00e9sum\\u00e9\", checked_at: null, status: ''}\n    - {kind: chat, ref: \"#\\u00e9quipe\", checked_at: null, status: ''}\n    - {kind: url, ref: \"https://example.com/sp\\u00e9c\\u2026\", checked_at: null, status: ''}\n    - {kind: url, ref: \"https://b\\u00fccher.example.com/a\", checked_at: null, status: ''}\n    - {kind: url, ref: 'https://%s.example.com/api', checked_at: null, status: ''}\n    - {kind: repo, ref: \"https://github.com/\\u00fcber/repo?q=\\u00e9\", checked_at: null, status: ''}\n    - {kind: doc, ref: \"notes/absent \\u00e9.md\\u00a0\", checked_at: null, status: ''}\n    - {kind: tracker, ref: \"TWO\\nLINES-1\", checked_at: null, status: ''}\n    tasks: []\n",
);

#[test]
fn a_start_beside_text_outside_ascii_is_like_python() {
    strict(NOW);
    for (id, args) in [
        ("rust29f-other-text", ARGS),
        ("rust29f-other-text-once", ONCE),
    ] {
        let h = used(id, &[&["init"]], &[PLAIN, OTHER_TEXT]);
        same(&h, args, false, id);
    }
}

const SWITCH_GOAL: (&str, &str) = (
    "goals.yaml",
    "queue:\n- {id: j1, kind: job-search, title: Synthetic role, topics: [graphs], minutes_per_day: 60}\n",
);
const SWITCH_PLAN: (&str, &str) = (
    "out/reports/job-switch-2026-11-29.json",
    "{\"version\": 1, \"weeks\": [{\"week\": 1, \"date\": \"2027-01-04\", \"stage\": \"applications\", \"hours\": 40}]}",
);

/// Python reads `jobs/search.json` for this goal and plan, for a pace warning
/// that a start does not show.
#[test]
fn a_start_with_a_job_search_goal_and_a_switch_plan_is_like_python() {
    strict(NOW);
    let h = used(
        "rust29f-used-switch",
        &[&["init"], &["jobs", "search-start", "--date", "2026-11-02"]],
        &[PLAIN, USED_TASKS, SWITCH_GOAL, SWITCH_PLAN],
    );
    same(&h, ARGS, false, "used switch plan");
}

const LOCAL_CALENDARS: (&str, &str) = (
    "day/calendars.yaml",
    "calendars:\n- kind: ics\n  path: ~/work.ics\n- kind: ics\n  path: ~/work.ics\n  me: ['  Me@Example.INVALID ', '']\n- kind: ics\n  path: ~/gone.ics\n",
);
/// Ended, private, recurring and organized by the owner, and one still ahead.
const MEETINGS: &str = "BEGIN:VCALENDAR\nVERSION:2.0\nBEGIN:VEVENT\nUID:u1\nSUMMARY:Sample sync\nDTSTART:20261130T070000\nDTEND:20261130T073000\nEND:VEVENT\nBEGIN:VEVENT\nSUMMARY:Dentist\nCLASS:PRIVATE\nDTSTART:20261130T073000\nDTEND:20261130T080000\nEND:VEVENT\nBEGIN:VEVENT\nUID:u3\nSUMMARY:Weekly review\nRRULE:FREQ=WEEKLY\nORGANIZER:mailto:me@example.invalid\nDTSTART:20261123T080000\nDTEND:20261123T083000\nEND:VEVENT\nBEGIN:VEVENT\nUID:u4\nSUMMARY:Later\nDTSTART:20261130T150000\nDTEND:20261130T160000\nEND:VEVENT\nBEGIN:VEVENT\nUID:u5\nSUMMARY:Ends now\nDTSTART:20261130T083000\nDTEND:20261130T090000\nEND:VEVENT\nBEGIN:VEVENT\nSUMMARY:Daily sample\nRRULE:FREQ=DAILY\nDTSTART:20261130T060000\nDTEND:20261130T061500\nEND:VEVENT\nEND:VCALENDAR\n";

#[test]
fn a_start_with_a_local_calendar_is_like_python() {
    strict(NOW);
    for (id, files) in [
        (
            "rust29f-used-calendar",
            &[PLAIN, USED_TASKS, LOCAL_CALENDARS][..],
        ),
        // An encrypted home, and a home with no work.
        (
            "rust29f-used-calendar-sealed",
            &[USED_TASKS, LOCAL_CALENDARS][..],
        ),
        (
            "rust29f-used-calendar-no-work",
            &[PLAIN, LOCAL_CALENDARS][..],
        ),
    ] {
        calendar_start(used(id, &[&["init"]], files), id);
    }
}

fn calendar_start(h: Home, label: &str) {
    std::fs::write(h.home.join("work.ics"), MEETINGS).unwrap();
    // Each run restores the home, so the snapshot takes the calendar.
    let live = h.home.parent().unwrap();
    let snap = live.with_file_name("snap");
    std::fs::remove_dir_all(&snap).unwrap();
    copy_tree(live, &snap);
    same(&h, ARGS, false, label);
}

/// Links that `urlsplit` cleans, and ids beside a joiner or a combining mark,
/// which Python's `\\w` leaves out.
const ODD_LINKS: (&str, &str) = (
    "work/projects.yaml",
    "projects:\n  links:\n    sources:\n    - {kind: repo, ref: \"https://github.com/o/re\\npo\", checked_at: null, status: ''}\n    - {kind: chat, ref: \"https://x.slack.com/archives/C024\\u200d\", checked_at: null, status: ''}\n    - {kind: doc, ref: \"https://docs.google.com/document/d/abc\\u0301\", checked_at: null, status: ''}\n    - {kind: repo, ref: \"git\\thub/re\\u200dpo\", checked_at: null, status: ''}\n    tasks: []\n",
);

#[test]
fn a_start_beside_links_that_python_cleans_is_like_python() {
    strict(NOW);
    for (id, args) in [
        ("rust29f-odd-links", ARGS),
        ("rust29f-odd-links-once", ONCE),
    ] {
        let h = used(id, &[&["init"]], &[PLAIN, ODD_LINKS]);
        same(&h, args, false, id);
    }
}

/// Serve the same headers to the recorder and replay. A failed login
/// leaves the previous successful window available for retry.
fn mailbox(fail: bool) -> (u16, std::sync::mpsc::Receiver<String>) {
    use std::io::{BufRead, BufReader, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (send, seen) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let lines = BufReader::new(stream.try_clone().unwrap()).lines();
            let _ = send.send("connect".into());
            stream.write_all(b"* OK synthetic IMAP ready\r\n").unwrap();
            for line in lines.map_while(Result::ok) {
                let (tag, command) = line.split_once(' ').unwrap();
                let op = command.split(' ').next().unwrap().to_ascii_uppercase();
                match op.as_str() {
                    "CAPABILITY" => write!(stream, "* CAPABILITY IMAP4rev1\r\n").unwrap(),
                    "LOGIN" if fail => {
                        write!(stream, "{tag} NO unavailable\r\n").unwrap();
                        continue;
                    }
                    "EXAMINE" => write!(stream, "* 1 EXISTS\r\n").unwrap(),
                    "SEARCH" => {
                        let _ = send.send(command.to_ascii_uppercase());
                        write!(stream, "* SEARCH 1\r\n").unwrap();
                    }
                    "FETCH" => {
                        let header = "Message-ID: <sample@example.invalid>\r\nFrom: demo@example.invalid\r\nSubject: Technical interview\r\nDate: Mon, 30 Nov 2026 08:00:00 +0000\r\n\r\n";
                        write!(stream,"* 1 FETCH (BODY[HEADER.FIELDS (MESSAGE-ID FROM SUBJECT DATE)] {{{}}}\r\n{header})\r\n",header.len()).unwrap();
                    }
                    "LOGOUT" => {
                        let _ = write!(stream, "* BYE done\r\n");
                    }
                    _ => {}
                }
                if write!(stream, "{tag} OK done\r\n").is_err() || op == "LOGOUT" {
                    break;
                }
            }
        }
    });
    (port, seen)
}

const FRESH_SOURCE: &str = "2099-11-30T08:00:00";
const STALE_SOURCE: &str = "2020-11-30T08:00:00";

fn subscription_home(id: &'static str, source: &str, at: &str) -> Home {
    let h = used(id, &[&["init"]], &[PLAIN, USED_TASKS]);
    std::fs::write(
        h.data.join("day/cursors.json"),
        format!(r#"{{"{source}":{{"at":"{at}","ok":true}}}}"#),
    )
    .unwrap();
    h
}

#[test]
fn start_polls_only_due_mail_and_retries_a_failed_window() {
    strict(NOW);
    for (id, at, fail) in [
        ("start-mail-fresh", FRESH_SOURCE, false),
        ("start-mail-due", STALE_SOURCE, false),
        ("start-mail-fail", STALE_SOURCE, true),
    ] {
        let (port, seen) = mailbox(fail);
        let mut h = subscription_home(id, "mail", at);
        h.aliases.push((format!("port: {port}"), "port: <imap>"));
        std::fs::write(h.data.join("mail.yaml"),format!("accounts:\n- {{kind: imap, name: demo, host: 127.0.0.1, port: {port}, starttls: false, user: 'env:CB_SAMPLE', password: 'env:CB_SAMPLE'}}\n")).unwrap();
        with_env(&mut h, "CB_SAMPLE", "synthetic");
        keep(&h);
        same(&h, ARGS, false, id);
        let reads = seen.try_iter().collect::<Vec<_>>();
        if !oracle::recording() {
            assert_eq!(
                reads.iter().filter(|s| *s == "connect").count(),
                usize::from(at != FRESH_SOURCE),
                "{id}: {reads:?}"
            );
        }
        if fail {
            let cursor: serde_json::Value =
                serde_json::from_slice(&std::fs::read(h.data.join("day/cursors.json")).unwrap())
                    .unwrap();
            assert_eq!(cursor["mail"]["last_good"], at);
        } else if at == STALE_SOURCE {
            assert!(
                reads.iter().any(|r| r.contains("SINCE 16-NOV-2026")),
                "{reads:?}"
            );
            for path in ["jobs/inbox.jsonl", "day/2026-11-30.jsonl"] {
                let rows = std::fs::read_to_string(h.data.join(path)).unwrap();
                assert_eq!(rows.matches("Technical interview").count(), 1, "{rows}");
            }
        }
    }
}

fn subscription_server(fail: bool) -> (String, std::sync::mpsc::Receiver<()>) {
    let (send, seen) = std::sync::mpsc::channel();
    use std::io::{BufRead, BufReader, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/sample.ics", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut headers = BufReader::new(stream.try_clone().unwrap())
                .lines()
                .map_while(Result::ok);
            assert!(headers.next().unwrap().starts_with("GET /sample.ics "));
            send.send(()).unwrap();
            for header in headers {
                if header.is_empty() {
                    break;
                }
            }
            let (status, body) = if fail {
                ("503 Unavailable", "")
            } else {
                ("200 OK","BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:sample\r\nSUMMARY:Subscription meeting\r\nDTSTART:20261130T070000Z\r\nDTEND:20261130T073000Z\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n")
            };
            let _ = write!(
                stream,
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    (url, seen)
}

#[test]
fn linked_calendar_uses_the_saved_roster() {
    strict(NOW);
    for (team, personal) in [
        ("team: []\n", false),
        ("team:\n- name: Subscription\n", true),
    ] {
        let (url, seen) = subscription_server(false);
        let mut h = subscription_home("linked-team", "calendar", STALE_SOURCE);
        with_env(&mut h, "CB_SAMPLE", &url);
        for (file, data) in [
            (
                "day/calendars.yaml",
                "calendars:\n- {kind: ics, url: 'env:CB_SAMPLE'}\n",
            ),
            ("work/team.yaml", team),
            (
                "work/feed-rules.yaml",
                "rules:\n- {name: mates, when: {team: true}, personal: true}\n",
            ),
        ] {
            std::fs::write(h.data.join(file), data).unwrap();
        }
        keep(&h);
        let result = observe_current(&h, &["day", "watch", "once"], &Side::Native);
        assert_eq!(result.code, Some(0));
        assert_eq!(seen.try_iter().count(), 1);
        let rows = std::fs::read_to_string(h.data.join("day/2026-11-30.jsonl")).unwrap();
        assert!(
            rows.lines().any(|line| {
                let row: serde_json::Value = serde_json::from_str(line).unwrap();
                row["kind"] == "meeting"
                    && row["title"] == "Subscription meeting"
                    && row["personal"].as_bool().unwrap_or(false) == personal
            }),
            "{rows}"
        );
    }
}

#[test]
fn start_refreshes_subscribed_calendars_and_survives_unavailable_feeds() {
    strict(NOW);
    for (id, graph, at, fail) in [
        ("start-ics-fresh", false, FRESH_SOURCE, false),
        ("start-ics-due", false, STALE_SOURCE, false),
        ("start-ics-fail", false, STALE_SOURCE, true),
        ("start-graph-fresh", true, FRESH_SOURCE, false),
        ("start-graph-due", true, STALE_SOURCE, false),
        ("start-graph-fail", true, STALE_SOURCE, true),
    ] {
        let mut h = subscription_home(id, "calendar", at);
        let mut requests = None;
        let source = if graph {
            let http = h.home.join("http");
            let host = http.join("graph.microsoft.com");
            std::fs::create_dir_all(&host).unwrap();
            let reply = host.join("v1.0_me_calendarView.json");
            let response = if fail {
                serde_json::json!({"__status":503})
            } else {
                serde_json::json!({"value":[{
                    "subject":"Subscription meeting","id":"sample","type":"singleInstance","isOrganizer":false,
                    "sensitivity":"normal","showAs":"busy",
                    "start":{"dateTime":"2026-11-30T07:00:00Z"},
                    "end":{"dateTime":"2026-11-30T07:30:00Z"}
                }]})
            };
            std::fs::write(&reply, response.to_string()).unwrap();
            h.oracle_inputs.push(reply);
            with_env(&mut h, "CAREERBREW_HTTP_FIXTURES", http.to_str().unwrap());
            with_env(&mut h, "CB_SAMPLE", "synthetic");
            "kind: graph, token: 'env:CB_SAMPLE'"
        } else {
            let (url, seen) = subscription_server(fail);
            requests = Some((url.clone(), seen));
            with_env(&mut h, "CB_SAMPLE", &url);
            h.aliases.push((url, "<subscription>"));
            "kind: ics, url: 'env:CB_SAMPLE'"
        };
        std::fs::write(
            h.data.join("day/calendars.yaml"),
            format!("calendars:\n- {{{source}}}\n"),
        )
        .unwrap();
        keep(&h);
        same(&h, ARGS, false, id);
        // Python reports 24 reads for the failing subscription. Replay runs only native.
        if let Some((url, seen)) = requests.filter(|_| !oracle::recording()) {
            private_logs(&h, &[&url]);
            assert_eq!(seen.try_iter().count(), 1, "{id}");
        }
        let rows = std::fs::read_to_string(h.data.join("day/2026-11-30.jsonl")).unwrap_or_default();
        assert_eq!(
            rows.contains("Subscription meeting"),
            at == STALE_SOURCE && !fail,
            "{id}: {rows}"
        );
        if fail {
            let events = std::fs::read_to_string(h.data.join("logs/events.jsonl")).unwrap();
            assert!(events.contains("calendar.error"), "{id}: {events}");
        }
    }
}

#[path = "step_rust29f_used/subscriptions.rs"]
mod subscriptions;

fn private_logs(h: &Home, planted: &[&str]) {
    for (_, bytes) in data_tree(&h.data.join("logs")) {
        for value in planted {
            assert!(
                !String::from_utf8_lossy(&bytes).contains(value),
                "private source in log"
            );
        }
    }
}

#[test]
fn quoted_imap_port_collects_once() {
    strict(NOW);
    let (port, calls) = mailbox(false);
    let mut h = subscription_home("quoted-port", "mail", STALE_SOURCE);
    std::fs::write(h.data.join("mail.yaml"), format!("accounts:\n- {{kind: imap, host: 127.0.0.1, port: '{port}', starttls: false, name: demo, user: 'env:CB_USER', password: 'env:CB_PASS'}}\n")).unwrap();
    with_env(&mut h, "CB_USER", "canary-inbox-user");
    with_env(&mut h, "CB_PASS", "canary-inbox-pass");
    let out = observe_current(&h, ARGS, &Side::Native);
    assert_eq!(out.code, Some(0));
    assert_eq!(calls.try_iter().filter(|s| s == "connect").count(), 1);
    let rows = std::fs::read_to_string(h.data.join("day/2026-11-30.jsonl")).unwrap();
    assert_eq!(rows.matches("Technical interview").count(), 1);
    private_logs(&h, &["canary-inbox-user", "canary-inbox-pass"]);
}

#[test]
fn a_damaged_source_list_precedes_mail_and_subscription_reads() {
    strict(NOW);
    let id = "subscription-refusal";
    let (url, requests) = subscription_server(false);
    let (port, calls) = mailbox(false);
    let mut h = subscription_home(id, "calendar", STALE_SOURCE);
    with_env(&mut h, "CB_LINK", &url);
    fake_tools(
        &mut h,
        &[("op", r#"echo read >> "$HOME/reads"; echo "$CB_LINK""#)],
    );
    std::fs::write(
        h.data.join("day/calendars.yaml"),
        "calendars:\n- {kind: ics, url: 'op://sample/ics/link'}\n",
    )
    .unwrap();
    std::fs::write(h.data.join("mail.yaml"),format!("accounts:\n- {{kind: imap, host: 127.0.0.1, port: {port}, starttls: false, user: 'env:CB_LINK', password: 'env:CB_LINK'}}\n")).unwrap();
    std::fs::write(h.data.join("work/sources.yaml"), "sources: 3\n").unwrap();
    keep(&h);
    assert_damage(&h, ARGS, "error: work/sources.yaml, line 1: sources must be a list (fix: restore it from a backup). Nothing was changed.");
    assert_eq!(requests.try_iter().count(), 0);
    assert_eq!(calls.try_iter().count(), 0);
    assert!(!h.home.join("reads").exists());
}
