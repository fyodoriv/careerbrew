//! `careerbrew start` and `day watch once` in a home that holds records of
//! daily work (#2456): sessions, loops, the team, growth days, the machine
//! record and the day's work files. Python answers are recorded on Linux.
mod common;
#[allow(dead_code)]
#[path = "common/oracle.rs"]
mod oracle;
#[allow(dead_code)]
#[path = "common/refresh.rs"]
mod refresh;

use common::*;
use refresh::*;

type Files = &'static [(&'static str, &'static str)];

const NOW: &str = "2026-11-30T09:00:00";
const START: &[&str] = &["start", "--no-watch", "--no-web"];
const ONCE: &[&str] = &["day", "watch", "once"];

const PLAIN: (&str, &str) = (".plaintext", "");
const TASKS: (&str, &str) = (
    "work/tasks.yaml",
    "tasks:\n- id: t1\n  title: Ship the sample export\n  status: open\n  estimate_h: 2\n  source: user\n",
);
const SESSIONS: (&str, &str) = (
    "work/sessions.json",
    r#"{"claims": [], "quiet_receipts": {}, "sessions": [{"day": "2026-11-30", "ended": "", "handoff": "", "handoff_id": "", "handoff_link": "", "id": "s1", "opening_brief": "", "project": "sample", "project_incarnation": "5048be67aa304a69a1fbb8d3021f92c1", "record_id": "969695527a1d442fbe78fd12c602be3b", "started": "2026-11-30T08:00:00+00:00"}]}"#,
);
const LOOPS: (&str, &str) = (
    "day/loops.json",
    r#"{"inputs": {}, "loops": [{"day": "2026-11-30", "id": "c1", "kind": "cron", "started": "2026-11-30T08:00+00:00", "step": "", "stopped": ""}], "passes": []}"#,
);
const TEAM: (&str, &str) = ("work/team.yaml", "team:\n- name: sample-mate\n");
const GROWTH: (&str, &str) = (
    "growth/days.jsonl",
    "{\"day\": \"2026-11-30\", \"ai_h\": 1.0, \"hours\": 2.0, \"target\": 0.2}\n",
);
const MACHINE: (&str, &str) = ("machine.yaml", "role: personal\nlabel: personal\n");
const WORK_TODAY: (&str, &str) = (
    "day/work-2026-11-30.json",
    r#"{"day": "2026-11-30", "handled": {}, "rows": [{"at": "2026-11-30T08:30:00+00:00", "attempt": 0, "ended": "2026-11-30T08:30:00+00:00", "error_class": "", "link": "", "needs_you": "", "next": "", "retry": false, "seconds": null, "started": "", "status": "done", "step": "/sample-step", "summary": "sample", "timed_out": false, "verify": ""}]}"#,
);
const HISTORY: (&str, &str) = (
    "day/work-history.json",
    r#"{"days": {"2026-11-30": {"/sample-step": {"seconds": null, "status": "done"}}}}"#,
);

const GROWTH_TWO: (&str, &str) = (
    "growth/days.jsonl",
    "{\"day\": \"2026-11-29\", \"ai_h\": 0.5, \"hours\": 3.0, \"target\": 0.2}\n{\"day\": \"2026-11-30\", \"ai_h\": 1.0, \"hours\": 2.0, \"target\": 0.2}\n",
);
const WORK_BEFORE: (&str, &str) = (
    "day/work-2026-11-29.json",
    r#"{"day": "2026-11-29", "handled": {}, "rows": [{"at": "2026-11-29T10:00:00+00:00", "attempt": 0, "ended": "2026-11-29T10:00:00+00:00", "error_class": "", "link": "", "needs_you": "Answer the sample question", "next": "", "retry": false, "seconds": null, "started": "", "status": "needs_you", "step": "/sample-step", "summary": "sample", "timed_out": false, "verify": ""}]}"#,
);
const HISTORY_TWO: (&str, &str) = (
    "day/work-history.json",
    r#"{"days": {"2026-11-29": {"/sample-step": {"seconds": null, "status": "needs_you"}}, "2026-11-30": {"/sample-step": {"seconds": null, "status": "done"}}}}"#,
);
const PROJECTS: (&str, &str) = (
    "work/projects.yaml",
    "projects:\n  sample:\n    incarnation_id: 5048be67aa304a69a1fbb8d3021f92c1\n    created_at: '2026-11-29T15:00:00+00:00'\n    memory: ''\n    stale_after_days: 7\n    sources: []\n    tasks: []\n",
);

/// One day of every record.
const ONE_DAY: Files = &[
    PLAIN, TASKS, SESSIONS, LOOPS, TEAM, GROWTH, MACHINE, WORK_TODAY, HISTORY,
];
/// Two days of records, with a project.
const TWO_DAYS: Files = &[
    PLAIN,
    TASKS,
    PROJECTS,
    SESSIONS,
    LOOPS,
    TEAM,
    GROWTH_TWO,
    MACHINE,
    WORK_BEFORE,
    WORK_TODAY,
    HISTORY_TWO,
];
const CUT_SESSIONS: Files = &[PLAIN, TASKS, ("work/sessions.json", "{\"sessions\": [")];
const CUT_LOOPS: Files = &[PLAIN, TASKS, ("day/loops.json", "{\"loops\": [")];
const CUT_TEAM: Files = &[PLAIN, TASKS, ("work/team.yaml", "team:\n- name: [\n")];
const CUT_GROWTH: Files = &[PLAIN, TASKS, ("growth/days.jsonl", "{\"day\": \n")];
/// Written after the setup, which itself refuses a damaged machine record.
const CUT_MACHINE: (&str, &str) = ("machine.yaml", "role: [\n");
const CUT_WORK: Files = &[PLAIN, TASKS, ("day/work-2026-11-30.json", "{\"rows\": [")];
const CUT_HISTORY: Files = &[PLAIN, TASKS, ("day/work-history.json", "{\"days\":")];

/// The pinned Python runs from another checkout than the built program.
fn used(id: &'static str, files: Files) -> Home {
    after(id, files, &[&["init"]])
}

fn after(id: &'static str, files: Files, cli: &'static [&'static [&'static str]]) -> Home {
    let mut h = home(Setup { id, cli, files }, false);
    native_checkout(&mut h);
    h
}

/// Native gives the answer Python gave for this home.
fn compare(h: &Home, args: &[&str], label: &str) {
    let start = oracle::start_with(h, args, |name, text| {
        if !matches!(name, "day/watch.json" | "day/cursors.json") {
            return text;
        }
        let mut value = serde_json::from_str(&text).unwrap();
        mask_json(&mut value);
        value.to_string()
    });
    let want = oracle::answer(
        &format!("day-records/{label}"),
        serde_json::json!([start]),
        || {
            let expected = run(h, args, &Side::Python, false);
            serde_json::json!({"args": args, "python": oracle::result(&expected)})
        },
    );
    assert_eq!(want["args"], serde_json::json!(args));
    // A machine record or team file that Python cannot read stays with it,
    // before the first write.
    let cut = [
        "day-records-machine-",
        "day-records-team-",
        "day-records-team-number-",
        "day-records-second-",
    ]
    .iter()
    .any(|start| label.starts_with(start));
    let corporate = label.starts_with("day-records-corporate-");
    if corporate || (cut && !label.starts_with("day-records-machine-empty-")) {
        assert_refused_unwritten(h, args, label);
        return;
    }
    let direct = run(h, args, &Side::Native, false);
    assert_eq!(oracle::result(&direct), want["python"], "{label}: {args:?}");
}

#[test]
fn daily_work_records_need_no_python() {
    strict(NOW);
    let cases: [(&'static str, Files); 10] = [
        ("day-records-plain", &[PLAIN, TASKS]),
        ("day-records-one", ONE_DAY),
        ("day-records-two", TWO_DAYS),
        ("day-records-sessions", CUT_SESSIONS),
        ("day-records-loops", CUT_LOOPS),
        ("day-records-team", CUT_TEAM),
        ("day-records-growth", CUT_GROWTH),
        ("day-records-machine", &[PLAIN, TASKS]),
        ("day-records-work", CUT_WORK),
        ("day-records-history", CUT_HISTORY),
    ];
    for (id, files) in cases {
        let h = used(id, files);
        if id == "day-records-machine" {
            std::fs::write(h.data.join(CUT_MACHINE.0), CUT_MACHINE.1).unwrap();
            keep(&h);
        }
        compare(&h, START, &format!("{id}-start"));
        compare(&h, ONCE, &format!("{id}-once"));
    }
}

/// Written after the setup.
const NUMBER_TEAM: (&str, &str) = ("work/team.yaml", "team: 5\n");
const EMPTY_MACHINE: (&str, &str) = ("machine.yaml", "");
const CORPORATE: (&str, &str) = ("machine.yaml", "role: corporate\nlabel: work\n");
const CUT_TEAM_LATE: (&str, &str) = ("work/team.yaml", "team:\n- name: [\n");

/// Writes `file` into the home after its setup.
fn late(h: &Home, file: (&str, &str)) {
    let path = h.data.join(file.0);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, file.1).unwrap();
    keep(h);
}

#[test]
fn a_team_number_and_a_corporate_machine_hand_over() {
    strict(NOW);
    for (id, file) in [
        ("day-records-team-number", NUMBER_TEAM),
        ("day-records-machine-empty", EMPTY_MACHINE),
        ("day-records-corporate", CORPORATE),
    ] {
        let h = used(id, &[PLAIN, TASKS]);
        late(&h, file);
        compare(&h, START, &format!("{id}-start"));
        compare(&h, ONCE, &format!("{id}-once"));
    }
}

/// A later run of the day has today's log and may not save one again.
#[test]
fn a_second_run_reads_the_team_and_machine_records_first() {
    strict(NOW);
    for (id, file) in [
        ("day-records-second-team", CUT_TEAM_LATE),
        ("day-records-second-machine", CUT_MACHINE),
    ] {
        let h = after(id, &[PLAIN, TASKS], &[&["init"], &["day", "watch", "once"]]);
        late(&h, file);
        compare(&h, ONCE, &format!("{id}-once"));
    }
}

/// The refresh of this start replans the promotion, and `changes` or `prep`
/// is a link to a folder outside the data folder (#1835).
#[test]
fn a_start_that_replans_in_a_home_with_a_linked_folder() {
    strict(NOW);
    for (id, folder) in [
        ("day-records-linked-changes", "changes"),
        ("day-records-linked-prep", "prep"),
    ] {
        let h = after(id, &[PLAIN], &[START]);
        // The shipped ladder reads as changed since the last start.
        let path = h.data.join("changes/snapshot.json");
        let mut snapshot: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        snapshot["ladders"]["generic-swe"] = "0000000000000000".into();
        // A company changed too, so the pivot writes `prep/stale.json`.
        let companies = snapshot["companies"].as_object_mut().unwrap();
        let company = companies.keys().next().unwrap().clone();
        companies.insert(company, "0000000000000000".into());
        std::fs::write(&path, snapshot.to_string()).unwrap();
        age_cursors(&h);
        let link = h.data.join(folder);
        let kept = h.data.join(format!("../kept-{folder}"));
        if link.is_dir() {
            std::fs::rename(&link, &kept).unwrap();
        } else {
            std::fs::create_dir_all(&kept).unwrap();
        }
        let target = format!("../kept-{folder}");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        keep(&h);
        same(&h, START, false, id);
        assert!(std::fs::read_link(&link).is_ok_and(|to| to.to_str() == Some(&target)));
        let written = if folder == "prep" {
            "stale.json"
        } else {
            "snapshot.json"
        };
        assert!(kept.join(written).is_file(), "{id}: {written}");
    }
}

/// The linked `changes` folder takes no new file. Python records the error
/// for that source and finishes the start.
#[test]
fn a_start_beside_a_read_only_changes_folder_matches_python() {
    use std::os::unix::fs::PermissionsExt;
    strict(NOW);
    let h = after("day-records-read-only-changes", &[PLAIN], &[START]);
    let path = h.data.join("changes/snapshot.json");
    let mut snapshot: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    snapshot["ladders"]["generic-swe"] = "0000000000000000".into();
    std::fs::write(&path, snapshot.to_string()).unwrap();
    age_cursors(&h);
    // Outside the copied home, so a run can be restored over it.
    let kept = h.home.parent().unwrap().with_file_name("read-only");
    std::fs::rename(h.data.join("changes"), &kept).unwrap();
    std::os::unix::fs::symlink("../../read-only", h.data.join("changes")).unwrap();
    let mode =
        |bits| std::fs::set_permissions(&kept, std::fs::Permissions::from_mode(bits)).unwrap();
    assert!(
        h.data.join("changes/snapshot.json").is_file(),
        "the link resolves"
    );
    mode(0o500);
    keep(&h);
    same(&h, START, false, "a read-only changes folder");
    mode(0o700);
}

/// Settings of daily use, as `config set` writes them (#1835).
const DAILY_SETTINGS: [(&str, &str); 3] = [
    (
        "day-records-settings-daily",
        "ladder: generic-swe\ntarget_level: senior\nbackup_targets: [~/Backups/careerbrew]\nnotify_events: true\nwork_days: [0, 1, 2, 3, 4]\nstandup_minutes: 10\nwork_wrap_minutes: 20\n",
    ),
    (
        "day-records-settings-own-hours",
        "timezone: Etc/UTC\nwork_start: '10:00'\nwork_end: '16:00'\n",
    ),
    ("day-records-settings-empty", "{}\n"),
];
/// A value no turn takes.
const ODD_SETTINGS: (&str, &str) = ("settings.yaml", "work_days: weekdays\n");

#[test]
fn a_start_with_daily_settings_matches_python() {
    strict(NOW);
    for (id, text) in DAILY_SETTINGS {
        let h = used(id, &[PLAIN, TASKS]);
        late(&h, ("settings.yaml", text));
        compare(&h, START, &format!("{id}-start"));
    }
    let h = used("day-records-settings-odd", &[PLAIN, TASKS]);
    late(&h, ODD_SETTINGS);
    assert_refused_unwritten(&h, START, "an odd setting");
}
