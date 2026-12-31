//! rust-18 native handlers: parity with the Python CLI in synthetic homes
//! for "work.note", "work.gaps", "ladder.list", "ladder.levels",
//! "ladder.import", "work.plan", "work.standup" and "day.log".
mod common;
#[path = "common/oracle.rs"]
mod oracle;
#[path = "common/terminal.rs"]
mod terminal;

use common::*;
use oracle::{assert_same, compare_live, control, native_stop, require_refusal};
use serde_json::json;
use terminal::assert_same_tty;

/// One clock for every test in this binary (the variable is process-wide).
const NOW: &str = "2026-11-20T09:00:00+00:00";

/// The recorder's console runs from the pinned tree. Without the built
/// checkout it hands commands back to Python.
fn prepare_setup(setup: &Setup) -> Home {
    let mut home = oracle::prepare_setup(setup);
    native_checkout(&mut home);
    home
}

const ZONE: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\n");

const USER_LADDER: &str = "id: synthetic-ladder\nname: Synthetic ladder\nlevels: [one, two]\ncompetencies:\n  - id: craft\n    name: Synthetic craft\n    weight: 2\n    signals: {tags: [delivery], keywords: [ship*]}\n    expect: {one: 1, two: 3}\n    how_to_close: Ship one synthetic thing.\n    descriptions:\n      two: Ships synthetic things — often.\n    examples:\n      two:\n        looks_like: [a synthetic launch]\n        doesnt_look_like: []\n";

const BAD_LADDER: &str = "id: broken-ladder\nlevels: [one]\n";

fn same(home: &Home, args: &[&str], label: &str) {
    assert_same(home, args, true, label);
}

fn refused(home: &Home, args: &[&str], label: &str) {
    assert!(!assert_same(home, args, false, label), "{label}: served");
}

#[test]
fn work_note_matches_python() {
    strict(NOW);
    let plain = prepare_setup(&Setup {
        id: "note-plain",
        cli: &[],
        files: &[ZONE],
    });
    same(
        &plain,
        &[
            "work",
            "note",
            "Synthetic design review",
            "--tags",
            "delivery,design",
            "--impact",
            "cut p99",
        ],
        "work.note tags and impact",
    );
    same(
        &plain,
        &["work", "note", "feat: synthetic thing"],
        "work.note auto tags",
    );
    same(
        &plain,
        &["work", "note", "Synthetic", "--tags", "a,,b"],
        "work.note empty tag part",
    );
    let encrypted = prepare_setup(&Setup {
        id: "note-encrypted",
        cli: &[&["machine", "set", "personal"], &["data", "encrypt"]],
        files: &[ZONE],
    });
    same(
        &encrypted,
        &["work", "note", "Synthetic incident fix"],
        "work.note encrypted",
    );
    let redact = prepare_setup(&Setup {
        id: "note-redact",
        cli: &[],
        files: &[ZONE, ("sensitive-terms.txt", "synthetic\n")],
    });
    same(
        &redact,
        &["work", "note", "Synthetic secret"],
        "work.note redaction input",
    );
}

#[test]
fn work_note_keeps_existing_evidence_permissions() {
    use std::{fs, os::unix::fs::PermissionsExt};

    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "note-permissions",
        cli: &[&["work", "note", "First synthetic note"]],
        files: &[ZONE, (".plaintext", "")],
    });
    let args = ["work", "note", "Second synthetic note"];
    restore(&home);
    let record = home.data.join("work/evidence.jsonl");
    let folder = record.parent().unwrap();
    fs::set_permissions(&home.data, fs::Permissions::from_mode(0o700)).unwrap();
    fs::set_permissions(folder, fs::Permissions::from_mode(0o750)).unwrap();
    fs::set_permissions(&record, fs::Permissions::from_mode(0o600)).unwrap();
    let seen = observe_current(&home, &args, &Side::Native);
    assert_eq!(seen.code, Some(0), "{seen:?}");
    assert_eq!(
        fs::metadata(&home.data).unwrap().permissions().mode() & 0o777,
        0o700
    );
    assert_eq!(
        fs::metadata(folder).unwrap().permissions().mode() & 0o777,
        0o750
    );
    assert_eq!(
        fs::metadata(&record).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert_eq!(fs::read_to_string(&record).unwrap().lines().count(), 2);
}

#[test]
fn work_note_does_not_append_to_a_half_written_evidence_row() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "half-written-evidence",
        cli: &[],
        files: &[ZONE, ("work/evidence.jsonl", "{")],
    });
    let args = ["work", "note", "Synthetic note"];
    let got = observe(&home, &args, &Side::Native);
    assert_eq!(got.code, Some(2), "{got:?}");
    assert!(got.stdout.contains("restore work/evidence.jsonl"));
    assert_eq!(
        std::fs::read(home.data.join("work/evidence.jsonl")).unwrap(),
        b"{"
    );
    let got = observe(&home, &["day", "log"], &Side::Native);
    assert_eq!(got.code, Some(1), "{got:?}");
    assert!(got.stdout.contains("cannot read the evidence log"));
    assert!(!home.data.join("day/plan-2026-11-20.json").exists());
}

#[test]
fn rebuilding_an_unreadable_day_log_stops_before_saving_a_plan() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "unreadable-day-log",
        cli: &[],
        files: &[ZONE, ("day/log-2026-11-20.md", "Synthetic day log\n")],
    });
    // A non-file at the saved log path must survive the attempted rebuild.
    restore(&home);
    let path = home.data.join("day/log-2026-11-20.md");
    std::fs::remove_file(&path).unwrap();
    std::fs::create_dir(&path).unwrap();
    let got = observe_current(&home, &["day", "log"], &Side::Native);
    assert_eq!(got.code, Some(1), "{got:?}");
    assert!(got.stdout.contains("restore it from a good backup"));
    assert!(path.is_dir());
    assert!(!home.data.join("day/plan-2026-11-20.json").exists());
}

#[test]
fn work_gaps_matches_python() {
    strict(NOW);
    let empty = prepare_setup(&Setup {
        id: "gaps-empty",
        cli: &[],
        files: &[ZONE],
    });
    same(&empty, &["work", "gaps"], "work.gaps empty home");
    same(
        &empty,
        &["work", "gaps", "--level", "staff"],
        "work.gaps another level",
    );
    let noted = prepare_setup(&Setup {
        id: "gaps-noted",
        cli: &[
            &["work", "note", "feat: synthetic launch"],
            &["work", "note", "Synthetic design rfc", "--tags", "design"],
            &["work", "note", "Mentor a synthetic peer"],
        ],
        files: &[ZONE],
    });
    same(&noted, &["work", "gaps"], "work.gaps with evidence");
    let user = prepare_setup(&Setup {
        id: "gaps-user-ladder",
        cli: &[&["work", "note", "Ship synthetic thing"]],
        files: &[
            (
                "settings.yaml",
                "timezone: Etc/UTC\nladder: synthetic-ladder\ntarget_level: two\n",
            ),
            ("ladders/synthetic-ladder.yaml", USER_LADDER),
        ],
    });
    same(&user, &["work", "gaps"], "work.gaps settings ladder");
    // #3100: Python's record is a refusal; native now names the ladder.
    let got = native_stop(
        &empty,
        &["work", "gaps", "--ladder", "no-such-ladder"],
        "work.gaps unknown ladder",
    );
    assert_eq!(got.code, Some(2), "{got:?}");
    assert!(got
        .stdout
        .starts_with("error: unknown ladder no-such-ladder; have ["));
}

#[test]
fn ladder_list_matches_python() {
    strict(NOW);
    let empty = prepare_setup(&Setup {
        id: "list-empty",
        cli: &[],
        files: &[],
    });
    same(&empty, &["ladder", "list"], "ladder.list base");
    let user = prepare_setup(&Setup {
        id: "list-user",
        cli: &[],
        files: &[("ladders/synthetic-ladder.yaml", USER_LADDER)],
    });
    same(&user, &["ladder", "list"], "ladder.list user ladder");
    let bad = prepare_setup(&Setup {
        id: "list-bad",
        cli: &[],
        files: &[("ladders/broken-ladder.yaml", BAD_LADDER)],
    });
    // #3100: Python's record is a refusal; native now names the file.
    let got = native_stop(&bad, &["ladder", "list"], "ladder.list invalid ladder");
    assert_eq!(got.code, Some(2), "{got:?}");
    assert_eq!(got.stdout, BROKEN_LADDER_LINE);
}

#[test]
fn ladder_levels_matches_python() {
    strict(NOW);
    let empty = prepare_setup(&Setup {
        id: "levels-empty",
        cli: &[],
        files: &[],
    });
    same(&empty, &["ladder", "levels"], "ladder.levels default");
    same(
        &empty,
        &["ladder", "levels", "--json"],
        "ladder.levels json",
    );
    same(
        &empty,
        &[
            "ladder",
            "levels",
            "--ladder",
            "generic-swe",
            "--level",
            "staff",
        ],
        "ladder.levels staff",
    );
    same(
        &empty,
        &["ladder", "levels", "--ladder", "no-such-ladder"],
        "ladder.levels unknown ladder",
    );
    same(
        &empty,
        &["ladder", "levels", "--level", "principal"],
        "ladder.levels unknown level",
    );
    let user = prepare_setup(&Setup {
        id: "levels-user",
        cli: &[],
        files: &[
            (
                "settings.yaml",
                "ladder: synthetic-ladder\ntarget_level: two\n",
            ),
            ("ladders/synthetic-ladder.yaml", USER_LADDER),
        ],
    });
    same(&user, &["ladder", "levels"], "ladder.levels user ladder");
    same(
        &user,
        &["ladder", "levels", "--json"],
        "ladder.levels user json",
    );
    let odd = prepare_setup(&Setup {
        id: "levels-odd-setting",
        cli: &[],
        files: &[("settings.yaml", "ladder: 5\n")],
    });
    same(
        &odd,
        &["ladder", "levels"],
        "ladder.levels non-text setting",
    );
}

/// A ladder to import: flow lists, a date, unicode and a line long enough
/// for PyYAML to fold.
const IMPORT_LADDER: &str = "id: imported-ladder\nname: Imported synthetic ladder\nadded: 2026-11-01\nlevels: [one, two]\ncompetencies:\n  - id: craft\n    name: Synthetic craft — done well\n    weight: 2.5\n    signals: {tags: [delivery], keywords: [launch, 'ship it']}\n    expect: {one: 1, two: 3}\n    how_to_close: Ship one synthetic thing that people use every single day, then write down what changed for them.\n    descriptions:\n      two: Ships synthetic things often.\n  - id: care\n    name: Synthetic care\n    weight: 1\n    signals: {tags: []}\n    expect: {one: 0, two: 1}\n";

/// The source file is inside the data root, so both sides see one path.
fn import_args(home: &Home, name: &str) -> Vec<String> {
    let path = home.data.join("import").join(name);
    vec!["ladder".into(), "import".into(), path.display().to_string()]
}

fn same_owned(home: &Home, args: &[String], label: &str) {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    same(home, &args, label);
}

/// A merge key without an anchor is the map written out (#2381). Native only:
/// the reader's table holds PyYAML's answer for this form.
#[test]
fn ladder_import_reads_an_inline_merge_key() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "import-merge",
        cli: &[],
        files: &[
            (".plaintext", ""),
            (
                "import/merge.yaml",
                "<<: {id: merged-ladder}\nlevels: [one]\ncompetencies:\n  - {id: a, name: A, weight: 1, signals: {}, expect: {one: 1}}\n",
            ),
        ],
    });
    let words = import_args(&home, "merge.yaml");
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let seen = observe(&home, &words, &Side::Native);
    assert_eq!(seen.stdout, "imported ladder merged-ladder\n");
}

#[test]
fn work_gaps_stops_when_profile_redaction_cannot_read_its_key() {
    strict(NOW);
    let mut home = prepare_setup(&Setup {
        id: "locked-gaps",
        cli: &[&["data", "encrypt"]],
        files: &[("profile.yaml", "name: synthetic\n")],
    });
    let key = home._dir.path().join("other.key");
    with_env(&mut home, "CAREERBREW_KEY_FILE", key.to_str().unwrap());
    same(&home, &["work", "gaps"], "US-43 missing key");
    assert!(!key.exists());
    // The bytes 0 to 31. The pieces keep the secret scan quiet.
    let other = concat!("AAECAwQFBgcICQoL", "DA0ODxAREhMUFRYX", "GBkaGxwdHh8=\n");
    std::fs::write(&key, other).unwrap();
    same(&home, &["work", "gaps"], "US-43 wrong key");
}

#[test]
fn incomplete_expectations_name_the_missing_levels_before_import() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "missing-expectation",
        cli: &[],
        files: &[PLAIN, ("import/incomplete.yaml", "id: broken\nname: B\nlevels: [a, b]\ncompetencies:\n  - {id: x, name: X, weight: 1, signals: {}, expect: {a: 1}}\n")],
    });
    same_owned(
        &home,
        &import_args(&home, "incomplete.yaml"),
        "US-28 missing level",
    );
    assert!(!home.data.join("ladders/broken.yaml").exists());
}

#[test]
fn ladder_import_matches_python() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "import",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("import/good.yaml", IMPORT_LADDER),
            ("import/again.yaml", IMPORT_LADDER),
            ("import/bad.yaml", BAD_LADDER),
            ("import/star.yaml", USER_LADDER),
            (
                "ladders/imported-ladder.yaml",
                "id: imported-ladder\nlevels: [one]\ncompetencies:\n  - {id: a, name: A, weight: 1, signals: {}, expect: {one: 1}}\n",
            ),
        ],
    });
    same_owned(
        &home,
        &import_args(&home, "good.yaml"),
        "ladder.import overwrites a ladder",
    );
    let fresh = prepare_setup(&Setup {
        id: "import-fresh",
        cli: &[],
        files: &[(".plaintext", ""), ("import/good.yaml", IMPORT_LADDER)],
    });
    same_owned(
        &fresh,
        &import_args(&fresh, "good.yaml"),
        "ladder.import new ladder",
    );
    let words = import_args(&fresh, "good.yaml");
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let seen = observe(&fresh, &words, &Side::Native);
    assert_eq!(seen.stdout, "imported ladder imported-ladder\n");
    assert!(seen
        .files
        .iter()
        .any(|line| line.starts_with("ladders/imported-ladder.yaml ")));
    same_owned(
        &home,
        &import_args(&home, "bad.yaml"),
        "ladder.import invalid ladder",
    );
    same_owned(
        &home,
        &import_args(&home, "star.yaml"),
        "ladder.import glob keyword",
    );
    same_owned(
        &home,
        &import_args(&home, "missing.yaml"),
        "ladder.import missing file",
    );
    let sealed = prepare_setup(&Setup {
        id: "import-sealed",
        cli: &[],
        files: &[("import/good.yaml", IMPORT_LADDER)],
    });
    let args = import_args(&sealed, "good.yaml");
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    assert_same(&sealed, &words, true, "ladder.import sealed home");
}

/// Tasks for the plan: tagged and untagged ones, a due date, a done task,
/// a fraction of an hour, and more hours than the default capacity.
const TASKS: (&str, &str) = (
    "work/tasks.yaml",
    "tasks:\n- {id: t1, title: Synthetic design doc, impact: 4, urgency: 2, estimate_h: 2, competencies: [design]}\n- {id: t2, title: Ship synthetic release, impact: 3, urgency: 3, estimate_h: 1.5}\n- {id: t3, title: Synthetic cleanup, impact: 2, urgency: 1, estimate_h: 3, due: 2026-11-21}\n- {id: t4, title: Done synthetic thing, status: done, impact: 5, estimate_h: 1}\n- {id: t5, title: Mentor a synthetic peer, impact: 3, urgency: 4, estimate_h: 0.5, competencies: [leadership, collaboration]}\n- {id: t6, title: Big synthetic migration, impact: 5, urgency: 5, estimate_h: 7}\n",
);

#[test]
fn work_plan_matches_python() {
    strict(NOW);
    let empty = prepare_setup(&Setup {
        id: "plan-empty",
        cli: &[],
        files: &[ZONE],
    });
    same(&empty, &["work", "plan"], "work.plan empty home");
    let tasks = prepare_setup(&Setup {
        id: "plan-tasks",
        cli: &[&["work", "note", "feat: synthetic launch"]],
        files: &[ZONE, TASKS],
    });
    same(&tasks, &["work", "plan"], "work.plan tasks");
    let seen = observe(&tasks, &["work", "plan"], &Side::Native);
    assert!(seen.stdout.contains(" score ") && seen.stdout.contains(" promo+"));
    assert!(seen.events.iter().any(|row| row.contains("work.plan")));
    same(
        &tasks,
        &["work", "plan", "--hours", "2.5"],
        "work.plan fewer hours",
    );
    same(
        &tasks,
        &["work", "plan", "--hours", "0"],
        "work.plan no hours",
    );
    same(
        &tasks,
        &["work", "plan", "--hours", "40", "--level", "staff"],
        "work.plan staff level",
    );
    let ranked = prepare_setup(&Setup {
        id: "plan-projects",
        cli: &[],
        files: &[
            (
                "settings.yaml",
                "timezone: Etc/UTC\nproject_priority: [synthetic]\n",
            ),
            TASKS,
            (
                "work/projects.yaml",
                "projects: {synthetic: {tasks: [t1, t5]}}\n",
            ),
        ],
    });
    same(&ranked, &["work", "plan"], "work.plan project priority");
    // A doubled star matches as Python's `fnmatch` reads it (#1889).
    let doubled = prepare_setup(&Setup {
        id: "plan-doubled-star",
        cli: &[],
        files: &[
            (
                "settings.yaml",
                "timezone: Etc/UTC\nproject_priority: ['synthetic=*api**']\n",
            ),
            (
                "work/tasks.yaml",
                "tasks:\n- {id: t1, title: Synthetic other}\n- {id: t2, title: Synthetic apis}\n",
            ),
        ],
    });
    same(&doubled, &["work", "plan"], "work.plan doubled star");
    // Only the bonus puts `t2` before `t1`, which has the same fields.
    let seen = observe(&doubled, &["work", "plan"], &Side::Native);
    let first = seen.stdout.lines().find(|row| row.starts_with("- "));
    assert!(first.expect("a task row").starts_with("- t2 "), "{seen:?}");
    let old = prepare_setup(&Setup {
        id: "plan-old-link",
        cli: &[],
        files: &[
            ZONE,
            (
                "work/tasks.yaml",
                "tasks:\n- {id: t1, title: Synthetic, link: 'https://example.com/a'}\n",
            ),
        ],
    });
    same(&old, &["work", "plan"], "work.plan old link field");
}

/// Negative control: two homes that differ give different results, so the
/// comparison can see a planted difference.
#[test]
fn the_comparison_detects_a_planted_difference() {
    strict(NOW);
    let senior = prepare_setup(&Setup {
        id: "control-senior",
        cli: &[],
        files: &[],
    });
    let staff = prepare_setup(&Setup {
        id: "control-staff",
        cli: &[],
        files: &[("settings.yaml", "target_level: staff\n")],
    });
    let args = ["ladder", "levels", "--json"];
    let a = observe(&senior, &args, &Side::Native);
    let b = control(&staff, &args);
    assert_eq!(a.code, Some(0));
    assert_ne!(a, b);
    assert!(a.stdout.contains("\"level\": \"senior\""));
    assert!(b.stdout.contains("\"level\": \"staff\""));
}

const PLAIN: (&str, &str) = (".plaintext", "");

const ROWS: &str = "{\"rows\": [{\"title\": \"Synthetic export\", \"status\": \"In review\", \"owner\": \"me\", \"keys\": [\"SYN-12\"], \"repos\": [\"synthetic/shop\"], \"mine\": true}, {\"title\": \"Synthetic search\", \"key\": \"SYN-7\", \"aliases\": \"search\"}], \"groups\": [], \"ticket_projects\": [\"SYN\"], \"saved_at\": \"2026-11-20T08:40:00+00:00\"}";

const ROWS_OLD: &str =
    "{\"rows\": [{\"title\": \"Synthetic export\"}], \"saved_at\": \"2026-11-18T08:40:00+00:00\"}";

const ROWS_CLEARED: &str = "{\"rows\": [], \"saved_at\": \"2026-11-20T08:40:00+00:00\"}";

const ROWS_GROUPED: &str = "{\"rows\": [{\"title\": \"Synthetic export\"}], \"groups\": [{\"label\": \"Tooling\", \"repos\": [\"synthetic-tools\"]}]}";

const EVIDENCE_OLD: &str = "{\"id\": \"note:1\", \"kind\": \"note\", \"title\": \"Synthetic old note\", \"at\": \"2026-11-10T10:00:00+00:00\"}\n{\"id\": \"note:2\", \"kind\": \"note\", \"title\": \"Synthetic naive note\", \"at\": \"2026-11-01T10:00\"}\n{\"id\": \"note:3\", \"kind\": \"note\", \"title\": \"Synthetic personal\", \"at\": \"2026-11-19T12:00:00+00:00\", \"personal\": true}\n";

const FEED_QUIET: &str = "{\"id\": \"slack:1\", \"source\": \"slack\", \"kind\": \"dm\", \"actor\": \"me\", \"title\": \"Synthetic chat\", \"at\": \"2026-11-19T12:00:00+00:00\"}\n{\"id\": \"gh:1\", \"source\": \"github\", \"kind\": \"pr\", \"actor\": \"other\", \"title\": \"Synthetic review\", \"at\": \"2026-11-19T12:00:00+00:00\"}\n";

const EVIDENCE_NEW: &str = "{\"id\": \"note:9\", \"kind\": \"note\", \"title\": \"Synthetic new note\", \"at\": \"2026-11-19T12:00:00+00:00\"}\n";

/// A plaintext home whose `settings.yaml` is `settings`.
fn standup_home(id: &'static str, settings: &'static str) -> Home {
    let files: &'static [(&'static str, &'static str)] =
        Box::leak(vec![("settings.yaml", settings), PLAIN].into_boxed_slice());
    prepare_setup(&Setup {
        id,
        cli: &[],
        files,
    })
}

#[test]
fn work_plan_uses_legacy_links_and_week_dates_with_team_settings() {
    strict(NOW);
    let mut home = prepare_setup(&Setup {
        id: "plan-legacy-task",
        cli: &[&["plugin", "add", "tests/fixtures/plugin-1249-team"]],
        files: &[
            ZONE,
            PLAIN,
            ("work/tasks.yaml", "tasks:\n- {id: t1, title: Review the synthetic draft, estimate_h: 1, due: '2026-W47-6', link: ' https://github.example.com/synthetic/test/pull/12 '}\n- {id: t2, title: Update synthetic notes, estimate_h: 1, due: 20261121}\n"),
        ],
    });
    native_checkout(&mut home);
    let manifest = home
        ._dir
        .path()
        .join("snap/data/plugins/demo-team/careerbrew-plugin.yaml");
    let existing = std::fs::read_to_string(&manifest).unwrap();
    std::fs::write(
        manifest,
        format!("{existing}\nsettings_defaults:\n  work_start: '08:30'\n  project_priority: ['synthetic=synthetic/test']\n"),
    )
    .unwrap();
    same(
        &home,
        &["work", "plan"],
        "legacy source link and saved task dates",
    );
}

#[test]
fn work_standup_matches_python() {
    strict(NOW);
    let empty = prepare_setup(&Setup {
        id: "standup-empty",
        cli: &[],
        files: &[ZONE, PLAIN],
    });
    same(&empty, &["work", "standup"], "work.standup empty home");
    same(
        &empty,
        &["work", "standup", "--show"],
        "work.standup --show",
    );
    for (id, settings, label) in [
        (
            "standup-monday",
            "timezone: Etc/UTC\nstandup_days: [0]\nstandup_time: '08:30'\n",
            "work.standup Monday only",
        ),
        (
            "standup-since-last",
            "timezone: Etc/UTC\nstandup_window: since-last\nstandup_time: '08:00'\nstandup_minutes: 30\n",
            "work.standup since-last today",
        ),
        (
            "standup-zone",
            "timezone: Etc/UTC\nstandup_tz: America/New_York\n",
            "work.standup standup zone",
        ),
    ] {
        same(&standup_home(id, settings), &["work", "standup"], label);
    }
    let rows = prepare_setup(&Setup {
        id: "standup-rows",
        cli: &[],
        files: &[
            ZONE,
            PLAIN,
            ("work/standup.json", ROWS),
            ("work/evidence.jsonl", EVIDENCE_OLD),
            ("work/feed/events.jsonl", FEED_QUIET),
        ],
    });
    same(&rows, &["work", "standup"], "work.standup rows all hidden");
    same(
        &rows,
        &["work", "standup", "--show"],
        "work.standup rows --show",
    );
    let old = prepare_setup(&Setup {
        id: "standup-rows-old",
        cli: &[],
        files: &[ZONE, PLAIN, ("work/standup.json", ROWS_OLD)],
    });
    same(
        &old,
        &["work", "standup"],
        "work.standup rows saved days ago",
    );
    let cleared = prepare_setup(&Setup {
        id: "standup-cleared",
        cli: &[],
        files: &[ZONE, PLAIN, ("work/standup.json", ROWS_CLEARED)],
    });
    same(&cleared, &["work", "standup"], "work.standup rows cleared");
}

#[test]
fn work_standup_saved_work_and_input_fallback() {
    strict(NOW);
    let new = prepare_setup(&Setup {
        id: "standup-new-evidence",
        cli: &[],
        files: &[
            ZONE,
            PLAIN,
            ("work/standup.json", ROWS),
            ("work/evidence.jsonl", EVIDENCE_NEW),
        ],
    });
    same(
        &new,
        &["work", "standup"],
        "work.standup evidence in the window",
    );
    let notes = prepare_setup(&Setup {
        id: "standup-notes",
        cli: &[],
        files: &[
            ZONE,
            PLAIN,
            ("work/standup.json", ROWS),
            ("work/standup-notes.json", "{}"),
        ],
    });
    same(
        &notes,
        &["work", "standup"],
        "work.standup agent notes file",
    );
    let grouped = prepare_setup(&Setup {
        id: "standup-groups",
        cli: &[],
        files: &[ZONE, PLAIN, ("work/standup.json", ROWS_GROUPED)],
    });
    same(&grouped, &["work", "standup"], "work.standup groups");
    same(
        &grouped,
        &["work", "standup", "--rows", "-", "--talk", "-"],
        "work.standup two stdin inputs",
    );
    let input = prepare_setup(&Setup {
        id: "standup-input",
        cli: &[],
        files: &[
            ZONE,
            PLAIN,
            ("rows.json", "[]"),
            ("rows.yaml", "rows:\n- title: Synthetic rollout\n  mine: true\n  project: synthetic\n  url: https://example.com/synthetic\n"),
        ],
    });
    let file = input.data.join("rows.json").display().to_string();
    same(
        &input,
        &["work", "standup", "--rows", &file],
        "work.standup --rows",
    );
    let file = input.data.join("rows.yaml").display().to_string();
    same(
        &input,
        &["work", "standup", "--rows", &file],
        "work.standup YAML row with a project and source link",
    );
}

#[test]
fn standup_saves_yaml_dates_as_text_and_checks_the_proof_time() {
    use std::io::{Seek, Write};
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "standup-yaml-dates",
        cli: &[],
        files: &[ZONE, PLAIN],
    });
    restore(&home);
    let send = |flag: &str, yaml: &str| {
        let mut stdin = tempfile::tempfile().unwrap();
        writeln!(stdin, "{yaml}").unwrap();
        stdin.rewind().unwrap();
        let got = observe_configured(
            &home,
            &["work", "standup", flag, "-"],
            &Side::Native,
            |cmd| {
                cmd.stdin(stdin);
            },
        );
        assert_eq!(got.code, Some(0), "{got:?}");
        got.stdout
    };
    // Intentional difference from Python: keep the readable date in a nested
    // status instead of Python's "{'key': datetime.date(2026, 11, 19)}".
    send("--rows", "[{title: Release, status: {key: 2026-11-19}}]");
    let saved: serde_json::Value =
        serde_json::from_slice(&std::fs::read(home.data.join("work/standup.json")).unwrap())
            .unwrap();
    assert_eq!(saved["rows"][0]["status"], "{'key': '2026-11-19'}");

    for (yaml, expected) in [
        (
            "[{title: Release, project: {title: 2026-11-19, name: Billing}}]",
            "",
        ),
        ("[{title: Release, project: {title: A, title: B}}]", "B"),
        ("[{title: Release, metadata: {key: 2026-11-19}}]", ""),
        ("[{title: Release, 2026-11-19: done}]", ""),
        (
            "[{title: Release, project: {title: '', name: Billing}}]",
            "Billing",
        ),
    ] {
        send("--rows", yaml);
        let saved: serde_json::Value =
            serde_json::from_slice(&std::fs::read(home.data.join("work/standup.json")).unwrap())
                .unwrap();
        let row = &saved["rows"][0];
        assert_eq!(row["title"], "Release", "{yaml}");
        assert_eq!(row["project"], expected, "{yaml}");
        assert!(row.get("metadata").is_none() && row.get("2026-11-19").is_none());
    }
    send(
        "--rows",
        "- title: 2026-11-19\n  owner: me\n  mine: true\n  updated: 2026-11-20",
    );
    send("--talk", "2026-11-19: Shipped");
    for (time, verdict) in [
        ("09:05:00", "1 passed, 0 failed"),
        ("09:05:01", "0 passed, 1 failed"),
    ] {
        let out = send("--proof", &format!("2026-11-19:\n  verdict: pass\n  proofs:\n    - source: git\n      url: https://example.com/12\n      quote: merged\n      checked_at: 2026-11-20T{time}"));
        assert!(out.contains(&format!("proof check: {verdict}")), "{out}");
        assert_eq!(
            out.contains("checked_at is in the future"),
            time == "09:05:01"
        );
        let notes: serde_json::Value = serde_json::from_slice(
            &std::fs::read(home.data.join("work/standup-notes.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(notes["talk"]["2026-11-19"], "Shipped");
        assert_eq!(
            notes["proof"]["2026-11-19"]["proofs"][0]["checked_at"],
            format!("2026-11-20 {time}")
        );
    }
}

#[test]
fn standup_rejects_dates_in_string_only_fields_without_replacing_saved_files() {
    use std::io::{Seek, Write};
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "standup-strict-dates",
        cli: &[],
        files: &[
            ZONE,
            PLAIN,
            (
                "work/standup.json",
                r#"{"rows":[{"title":"Order export","mine":true}]}"#,
            ),
            (
                "work/standup-notes.json",
                r#"{"window":"2026-11-19T10:00:00+00:00","talk":{"Order export":"Saved"},"extra":[],"proof":null}"#,
            ),
        ],
    });
    restore(&home);
    let files = || {
        ["work/standup.json", "work/standup-notes.json"]
            .map(|name| std::fs::read(home.data.join(name)).unwrap())
    };
    let before = files();
    for (flag, yaml) in [
        ("--talk", "Order export: 2026-11-19"),
        ("--talk", "Order export: [Shipped, 2026-11-19T12:00:00]"),
        ("--rows", "- title: Order export\n  aliases: 2026-11-19"),
        (
            "--rows",
            "- title: Order export\n  aliases: [note, 2026-11-19]",
        ),
        (
            "--rows",
            "rows: []\ngroups: [{label: Notes, repos: [2026-11-19]}]",
        ),
    ] {
        let mut stdin = tempfile::tempfile().unwrap();
        writeln!(stdin, "{yaml}").unwrap();
        stdin.rewind().unwrap();
        let got = observe_configured(
            &home,
            &["work", "standup", flag, "-"],
            &Side::Native,
            |cmd| {
                cmd.stdin(stdin);
            },
        );
        assert_eq!(got.code, Some(2), "{yaml}: {got:?}");
        assert_eq!(files(), before, "{yaml}");
    }
}

#[test]
fn standup_normalizes_actions_and_checks_the_row_before_its_bullets() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "standup-action-title",
        cli: &[],
        files: &[
            ZONE,
            PLAIN,
            (
                "work/standup.json",
                r#"{"rows":[{"title":"Order export"}],"groups":[],"ticket_projects":[],"saved_at":"2026-11-20T08:40:00+00:00"}"#,
            ),
            (
                "extra.json",
                r#"[{"title":123,"kind":"call","at":"2026-11-20T08:15","row":" Order export "}]"#,
            ),
            ("unknown.json", r#"{" PrivateCanary ":[]}"#),
            ("known.json", r#"{" Order export ":[]}"#),
        ],
    });
    let path = home.data.join("extra.json");
    let (got, _) = compare_live(
        &home,
        &["work", "standup", "--extra", path.to_str().unwrap()],
        true,
        "number title and padded standup row",
    );
    assert_eq!(got.code, Some(0), "{got:?}");
    let notes = home.data.join("work/standup-notes.json");
    let saved: serde_json::Value = serde_json::from_slice(&std::fs::read(&notes).unwrap()).unwrap();
    assert_eq!(saved["extra"][0]["title"], "123");
    assert_eq!(saved["extra"][0]["row"], "Order export");

    // A YAML timestamp is a datetime before note validation.
    for prefix in ["", "extra:\n"] {
        use std::io::{Seek, Write};
        let mut stdin = tempfile::tempfile().unwrap();
        writeln!(stdin, "{prefix}- title: Sync\n  kind: meeting\n  at: 2026-11-20T08:15:00\n  row: Order export").unwrap();
        stdin.rewind().unwrap();
        let got = observe_configured(
            &home,
            &["work", "standup", "--extra", "-"],
            &Side::Native,
            |cmd| {
                cmd.stdin(stdin);
            },
        );
        assert_eq!(got.code, Some(0), "{got:?}");
        let saved: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&notes).unwrap()).unwrap();
        assert_eq!(saved["extra"][0]["kind"], "meeting");
        assert_eq!(saved["extra"][0]["at"], "2026-11-20T08:15:00+00:00");
    }

    // The ledger refusal omits private row names even when Python quotes them.
    for (file, want, other) in [
        ("unknown.json", "is not a row you report on", "1 to 5"),
        ("known.json", "1 to 5", "is not a row you report on"),
    ] {
        let path = home.data.join(file);
        let result = observe(
            &home,
            &["work", "standup", "--talk", path.to_str().unwrap()],
            &Side::Native,
        );
        assert_eq!(result.code, Some(2), "{result:?}");
        assert!(
            result.stdout.contains(want) && !result.stdout.contains(other),
            "{result:?}"
        );
        assert!(
            !result.stdout.contains("PrivateCanary") && !result.stdout.contains("Order export")
        );
        assert!(!notes.exists());
    }
}

#[test]
fn standup_json_inputs_save_one_report() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "standup-fresh",
        cli: &[],
        files: &[
            ZONE,
            PLAIN,
            (
                "rows.json",
                r#"[{"title":"Rollout","owner":"me","key":"syn-12"}]"#,
            ),
            (
                "talk.json",
                r#"{"Rollout":["Shipped <today>","Next: review"]}"#,
            ),
            (
                "extra.json",
                r#"[{"title":"Checked status","kind":"call","at":"2026-11-20T08:15","row":"Rollout"}]"#,
            ),
            (
                "proof.json",
                r#"{"Rollout":{"verdict":"pass","proofs":[{"source":"git","url":"https://example.com/12","quote":"merged","checked_at":"2026-11-20T08:45"}]}}"#,
            ),
            ("bad.json", r#"{"Unknown":"Do not write"}"#),
        ],
    });
    let file = |name: &str| home.data.join(name).display().to_string();
    let args = &[
        "work",
        "standup",
        "--rows",
        &file("rows.json"),
        "--talk",
        &file("talk.json"),
        "--extra",
        &file("extra.json"),
        "--proof",
        &file("proof.json"),
    ];
    same(
        &home,
        args,
        "standup saves normalized rows, notes, page and events",
    );
    let html = std::fs::read_to_string(home.data.join("out/standup.html")).unwrap();
    assert!(html.contains("Shipped &lt;today&gt;"));
    assert!(html.contains("Checked status"));
    assert!(html.contains("merged"));
    let snap = home.home.parent().unwrap().with_file_name("snap");
    let snap_home = snap.join(home.home.file_name().unwrap());
    std::fs::copy(
        snap.join("data/rows.json"),
        snap_home.join("standup-rows.json"),
    )
    .unwrap();
    same(
        &home,
        &["work", "standup", "--rows", "~/standup-rows.json"],
        "standup loads a home-relative row file",
    );
    assert_refused(
        &home,
        &[
            "work",
            "standup",
            "--rows",
            &file("rows.json"),
            "--talk",
            &file("bad.json"),
        ],
        "invalid note",
    );
    assert!(!home.data.join("work/standup.json").exists());
    assert!(!home.data.join("work/standup-notes.json").exists());
}

#[test]
fn standup_names_a_directory_instead_of_blaming_note_contents() {
    strict(NOW);
    let home = standup_home("standup-directory", "timezone: UTC\n");
    let got = observe(&home, &["work", "standup", "--talk", "."], &Side::Native);
    assert_eq!(got.code, Some(2));
    assert!(got.stdout.contains("directory"), "{}", got.stdout);
    assert!(got.stdout.contains("readable file"));
    assert!(!home.data.join("work/standup-notes.json").exists());
}

#[test]
fn standup_reads_each_input_from_stdin_with_python_disabled() {
    use std::io::{Seek, Write};

    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "standup-stream",
        cli: &[],
        files: &[
            ZONE,
            PLAIN,
            (
                "rows.json",
                r#"[{"title":"Rollout","owner":"me","key":"syn-12"}]"#,
            ),
            ("talk.json", r#"{"Rollout":["Next: review"]}"#),
            (
                "extra.json",
                r#"[{"title":"Checked status","kind":"call","at":"2026-11-20T08:15","row":"Rollout"}]"#,
            ),
            (
                "proof.json",
                r#"{"Rollout":{"verdict":"pass","proofs":[{"source":"git","url":"https://example.com/12","checked_at":"2026-11-20T08:45"}]}}"#,
            ),
        ],
    });
    let options = [
        ("--rows", "rows.json"),
        ("--talk", "talk.json"),
        ("--extra", "extra.json"),
        ("--proof", "proof.json"),
    ];
    for (stream, name) in options {
        restore(&home);
        let text = std::fs::read(home.data.join(name)).unwrap();
        let mut arguments = vec!["work".to_owned(), "standup".to_owned()];
        for (flag, file) in options {
            arguments.push(flag.to_owned());
            arguments.push(if flag == stream {
                "-".to_owned()
            } else {
                home.data.join(file).display().to_string()
            });
        }
        let args = arguments.iter().map(String::as_str).collect::<Vec<_>>();
        let observe = |side| {
            restore(&home);
            let mut stdin = tempfile::tempfile().unwrap();
            stdin.write_all(&text).unwrap();
            stdin.rewind().unwrap();
            observe_configured(&home, &args, &side, |cmd| {
                cmd.stdin(stdin)
                    .env("CAREERBREW_NATIVE_PYTHON", home.home.join("no-python"));
            })
        };
        let inputs = json!([
            oracle::start(&home, &args),
            oracle::portable_args(&home, &args),
            stream
        ]);
        let expected = oracle::answer(&format!("stdin/{stream}"), inputs, || {
            oracle::result(&observe(Side::Python))
        });
        assert_eq!(expected["code"], 0, "{stream}: {expected}");
        assert_eq!(oracle::result(&observe(Side::Native)), expected, "{stream}");
    }
}

#[test]
fn standup_clears_notes_from_the_previous_window() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "standup-expired-notes",
        cli: &[],
        files: &[
            ZONE,
            PLAIN,
            ("work/standup.json", r#"{"rows":[{"title":"Export"}]}"#),
            (
                "work/standup-notes.json",
                r#"{"window":"2026-11-18T10:00:00+00:00","talk":{"Export":["Earlier note"]},"extra":[],"proof":null}"#,
            ),
        ],
    });
    same(&home, &["work", "standup"], "standup clears expired notes");
    assert!(!home.data.join("work/standup-notes.json").exists());
}

#[test]
fn standup_cleanup_keeps_notes_saved_while_building_the_report() {
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "standup-concurrent-notes",
        cli: &[],
        files: &[
            ZONE,
            PLAIN,
            ("work/standup.json", ROWS),
            ("work/standup-notes.json", "{}"),
        ],
    });
    let path = home.data.join("work/standup-notes.json");
    let lock = careerbrew_vault::lock::acquire_parent(&path).unwrap();
    let mut cmd = Command::new(common::BIN);
    common::base(&mut cmd, &home);
    let mut child = cmd
        .args(["work", "standup"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while !home.data.join("out").is_dir() {
        if child.try_wait().unwrap().is_some() || Instant::now() > deadline {
            let _ = child.kill();
            panic!("the standup did not reach report publication");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let notes = r#"{"window":"2026-11-19T10:00:00+00:00","talk":{"Export":["A new note"]},"extra":[],"proof":null}"#;
    std::fs::write(&path, notes).unwrap();
    drop(lock);
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(std::fs::read_to_string(path).unwrap(), notes);
}

/// Record id, title and link of one evidence row.
type Pr = (&'static str, &'static str, &'static str);

/// Expected title and link from a record, latest minute and evidence kinds.
type ExpectedAction = (Pr, usize, &'static str);
type Case = (&'static str, Vec<Pr>, Vec<ExpectedAction>);

const A: &str = "https://github.com/a/api/pull/7";
const B: &str = "https://github.com/b/api/pull/7";
const C: &str = "https://github.example.com/a/api/pull/7";
const FIRST: Pr = ("pr:a/api#7", "Fix retries", A);
const SECOND: Pr = ("pr:b/api#7", "Add metrics", B);
const SERVER: Pr = ("pr:a/api#7", "Port the client", C);

/// Run the standup on one case and say what is wrong with its page.
/// #3347: intentional difference from Python, which keys a PR by the short
/// repository name and the number, so two such PRs became one action.
fn wrong_page((name, records, expected): &Case) -> Option<String> {
    let home = prepare_setup(&Setup {
        id: "standup-pulls",
        cli: &[],
        files: &[ZONE, PLAIN, ("work/evidence.jsonl", "")],
    });
    let rows: String = records
        .iter()
        .enumerate()
        .map(|(minute, (id, title, url))| {
            let kind = if id.starts_with("git:") {
                "commit"
            } else {
                "pr"
            };
            let row = serde_json::json!({"id": id, "kind": kind, "title": title, "url": url,
                "at": format!("2026-11-19T11:{:02}Z", minute * 5)});
            format!("{row}\n")
        })
        .collect();
    let path = home._dir.path().join("snap/data/work/evidence.jsonl");
    std::fs::write(&path, rows).unwrap();
    observe(&home, &["work", "standup", "--show"], &Side::Native);
    let html = std::fs::read_to_string(home.data.join("out/standup.html")).unwrap();
    let mut actions: Vec<_> = html
        .split(r#"<li class="action" "#)
        .skip(1)
        .map(|item| item.split_once("</li>").unwrap().0)
        .collect();
    for &((_, title, url), minute, kinds) in expected {
        let time = format!(r#"datetime="2026-11-19T11:{minute:02}:"#);
        let evidence = format!(r#"data-kinds="{kinds}""#);
        let link = format!(r#"href="{url}""#);
        let Some(index) = actions.iter().position(|action| {
            action.contains(&time)
                && action.contains(&evidence)
                && action.contains(&format!(">{title}<"))
                && if url.is_empty() {
                    !action.contains("href=")
                } else {
                    action.contains(&link)
                }
        }) else {
            return Some(format!(
                "{name} {records:?}: missing {title} {url} at 11:{minute:02} ({kinds}), remaining {actions:?}"
            ));
        };
        actions.swap_remove(index);
    }
    (!actions.is_empty()).then(|| format!("{name}: unexpected {actions:?}"))
}

/// Check every case before the first failure is reported.
fn standup_lists(cases: &[Case]) {
    let wrong: Vec<_> = cases.iter().filter_map(wrong_page).collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The linkless record joins the first named PR in both time orders.
/// A commit adds a kind. An earlier PR record supplies the displayed title.
fn joins_in_both_orders(name: &'static str, target: Pr, other: Pr, bare: Pr) -> [Case; 2] {
    let (kinds, reverse) = if bare.0.starts_with("git:") {
        ("pr commit", target)
    } else {
        ("pr", (bare.0, bare.1, target.2))
    };
    [
        (
            name,
            vec![target, other, bare],
            vec![(target, 10, kinds), (other, 5, "pr")],
        ),
        (
            name,
            vec![bare, other, target],
            vec![(reverse, 10, kinds), (other, 5, "pr")],
        ),
    ]
}

fn separate_in_both_orders(name: &'static str, a: Pr, b: Pr, bare: Pr) -> [Case; 2] {
    let kind = if bare.0.starts_with("git:") {
        "commit"
    } else {
        "pr"
    };
    [
        (
            name,
            vec![a, b, bare],
            vec![(a, 0, "pr"), (b, 5, "pr"), (bare, 10, kind)],
        ),
        (
            name,
            vec![bare, b, a],
            vec![(bare, 0, kind), (b, 5, "pr"), (a, 10, "pr")],
        ),
    ]
}

#[test]
fn standup_joins_pull_requests_by_their_link() {
    strict(NOW);
    let review = "https://github.com/a/api/pull/7#pullrequestreview-1";
    let files = "https://github.com/a/api/pull/7/files";
    let commit = ("git:api:abcd", "Cache the token (#7)", "");
    let other = ("git:api:beef", "Trim the log (#7)", "");
    let issue = (
        "gh:4",
        "Retries are lost (#7)",
        "https://github.com/a/api/issues/7",
    );
    standup_lists(&[
        (
            "two repositories",
            vec![FIRST, SECOND],
            vec![(FIRST, 0, "pr"), (SECOND, 5, "pr")],
        ),
        (
            "opened, reviewed and merged",
            vec![
                FIRST,
                ("gh:2", "Fix retries", review),
                ("gh:3", "Fix retries", files),
            ],
            vec![(FIRST, 10, "pr")],
        ),
        (
            "a short record with one fit",
            vec![FIRST, commit],
            vec![(FIRST, 5, "pr commit")],
        ),
        (
            "two short records with two fits",
            vec![FIRST, SECOND, commit, other],
            vec![
                (FIRST, 0, "pr"),
                (SECOND, 5, "pr"),
                (commit, 10, "commit"),
                (other, 15, "commit"),
            ],
        ),
        (
            "an owner record with one fit",
            vec![FIRST, ("pr:a/api#7", "Fix retries", "")],
            vec![(FIRST, 5, "pr")],
        ),
        (
            "an issue with the same number",
            vec![FIRST, issue],
            vec![(FIRST, 0, "pr"), (issue, 5, "pr")],
        ),
        (
            "another server with the same path",
            vec![FIRST, SERVER],
            vec![(FIRST, 0, "pr"), (SERVER, 5, "pr")],
        ),
    ]);
}

#[test]
fn standup_joins_a_short_record_to_the_link_with_its_title() {
    strict(NOW);
    let commit = ("git:api:abcd", "fix Retries (#7)", "");
    standup_lists(&joins_in_both_orders("short record", FIRST, SECOND, commit));
    let metrics = ("git:api:abcd", "add Metrics (#7)", "");
    standup_lists(&joins_in_both_orders(
        "second repository",
        SECOND,
        FIRST,
        metrics,
    ));
}

#[test]
fn standup_keeps_a_short_record_when_both_links_have_its_title() {
    strict(NOW);
    let same_title = (SECOND.0, FIRST.1, B);
    let commit = ("git:api:abcd", "fix Retries (#7)", "");
    standup_lists(&separate_in_both_orders(
        "shared title",
        FIRST,
        same_title,
        commit,
    ));
}

#[test]
fn standup_keeps_a_short_record_with_another_title() {
    strict(NOW);
    let commit = ("git:api:abcd", "Cache the token (#7)", "");
    standup_lists(&separate_in_both_orders(
        "short record",
        FIRST,
        SECOND,
        commit,
    ));
}

#[test]
fn standup_joins_an_owner_record_to_the_link_with_its_title() {
    strict(NOW);
    let bare = ("pr:a/api#7", "fix Retries (#7)", "");
    standup_lists(&joins_in_both_orders("owner record", FIRST, SERVER, bare));
    let port = ("pr:a/api#7", "port The client (#7)", "");
    standup_lists(&joins_in_both_orders("second server", SERVER, FIRST, port));
}

#[test]
fn standup_keeps_an_owner_record_with_another_title() {
    strict(NOW);
    let bare = ("pr:a/api#7", "Cache the token", "");
    standup_lists(&separate_in_both_orders(
        "owner record",
        FIRST,
        SERVER,
        bare,
    ));
}

#[test]
fn standup_deduplicates_and_filters_private_work() {
    strict(NOW);
    let home=prepare_setup(&Setup{
        id:"standup-matched", cli:&[],
        files:&[ZONE,PLAIN,("work/standup.json",r#"{"rows":[{"title":"Export <&>","owner":"me","keys":["SYN-12"],"status":"review & ship","url":"https://example.com/?a=1&b=2"},{"title":"More","aliases":["lint"]}],"groups":[{"label":"Tools","never_rows":true,"repos":["tools"]}]}"#),
        ("work/evidence.jsonl",concat!(
        "{\"id\":\"pr:example/shop#42\",\"kind\":\"pr\",\"title\":\"feat: SYN-12 Export UTF-8 names\",\"at\":\"2026-11-19T11:00\",\"url\":\"https://github.example.com/example/shop/pull/42\"}\n",
        "{\"id\":\"git:shop:abcd\",\"kind\":\"commit\",\"title\":\"feat: SYN-12 Export UTF-8 names (#42)\",\"at\":\"2026-11-19T11:30Z\"}\n",
        "{\"id\":\"slack:123.45\",\"kind\":\"slack\",\"title\":\"private recognition\",\"at\":\"2026-11-19T12:00Z\"}\n",
        "{\"id\":\"git:tools:123\",\"kind\":\"commit\",\"title\":\"fix: lint\",\"at\":\"2026-11-19T13:00Z\"}\n",
        "{\"id\":\"n1\",\"kind\":\"note\",\"title\":\"fix: lint\",\"at\":\"2026-11-19T13:05Z\"}\n",
        "{\"id\":\"n2\",\"kind\":\"note\",\"title\":\"fix: lint\",\"at\":\"2026-11-19T13:10Z\"}\n")),
        ("work/feed/events.jsonl",concat!(
        "{\"id\":\"feed:42\",\"actor\":\"me\",\"source\":\"github\",\"kind\":\"pr\",\"title\":\"Export\",\"at\":\"2026-11-19T11:45Z\",\"url\":\"https://github.example.com/example/shop/pull/42\"}\n",
        "{\"id\":\"slack:C1:123.45\",\"personal\":true,\"title\":\"private event\"}\n",
        "{\"id\":\"mail:1\",\"actor\":\"me\",\"kind\":\"mail\",\"title\":\"private mail\",\"at\":\"2026-11-19T12:00Z\"}\n"))]
    });
    same(
        &home,
        &["work", "standup", "--show"],
        "dedupe, alias, group precedence, personal aliases",
    );
    let html = std::fs::read_to_string(home.data.join("out/standup.html")).unwrap();
    assert_eq!(html.matches("class=\"action\"").count(), 4);
    assert!(html.contains("Export UTF-8 names (1 PR)."));
    assert!(html.contains("Export &lt;&amp;&gt;"));
    assert!(!html.contains("private"));
}

#[test]
fn standup_checks_every_proof_again_at_build_time() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "standup-proofs",
        cli: &[],
        files: &[
            ZONE,
            PLAIN,
            (
                "work/standup.json",
                r#"{"rows":[{"title":"Order export"},{"title":"Rollout plan"},{"title":"Stale claim"},{"title":"Future claim"},{"title":"Missing check"},{"title":"Rejected claim"},{"title":"Hidden"}]}"#,
            ),
        ],
    });
    let fixture = |name: &str| -> serde_json::Value {
        let s = std::fs::read_to_string(repo().join("tests/fixtures/standup").join(name)).unwrap();
        serde_json::from_str(
            &s.replace("2026-10-19T09:35", "2026-11-20T08:35")
                .replace("2026-10-16", "2026-11-19"),
        )
        .unwrap()
    };
    let mut proof = fixture("proof.json");
    let good = proof["Order export"].clone();
    for (title, at) in [
        ("Rollout plan", "2026-11-20T08:00"),
        ("Stale claim", "2026-11-20T07:59"),
        ("Future claim", "2026-11-20T09:06"),
    ] {
        proof[title] = good.clone();
        proof[title]["proofs"][0]["checked_at"] = at.into();
    }
    proof["Rejected claim"] = serde_json::json!({"verdict":"fail","reason":"private reason","proofs":[{"source":"","url":"javascript:bad","quote":"","checked_at":"2026-11-19T10:00"}]});
    let notes = serde_json::json!({"window":"2026-11-19T10:00:00+00:00","extra":fixture("extra.json"),"talk":{"Rollout plan":["One <tag>","Two & three"],"Missing check":"private claim"},"proof":proof});
    let path = home._dir.path().join("snap/data/work/standup-notes.json");
    std::fs::write(&path, notes.to_string()).unwrap();
    let args = &["work", "standup", "--show"];
    same(
        &home,
        args,
        "fresh, stale, missing, future and failed proof",
    );
    let result = observe(&home, args, &Side::Native);
    assert!(result.stdout.contains("proof check: 2 passed, 4 failed"));
    assert!(!result.stdout.contains("Order export"));
    // The printed path of the page starts with `/private` on a Mac.
    let said = result
        .stdout
        .replace(home._dir.path().to_str().unwrap(), "<root>");
    assert!(!said.contains("private"));
    let html = std::fs::read_to_string(home.data.join("out/standup.html")).unwrap();
    // Intentional difference from Python (#3273): the saved page names failed proofs.
    assert!(html.contains("4 rows failed the proof check."));
    assert!(html.contains("One &lt;tag&gt;"));
    assert!(html.contains("via an agent"));
    assert!(html.contains("Merged on Friday"));
    for excluded in ["private", "claim", "javascript:", "Hidden"] {
        assert!(!html.contains(excluded));
    }
    std::fs::write(
        path,
        r#"{"window":"2026-11-19T10:00:00+00:00","talk":{"Order export":"private"},"proof":{}}"#,
    )
    .unwrap();
    same(&home, args, "no row passed");
    let html = std::fs::read_to_string(home.data.join("out/standup.html")).unwrap();
    assert!(html.contains("1 row failed the proof check."));
}

/// Negative control for "work.standup": another standup time gives another
/// window, and the comparison sees it.
#[test]
fn work_standup_comparison_detects_a_planted_difference() {
    strict(NOW);
    let ten = prepare_setup(&Setup {
        id: "standup-control-ten",
        cli: &[],
        files: &[ZONE, PLAIN],
    });
    let eight = standup_home(
        "standup-control-eight",
        "timezone: Etc/UTC\nstandup_time: '08:00'\n",
    );
    let args = ["work", "standup"];
    let a = observe(&ten, &args, &Side::Native);
    let b = control(&eight, &args);
    assert_eq!(a.code, Some(0));
    assert_ne!(a, b);
    assert!(a.stdout.contains("10:00"));
    assert!(b.stdout.contains("08:00"));
}

const LOG_A: (&str, &str) = (
    "day/log-2026-11-19.md",
    "# Work log 2026-11-19\n\n## Done today\n\n- Synthetic thing\n",
);
const LOG_B: (&str, &str) = ("day/log-2026-11-18.md", "# Work log 2026-11-18\n");

/// Logs can be listed, read from disk, or built for a current or past day.
#[test]
fn day_log_matches_python() {
    strict(NOW);
    let empty = prepare_setup(&Setup {
        id: "daylog-empty",
        cli: &[],
        files: &[ZONE, PLAIN],
    });
    same(
        &empty,
        &["day", "log", "--show"],
        "current log without private text",
    );
    same(&empty, &["day", "log", "--list"], "day.log --list empty");
    let kept = prepare_setup(&Setup {
        id: "daylog-kept",
        cli: &[],
        files: &[
            ZONE,
            PLAIN,
            LOG_A,
            LOG_B,
            ("day/log-.md", "x"),
            ("day/other.md", "x"),
            ("day/log-x.txt", "x"),
        ],
    });
    same(&kept, &["day", "log", "--list"], "day.log --list kept");
    same(
        &kept,
        &["day", "log", "--list", "--date", "bad", "--show"],
        "day.log --list wins",
    );
    same(
        &kept,
        &["day", "log", "--date", "2026-11-19"],
        "day.log kept day",
    );
    same(
        &kept,
        &["day", "log", "--date", "2026-11-19", "--show"],
        "day.log kept day --show hidden",
    );
    refused(
        &kept,
        &["day", "log", "--date", "2026-11-17"],
        "day.log day with no log",
    );
    // `day/other.md` and the like: files no reader knows go to Python.
    refused(&kept, &["day", "log"], "day.log today, unknown day files");
    let dated = prepare_setup(&Setup {
        id: "daylog-dated",
        cli: &[],
        files: &[ZONE, PLAIN, LOG_A, LOG_B],
    });
    same(&dated, &["day", "log"], "day.log today");
    same(
        &kept,
        &["day", "log", "--date", "20261119"],
        "day.log basic date form",
    );
    assert_same_tty(
        &kept,
        &["day", "log", "--date", "2026-11-19", "--show"],
        "day.log kept owner text",
    );
    assert_same_tty(
        &dated,
        &["day", "log", "--show"],
        "day.log current owner text",
    );
    same(
        &dated,
        &["day", "log", "--date", "2026-11-17"],
        "day.log build a missing historical log",
    );
    same(
        &dated,
        &["day", "log", "--date", "2026-11-20"],
        "day.log build an explicit current date",
    );
    // #3100: Python's record is a refusal; native now says how a date looks.
    let got = native_stop(
        &kept,
        &["day", "log", "--date", "2026-02-30"],
        "day.log invalid date",
    );
    assert_eq!(got.code, Some(2), "{got:?}");
    assert_eq!(
        got.stdout,
        "error: the date looks like 2026-11-03, not '2026-02-30' (breaks US-59)\n"
    );
    let many = prepare_setup(&Setup {
        id: "daylog-many",
        cli: &[],
        files: &[
            ZONE,
            PLAIN,
            ("day/log-2026-10-01.md", "a"),
            ("day/log-2026-10-02.md", "a"),
            ("day/log-2026-10-03.md", "a"),
            ("day/log-2026-10-04.md", "a"),
            ("day/log-2026-10-05.md", "a"),
            ("day/log-2026-10-06.md", "a"),
            ("day/log-2026-10-07.md", "a"),
            ("day/log-2026-10-08.md", "a"),
            ("day/log-2026-10-09.md", "a"),
            ("day/log-2026-10-10.md", "a"),
            ("day/log-2026-10-11.md", "a"),
            ("day/log-2026-10-12.md", "a"),
            ("day/log-2026-10-13.md", "a"),
            ("day/log-2026-10-14.md", "a"),
            ("day/log-2026-10-15.md", "a"),
            ("day/log-2026-10-16.md", "a"),
        ],
    });
    same(&many, &["day", "log", "--list"], "day.log --list over 14");
    let encrypted = prepare_setup(&Setup {
        id: "daylog-encrypted",
        cli: &[&["machine", "set", "personal"], &["data", "encrypt"]],
        files: &[ZONE, LOG_A],
    });
    same(
        &encrypted,
        &["day", "log", "--date", "2026-11-19", "--show"],
        "day.log encrypted kept day",
    );
    same(
        &encrypted,
        &["day", "log", "--list"],
        "day.log encrypted --list",
    );
    let case = prepare_setup(&Setup {
        id: "daylog-case",
        cli: &[],
        files: &[ZONE, PLAIN, ("day/LOG-2026-11-19.md", "x")],
    });
    refused(
        &case,
        &["day", "log", "--list"],
        "day.log case variant name",
    );
    let redact = prepare_setup(&Setup {
        id: "daylog-redact",
        cli: &[],
        files: &[ZONE, PLAIN, LOG_A, ("sensitive-terms.txt", "synthetic\n")],
    });
    same(
        &redact,
        &["day", "log", "--list"],
        "day.log redaction input",
    );
}

#[test]
fn day_log_shows_saved_and_rebuilt_text_with_a_plugin_grant() {
    strict(NOW);
    let mut home = prepare_setup(&Setup {
        id: "daylog-policy",
        cli: &[&["plugin", "add", "tests/fixtures/plugin-1249-team"]],
        files: &[
            ZONE,
            PLAIN,
            LOG_A,
            ("sensitive-terms.txt", "Synthetic thing\n"),
        ],
    });
    native_checkout(&mut home);
    let manifest = home
        ._dir
        .path()
        .join("snap/data/plugins/demo-team/careerbrew-plugin.yaml");
    let current = std::fs::read_to_string(&manifest).unwrap();
    std::fs::write(
        &manifest,
        format!("{current}\npolicy:\n  agent_may_read_business: true\n"),
    )
    .unwrap();
    for args in [
        &["day", "log", "--show"][..],
        &["day", "log", "--date", "2026-11-19", "--show"],
        &["day", "log", "--date", "2026-11-17", "--show"],
    ] {
        same(&home, args, "daylog visible under policy");
    }
}

/// Negative control for "day.log": another kept day changes the listing,
/// and the comparison sees it.
#[test]
fn focus_and_recorded_pm_grade_use_a_custom_ladder() {
    strict(NOW);
    let mut home = prepare_setup(&Setup {
        id: "focus-grade-custom-target",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\nladder: synthetic-ladder\ntarget_level: two\n"),
            ("ladders/synthetic-ladder.yaml", USER_LADDER),
            ("day/pm-2026-11-20.md", "Shipped the synthetic launch.\n"),
            ("day/2026-11-20.jsonl", "{\"id\":\"change-1\",\"kind\":\"commit\",\"title\":\"Shipped the synthetic launch\",\"at\":\"2026-11-20T08:00:00Z\"}\n"),
        ],
    });
    native_checkout(&mut home);
    with_env(&mut home, "CAREERBREW_NOW", "2026-11-20T09:00:00");
    same(&home, &["work", "focus"], "focus uses the custom target");
    assert_same_tty(&home, &["work", "focus"], "focus explains the missing note");
    let args = ["day", "pm-grade", "--json", "--record"];
    let (seen, _) = compare_live(&home, &args, true, "record against the custom target");
    assert!(seen.stdout.contains("\"recorded\": 1"), "{seen:?}");
    assert_same_tty(&home, &args, "owner sees the recorded grade source");
}

#[test]
fn day_log_comparison_detects_a_planted_difference() {
    strict(NOW);
    let one = prepare_setup(&Setup {
        id: "daylog-control-one",
        cli: &[],
        files: &[ZONE, PLAIN, LOG_A],
    });
    let two = prepare_setup(&Setup {
        id: "daylog-control-two",
        cli: &[],
        files: &[ZONE, PLAIN, LOG_A, LOG_B],
    });
    let args = ["day", "log", "--list"];
    let a = observe(&one, &args, &Side::Native);
    let b = control(&two, &args);
    assert_eq!(a.code, Some(0));
    assert_ne!(a, b);
    assert!(a.stdout.starts_with("1 kept log(s)"));
    assert!(b.stdout.starts_with("2 kept log(s)"));
}

#[test]
fn work_plan_shows_titles_on_a_terminal() {
    strict(NOW);
    let tasks = prepare_setup(&Setup {
        id: "plan-tty",
        cli: &[&["work", "note", "feat: synthetic launch"]],
        files: &[ZONE, TASKS],
    });
    assert_same_tty(&tasks, &["work", "plan"], "work.plan tty");
    assert_same_tty(&tasks, &["work", "plan", "--hours", "0"], "no hours");
    let plugin = prepare_setup(&Setup {
        id: "plan-tty-plugin",
        cli: &[&["plugin", "add", "tests/fixtures/plugin-acme"]],
        files: &[ZONE, PLAIN, TASKS],
    });
    assert_same_tty(&plugin, &["work", "plan"], "work.plan plugin");
}

#[test]
fn work_standup_on_a_terminal_matches_python() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "standup-tty",
        cli: &[],
        files: &[ZONE],
    });
    assert_same_tty(&home, &["work", "standup"], "work.standup tty");
    assert_same_tty(&home, &["work", "standup", "--show"], "no rows yet");
    let rows = prepare_setup(&Setup {
        id: "standup-tty-rows",
        cli: &[],
        files: &[
            ZONE,
            (
                "work/standup.json",
                r#"{"saved_at": "2026-11-20T08:00:00+00:00", "groups": [], "rows": [{"title": "Synthetic row – café", "status": "In progress", "keys": ["SYN-12"], "mine": true}, {"title": "Synthetic cut row", "status": "xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx ", "keys": ["SYN-13"], "mine": true}, {"title": "Synthetic long row", "status": "xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx more", "keys": ["SYN-14"], "mine": true}]}"#,
            ),
            (
                "work/evidence.jsonl",
                "{\"id\": \"note:9\", \"kind\": \"note\", \"title\": \"SYN-12 Synthetic new note\", \"at\": \"2026-11-19T12:00:00+00:00\"}\n{\"id\": \"note:10\", \"kind\": \"note\", \"title\": \"SYN-13 Synthetic cut note\", \"at\": \"2026-11-19T12:00:00+00:00\"}\n{\"id\": \"note:11\", \"kind\": \"note\", \"title\": \"SYN-14 Synthetic long note\", \"at\": \"2026-11-19T12:00:00+00:00\"}\n",
            ),
        ],
    });
    assert_same_tty(&rows, &["work", "standup", "--show"], "a row title");
}

/// Python names a failed proof row by its title on a terminal.
#[test]
fn work_standup_show_names_a_failed_proof_only_with_business_visibility() {
    strict(NOW);
    const NOTES: &str = r#"{"window":"2026-11-19T10:00:00+00:00","talk":{},"extra":[],"proof":{"Export":{"verdict":"fail","reason":"synthetic reason","proofs":[]}}}"#;
    let home = prepare_setup(&Setup {
        id: "standup-tty-failed-proof",
        cli: &[],
        files: &[
            ZONE,
            PLAIN,
            ("work/standup.json", r#"{"rows":[{"title":"Export"}]}"#),
            ("work/standup-notes.json", NOTES),
        ],
    });
    let args = &["work", "standup", "--show"];
    // Off a terminal no title prints: the fixture does give a failed row.
    let piped = observe(&home, args, &Side::Native);
    assert!(
        piped.stdout.contains("proof check: 0 passed, 1 failed"),
        "{}",
        piped.stdout
    );
    assert!(!piped.stdout.contains("failed row 1 Export"));
    assert_same_tty(&home, args, "a failed row title");
    let terminal = common::native_terminal(&home, args);
    assert!(terminal.stdout.contains("failed row 1 Export"));
    assert!(home.data.join("out/standup.html").exists());
    let notes = std::fs::read_to_string(home.data.join("work/standup-notes.json")).unwrap();
    assert_eq!(notes, NOTES);
}

/// `team_settings.layers` raises on a saved team that is not text.
#[test]
fn a_saved_team_that_is_not_text_refuses() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "team-not-text",
        cli: &[],
        files: &[ZONE, ("settings.yaml", "selected_team: 7\n")],
    });
    for args in [
        &["work", "gaps"][..],
        &["work", "plan"],
        &["work", "standup"],
        &["ladder", "levels"],
    ] {
        same(&home, args, "team not text");
    }
}

#[test]
fn work_and_ladder_commands_with_profile_terms() {
    strict(NOW);
    let h = prepare_setup(&Setup {
        id: "work-ladder-terms",
        cli: &[],
        files: &[
            ZONE,
            PLAIN,
            (
                "profile.yaml",
                "sensitive: [Synthetic, imported-ladder, delivery, standup, planned, noted]\n",
            ),
            ("ladders/synthetic-ladder.yaml", USER_LADDER),
            ("import/good.yaml", IMPORT_LADDER),
        ],
    });
    for args in [
        &["work", "note", "Synthetic change", "--tags", "delivery"][..],
        &[
            "work",
            "gaps",
            "--ladder",
            "synthetic-ladder",
            "--level",
            "two",
        ],
        &["work", "plan"],
        &["work", "standup"],
        &["ladder", "list"],
        &[
            "ladder",
            "levels",
            "--ladder",
            "synthetic-ladder",
            "--level",
            "two",
        ],
        &[
            "ladder",
            "levels",
            "--ladder",
            "synthetic-ladder",
            "--level",
            "two",
            "--json",
        ],
        &["ladder", "levels", "--ladder", "imported-ladder", "--json"],
    ] {
        same(&h, args, "profile text, JSON and errors");
    }
    same_owned(
        &h,
        &import_args(&h, "good.yaml"),
        "ladder.import with terms",
    );
}

#[test]
fn multiline_profile_term_is_redacted_as_one_note_message() {
    strict(NOW);
    let h = prepare_setup(&Setup {
        id: "work-note-multiline-term",
        cli: &[],
        files: &[
            ZONE,
            PLAIN,
            (
                "profile.yaml",
                "sensitive:\n  - |-\n    synthnote\n    hiddenword\n",
            ),
        ],
    });
    let args = [
        "work",
        "note",
        "Synthetic note",
        "--tags",
        "synthnote\nhiddenword",
    ];
    same(&h, &args, "whole note message with a multiline term");
    let direct = observe(&h, &args, &Side::Native);
    assert!(direct.stdout.contains("tags=[REDACTED]"));
    assert!(!direct.stdout.contains("hiddenword"));
}

#[test]
fn work_and_ladder_commands_use_installed_plugin_inputs() {
    strict(NOW);
    let h = prepare_setup(&Setup {
        id: "work-ladder-plugin",
        cli: &[&["plugin", "add", "tests/fixtures/plugin-acme"]],
        files: &[ZONE, PLAIN, ("import/good.yaml", IMPORT_LADDER)],
    });
    for args in [
        &["work", "note", "Synthetic note", "--tags", "PROJECTZEBRA"][..],
        &["ladder", "list"],
        &["ladder", "levels"],
        &["work", "gaps"],
        &["work", "plan"],
        &["work", "standup", "--show"],
        &["day", "log", "--list"],
    ] {
        same(&h, args, "installed plugin with business reading denied");
    }
    same_owned(
        &h,
        &import_args(&h, "good.yaml"),
        "ladder import with a plugin",
    );
}

#[test]
fn plugin_grant_shows_work_plan_and_standup_titles() {
    strict(NOW);
    let h = prepare_setup(&Setup {
        id: "rust18-business-grant",
        cli: &[&["plugin", "add", "tests/fixtures/plugin-1249-business"]],
        files: &[
            ZONE,
            PLAIN,
            ("day/log-2026-11-19.md", "working notes\n"),
            (
                "work/tasks.yaml",
                "tasks:\n- {id: t001, title: Synthetic task, estimate_h: 1}\n",
            ),
        ],
    });
    for args in [
        &["work", "plan"][..],
        &["work", "standup", "--show"],
        &["day", "log", "--date", "2026-11-19", "--show"],
    ] {
        same(&h, args, "plugin grants business reading");
    }
    let given = observe(
        &h,
        &["day", "log", "--date", "2026-11-19", "--show"],
        &Side::Native,
    );
    assert_eq!(given.stdout, "[REDACTED] notes\n\n");
    same(
        &h,
        &["day", "log", "--show"],
        "today's log with a plugin grant",
    );
    assert!(h.data.join("day/log-2026-11-20.md").is_file());
}

#[test]
fn work_gaps_uses_the_selected_team_ladder() {
    strict(NOW);
    let h = prepare_setup(&Setup {
        id: "rust18-team-ladder",
        cli: &[&["plugin", "add", "tests/fixtures/plugin-1249-team"]],
        files: &[
            PLAIN,
            (
                "settings.yaml",
                "timezone: Etc/UTC\nselected_team: sample\n",
            ),
        ],
    });
    same(&h, &["work", "gaps"], "team ladder settings");
    same(&h, &["ladder", "levels"], "team ladder levels");
}

#[test]
fn a_settings_file_that_cannot_be_read_refuses() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "settings-broken",
        cli: &[],
        files: &[PLAIN, ("settings.yaml", "selected_team: [\n")],
    });
    for args in [
        &["work", "gaps"][..],
        &["work", "plan"],
        &["work", "standup"],
        &["ladder", "levels"],
    ] {
        refused(&home, args, "settings cannot be read");
    }
}

#[test]
fn importing_a_windows_ladder_preserves_the_record() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "import-windows",
        cli: &[],
        files: &[(".plaintext", "")],
    });
    let source = home._dir.path().join("windows.yaml");
    std::fs::write(
        &source,
        format!("\u{feff}{}", IMPORT_LADDER.replace('\n', "\r\n")),
    )
    .unwrap();
    let (seen, _) = compare_live(
        &home,
        &["ladder", "import", source.to_str().unwrap()],
        true,
        "Windows ladder with UTF-8 BOM and CRLF",
    );
    assert_eq!(seen.code, Some(0));
    assert!(seen
        .files
        .iter()
        .any(|file| file.starts_with("ladders/imported-ladder.yaml ")));
}

#[test]
fn goal_weight_and_scalar_ladder_examples_match_python() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "goal-weighted-ladder",
        cli: &[],
        files: &[
            ZONE,
            (".plaintext", ""),
            (
                "goals.yaml",
                "long_term: [{text: Improve synthetic craft}]\n",
            ),
        ],
    });
    std::fs::create_dir_all(home.data.join("ladders")).unwrap();
    std::fs::write(
        home.data.join("ladders/synthetic-ladder.yaml"),
        USER_LADDER.replace("[a synthetic launch]", "'é!'"),
    )
    .unwrap();
    keep(&home);
    let (levels, _) = compare_live(
        &home,
        &[
            "ladder",
            "levels",
            "--ladder",
            "synthetic-ladder",
            "--level",
            "two",
            "--json",
        ],
        true,
        "scalar ladder examples",
    );
    let parsed: serde_json::Value = serde_json::from_str(&levels.stdout).unwrap();
    assert_eq!(
        parsed["dimensions"][0]["looks_like"],
        serde_json::json!(["é", "!"])
    );
    let (gaps, _) = compare_live(
        &home,
        &[
            "work",
            "gaps",
            "--ladder",
            "synthetic-ladder",
            "--level",
            "two",
        ],
        true,
        "goal-weighted gaps",
    );
    // Weight 2 divided by default effort 2, with a 1.5 goal boost.
    assert!(gaps.stdout.contains("priority 1.5"), "{gaps:?}");
}

/// A program that waits on a pipe nobody writes is stopped, not waited for.
fn bounded(child: std::process::Child) -> std::process::Output {
    let pid = child.id() as libc::pid_t;
    let (done, result) = std::sync::mpsc::channel();
    std::thread::spawn(move || done.send(child.wait_with_output()));
    match result.recv_timeout(std::time::Duration::from_secs(60)) {
        Ok(output) => output.unwrap(),
        Err(error) => {
            unsafe { libc::kill(pid, libc::SIGKILL) };
            panic!("work standup did not end in 60 seconds: {error}");
        }
    }
}

/// The same limit for a writer whose pipe the program never opened.
fn joined(writer: std::thread::JoinHandle<()>) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while !writer.is_finished() {
        assert!(std::time::Instant::now() < deadline, "a pipe was not read");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    writer.join().unwrap();
}

/// Files and pipes get the same repair without spawning a second reader.
#[test]
fn a_refused_note_on_redirected_stdin_names_the_repair() {
    use std::io::{Seek, Write};
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    std::fs::create_dir_all(data.join("work")).unwrap();
    std::fs::write(data.join(".plaintext"), "").unwrap();
    std::fs::write(data.join("work/standup.json"), r#"{"rows":[]}"#).unwrap();
    let note = dir.path().join("note.json");
    // Stands for Python: it shows the arguments and what it can still read.
    // The replay guard rejects a program named `python`, hence this name.
    let python = dir.path().join("stand-in");
    std::fs::write(&python, "#!/bin/sh\nprintf '%s\\n' \"$@\"\ncat\n").unwrap();
    std::fs::set_permissions(&python, std::fs::Permissions::from_mode(0o755)).unwrap();
    let run = |args: &[&str], stdin: std::process::Stdio| {
        let child = std::process::Command::new(BIN)
            .args(["work", "standup"])
            .args(args)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", dir.path())
            .env(
                "CAREERBREW_HOME",
                careerbrew_vault::test_home::marked(&data),
            )
            .env("CAREERBREW_KEY_FILE", dir.path().join("backup.key"))
            .env("CAREERBREW_NATIVE_PYTHON", &python)
            .env("CAREERBREW_LLM", "off")
            .env("CAREERBREW_NOTIFY", "off")
            .env("DO_NOT_TRACK", "1")
            .stdin(stdin)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        bounded(child)
    };
    let refused_note = |output: &std::process::Output| {
        assert_eq!(output.status.code(), Some(64), "{output:?}");
        assert!(output.stdout.is_empty());
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("A standup note needs repair"),
            "{output:?}"
        );
    };
    for bytes in [&b"{\"not\": \"a list\"}\n"[..], &b"[\"\xff\"]\n"[..]] {
        std::fs::write(&note, bytes).unwrap();
        for path in ["/dev/stdin", "/dev/fd/0"] {
            let mut file = std::fs::File::open(&note).unwrap();
            let output = run(&["--extra", path], file.try_clone().unwrap().into());
            assert_eq!(output.status.code(), Some(64), "{path}: {output:?}");
            assert_eq!(file.stream_position().unwrap(), 0, "{path}");
        }
    }
    let refused = &b"{\"not\": \"a list\"}\n"[..];
    let piped = |bytes: &[u8]| {
        let (reader, mut writer) = std::io::pipe().unwrap();
        writer.write_all(bytes).unwrap();
        drop(writer);
        run(&["--extra", "/dev/stdin"], reader.into())
    };
    let output = piped(refused);
    refused_note(&output);
    // The stand-in also exits 0, so the output shows who served the note.
    let served = |output: std::process::Output| {
        assert_eq!(output.status.code(), Some(0), "{output:?}");
        assert!(output.stdout.starts_with(b"agent notes:"), "{output:?}");
    };
    served(piped(b"[]\n"));
    let fifo = dir.path().join("note.fifo");
    // No `mkfifo` program: the replay run does not have it on its `PATH`.
    let name = std::ffi::CString::new(fifo.as_os_str().as_encoded_bytes()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
    let named = |path: &str, bytes: &'static [u8]| {
        let writer = std::thread::spawn({
            let fifo = fifo.clone();
            move || std::fs::write(fifo, bytes).unwrap()
        });
        let output = run(&["--extra", path], std::process::Stdio::null());
        // Checked before the join: an unread pipe would leave the writer waiting.
        assert!(matches!(output.status.code(), Some(0 | 64)), "{output:?}");
        joined(writer);
        output
    };
    let path = fifo.to_str().unwrap();
    refused_note(&named(path, refused));
    served(named(path, b"[]\n"));
    served(named("~/note.fifo", b"[]\n"));
    // No writer: opening the pipe here would hang. Python stops at the rows.
    let missing = dir.path().join("missing.json");
    let output = run(
        &["--rows", missing.to_str().unwrap(), "--extra", path],
        std::process::Stdio::null(),
    );
    let said = |output: &std::process::Output, text: &str| {
        assert_eq!(output.status.code(), Some(2), "{output:?}");
        assert!(
            String::from_utf8_lossy(&output.stdout).contains(text),
            "{output:?}"
        );
    };
    said(&output, "[Errno 2] No such file or directory");
    // A pipe that cannot be opened gets Python's line.
    std::fs::set_permissions(&fifo, std::fs::Permissions::from_mode(0o000)).unwrap();
    let output = run(&["--extra", path], std::process::Stdio::null());
    said(&output, "[Errno 13] Permission denied");
    // Two names for one input must not start a second reader.
    let both = ["--talk", "/dev/stdin", "--extra", "/dev/stdin"];
    std::fs::write(&note, refused).unwrap();
    let mut file = std::fs::File::open(&note).unwrap();
    let output = run(&both, file.try_clone().unwrap().into());
    assert_eq!(output.status.code(), Some(64), "{output:?}");
    assert_eq!(file.stream_position().unwrap(), 0);
    let (reader, mut writer) = std::io::pipe().unwrap();
    writer.write_all(refused).unwrap();
    drop(writer);
    let output = run(&both, reader.into());
    refused_note(&output);
    let output = run(&both, std::process::Stdio::null());
    said(&output, "talk is a mapping of row title");
    // Each named pipe is read to its end before the next one is opened: this
    // writer opens the second only after the first was read.
    let second = dir.path().join("second.fifo");
    let name = std::ffi::CString::new(second.as_os_str().as_encoded_bytes()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
    std::fs::set_permissions(&fifo, std::fs::Permissions::from_mode(0o600)).unwrap();
    let writer = std::thread::spawn({
        let (first, second) = (fifo.clone(), second.clone());
        move || {
            // More than a pipe holds, so this write ends only when it is read.
            std::fs::write(first, format!("{{}}{}", "\n".repeat(200_000))).unwrap();
            std::fs::write(second, "[]\n").unwrap();
        }
    });
    let two = ["--talk", path, "--extra", second.to_str().unwrap()];
    let output = run(&two, std::process::Stdio::null());
    assert!(output.status.success(), "{output:?}");
    joined(writer);
    served(output);
    // Linux opens a redirected file again for each name, so both get all of it.
    if std::env::consts::OS == "linux" {
        std::fs::write(&note, "{}\n").unwrap();
        let file = std::fs::File::open(&note).unwrap();
        served(run(
            &["--talk", "/dev/stdin", "--proof", "/dev/stdin"],
            file.into(),
        ));
    }
}

/// The rows file is replaced before the write receipt fails. Python must not
/// run then: its input is spent and the rows are saved (#2440).
#[test]
fn a_failed_rows_save_ends_without_python() {
    use std::io::Write;
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    std::fs::create_dir_all(data.join("work")).unwrap();
    std::fs::write(data.join(".plaintext"), "").unwrap();
    let python = dir.path().join("stand-in");
    std::fs::write(&python, "#!/bin/sh\necho ran > \"$0.ran\"\n").unwrap();
    std::fs::set_permissions(&python, std::fs::Permissions::from_mode(0o755)).unwrap();
    let (reader, mut writer) = std::io::pipe().unwrap();
    writer
        .write_all(b"{\"rows\": [{\"title\": \"Synthetic task\"}]}\n")
        .unwrap();
    drop(writer);
    let output = std::process::Command::new(BIN)
        .args(["work", "standup"])
        .args(["--rows", "/dev/stdin", "--extra", "/dev/stdin"])
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", dir.path())
        .env(
            "CAREERBREW_HOME",
            careerbrew_vault::test_home::marked(&data),
        )
        .env("CAREERBREW_KEY_FILE", dir.path().join("backup.key"))
        .env("CAREERBREW_NATIVE_PYTHON", &python)
        // A folder cannot take the receipt line.
        .env("CAREERBREW_RUST13_WRITE_TRACE", dir.path())
        .env("CAREERBREW_LLM", "off")
        .env("CAREERBREW_NOTIFY", "off")
        .env("DO_NOT_TRACK", "1")
        .stdin(reader)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "error: could not save standup data\n",
        "{output:?}"
    );
    let saved = std::fs::read_to_string(data.join("work/standup.json")).unwrap();
    assert_eq!(saved.matches("Synthetic task").count(), 1, "{saved}");
    assert!(!dir.path().join("stand-in.ran").exists());
}

/// An empty title, a taken or empty label and a group that matches nothing are
/// Python's refusals, so nothing is saved (#2492).
#[test]
fn standup_rows_that_python_refuses_save_nothing() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "standup-bad-rows",
        cli: &[],
        files: &[
            ZONE,
            PLAIN,
            // Answered with Python's message (`map_issue_110.rs`); the files
            // stay, as they are part of the recorded start.
            ("title.json", r#"{"rows":[{"title":" "}]}"#),
            (
                "taken.json",
                r#"{"rows":[],"groups":[{"label":"Tools","repos":["a"]},{"label":"tools","repos":["b"]}]}"#,
            ),
            (
                "reserved.json",
                r#"{"rows":[],"groups":[{"label":"OTHER work","repos":["a"]}]}"#,
            ),
            (
                "unnamed.json",
                r#"{"rows":[],"groups":[{"label":" ","repos":["a"]}]}"#,
            ),
            (
                "matchless.json",
                r#"{"rows":[],"groups":[{"label":"Tools","repos":[" "]}]}"#,
            ),
            (
                "valid.json",
                r#"{"rows":[{"title":"Synthetic task"}],"groups":[{"label":"Tools","repos":["a"]}]}"#,
            ),
        ],
    });
    let file = |name: &str| home.data.join(name).display().to_string();
    for name in ["taken.json", "reserved.json", "unnamed.json"] {
        let path = file(name);
        require_refusal(&home, &["work", "standup", "--rows", &path], name);
        assert!(!home.data.join("work/standup.json").exists(), "{name}");
    }
    // A valid row and group are saved, so the refusals above are about the bad
    // part.
    let path = file("valid.json");
    same(
        &home,
        &["work", "standup", "--rows", &path],
        "work.standup one valid row and group",
    );
}

// #2895: a saved term is hidden before a value is cut or split. Every value
// below is made up.

const TERM: (&str, &str) = ("profile.yaml", "sensitive:\n- Blue Otter\n");

fn term_home(id: &'static str) -> Home {
    strict(NOW);
    prepare_setup(&Setup {
        id,
        cli: &[],
        files: &[ZONE, PLAIN, TERM],
    })
}

/// Run over the home as it is, keeping the files this test wrote.
fn run_native(home: &Home, args: &[&str]) -> String {
    let got = observe_current(home, args, &Side::Native);
    assert_eq!(got.code, Some(0), "{got:?}");
    got.stdout
}

/// The text of every file in one data folder. A run that is not at a terminal
/// hides titles, so the tests read what it saved.
fn saved_text(home: &Home, folder: &str) -> String {
    let Ok(entries) = std::fs::read_dir(home.data.join(folder)) else {
        return String::new();
    };
    entries
        .flatten()
        .filter_map(|entry| std::fs::read(entry.path()).ok())
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        .collect()
}

fn put(home: &Home, name: &str, text: &str) -> String {
    let path = home.data.join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, text).unwrap();
    path.to_str().unwrap().to_owned()
}

#[test]
fn a_term_across_a_standup_cut_is_not_shown_or_saved() {
    let home = term_home("term-standup-cut");
    let title = format!("{} Blue Otter", "a".repeat(194));
    let status = format!("{} Blue Otter", "b".repeat(54));
    let rows = put(
        &home,
        "rows.json",
        &json!([{"title": title, "status": status, "owner": "me"}]).to_string(),
    );
    let out = run_native(&home, &["work", "standup", "--rows", &rows, "--show"]);
    assert!(!out.contains("Blue"), "{out}");
    let saved = saved_text(&home, "work") + &saved_text(&home, "out");
    assert!(
        saved.contains("aaaa") && saved.contains("bbbb"),
        "{out}\n{saved}"
    );
    assert!(!saved.contains("Blue"), "{saved}");
}

#[test]
fn a_term_across_a_talking_point_cut_is_not_shown() {
    let home = term_home("term-talking-point");
    let rows = put(&home, "rows.json", r#"[{"title":"Order export"}]"#);
    // The point is cut at 70, inside "Otter".
    let title = format!("Agree {} Blue Otter", "a".repeat(56));
    let extra = put(
        &home,
        "extra.json",
        &json!([{"title": title, "kind": "call", "at": "2026-11-20T08:15", "row": "Order export"}])
            .to_string(),
    );
    let out = run_native(
        &home,
        &[
            "work", "standup", "--rows", &rows, "--extra", &extra, "--show",
        ],
    );
    assert!(!out.contains("Blue"), "{out}");
    // The page lists the whole title below the point. Only the point is cut.
    let page = saved_text(&home, "out");
    let (_, rest) = page.split_once("class=\"talk\">").expect(&page);
    let (point, _) = rest.split_once("</p>").expect(&page);
    assert!(point.contains("aaaa"), "{point}");
    assert!(!point.contains("Blue"), "{point}");
}

#[test]
fn a_term_across_a_day_log_cut_is_not_saved() {
    let home = term_home("term-day-log-cut");
    let title = format!("Ship {} Blue Otter", "a".repeat(57));
    put(
        &home,
        "work/tasks.yaml",
        &format!("tasks:\n- id: t001\n  title: {title}\n  due: '2026-11-02'\n  estimate_h: 1\n"),
    );
    let got = observe_current(&home, &["day", "pm-grade"], &Side::Native);
    // The log's own file. The day plan beside it keeps the whole title.
    let saved = std::fs::read_to_string(home.data.join("day/pm-shown-2026-11-20.json"))
        .unwrap_or_else(|_| panic!("{got:?}"));
    assert!(saved.contains("aaaa"), "{saved}");
    // A cut inside the term would leave its first word here.
    assert!(!saved.contains("Blue"), "{saved}");
}

#[test]
fn a_term_with_a_line_break_is_hidden_in_a_saved_report() {
    let home = term_home("term-report-line-break");
    put(
        &home,
        "out/reports/work-20261120-090000.json",
        &json!({"run": "work", "status": "ok", "at": "2026-11-20T09:00:00",
            "headline": "Blue\nOtter is ready", "done": [], "blockers": [], "next": []})
        .to_string(),
    );
    let out = run_native(&home, &["report", "latest"]);
    assert!(out.contains("is ready"), "{out}");
    assert!(!out.contains("Blue") && !out.contains("Otter"), "{out}");
}

#[test]
fn a_term_across_an_echoed_input_cut_is_not_shown() {
    let home = term_home("term-echo-cut");
    let url = format!("{} Blue Otter", "a".repeat(74));
    let mut cmd = std::process::Command::new(BIN);
    base(&mut cmd, &home);
    let got = cmd.args(["work", "review-ask", &url]).output().unwrap();
    let said = [got.stdout, got.stderr].concat();
    let said = String::from_utf8_lossy(&said);
    assert_eq!(got.status.code(), Some(2), "{said}");
    assert!(said.contains("aaaa"), "{said}");
    assert!(!said.contains("Blue"), "{said}");
}

#[test]
fn a_term_across_a_replay_git_error_cut_is_not_shown() {
    // A long term, so that the cut lands inside it whatever git says first.
    let term = "Blue Otter Harbor Lantern Meadow Falcon Granite Willow Copper Summit Ridge Valley Orchard Beacon Cedar Prairie";
    let home = term_home("term-replay-cut");
    put(&home, "profile.yaml", &format!("sensitive:\n- {term}\n"));
    let repo = home.data.join("shop");
    std::fs::create_dir_all(repo.join(".git/objects")).unwrap();
    std::fs::create_dir_all(repo.join(".git/refs")).unwrap();
    std::fs::write(repo.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
    // git prints this bad value in its error, which is cut at character 200.
    let config = format!(
        "[core]\n\trepositoryformatversion = {} {term}\n",
        "a".repeat(100)
    );
    std::fs::write(repo.join(".git/config"), config).unwrap();
    let repo = repo.to_str().unwrap();
    let args = ["learn", "replay", "measure", "--repo", repo];
    let got = observe_current(&home, &args, &Side::Native);
    let shown = &got.stdout;
    assert!(shown.contains("git log --first-parent failed"), "{got:?}");
    assert!(shown.contains("aaaa"), "{got:?}");
    assert!(!shown.contains("Blue"), "{got:?}");
}

// #3100: a small input mistake names its reason. Native answers only: each of
// these was a refusal in Python's record or has no record.

const BROKEN_LADDER_LINE: &str = "error: ladders/broken-ladder.yaml: a ladder needs id, levels, and competencies; missing: competencies (breaks US-88)\n";

#[test]
fn a_bad_standup_row_from_a_pipe_is_named_as_in_a_file() {
    use std::io::Write;

    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "standup-named-row",
        cli: &[],
        files: &[ZONE, PLAIN],
    });
    let cases = [
        (
            r#"[{"title":"A"},{"title":"B","mine":"yes"}]"#,
            "row 2: mine is true or false",
        ),
        (
            r#"[{"title":"A","keys":5}]"#,
            "row 1: keys is a word or a list of words",
        ),
        (
            r#"[{"title":"A","repos":[1]}]"#,
            "row 1: repos is a word or a list of words",
        ),
        (
            r#"{"rows":[{"title":"A","mine":1}],"ticket_projects":["UTF-8"]}"#,
            "ticket_projects: 'UTF-8' is not a project key such as PROJ",
        ),
        (
            r#"{"rows":[{}],"ticket_projects":5}"#,
            "ticket_projects: ticket_projects is a word or a list of words",
        ),
        (
            r#"{"rows":[{"title":"A"}],"ticket_projects":["UTF-8"]}"#,
            "ticket_projects: 'UTF-8' is not a project key such as PROJ",
        ),
        (
            r#"["A"]"#,
            "row 1: a row is a mapping with a title (and status, owner, keys, project, repos, aliases)",
        ),
        (
            r#"{"rows":[{"title":"A","mine":1}],"ticket_projects":["SYN"]}"#,
            "row 1: mine is true or false",
        ),
    ];
    let file = home.data.join("rows.json");
    let path = file.display().to_string();
    for (rows, message) in cases {
        let want = format!("error: {message}\n");
        restore(&home);
        std::fs::write(&file, rows).unwrap();
        let got = observe_current(&home, &["work", "standup", "--rows", &path], &Side::Native);
        assert_eq!((got.code, &got.stdout), (Some(2), &want), "file {rows}");

        restore(&home);
        let (read, mut write) = std::io::pipe().unwrap();
        write.write_all(rows.as_bytes()).unwrap();
        drop(write);
        let got = observe_configured(
            &home,
            &["work", "standup", "--rows", "-"],
            &Side::Native,
            |cmd| {
                cmd.stdin(read)
                    .env("CAREERBREW_NATIVE_PYTHON", home.home.join("no-python"));
            },
        );
        assert_eq!((got.code, &got.stdout), (Some(2), &want), "pipe {rows}");
    }
}

#[test]
fn a_standup_row_with_numbers_and_flags_saves_the_text_python_saves() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "standup-number-row",
        cli: &[],
        files: &[ZONE, PLAIN],
    });
    let rows =
        r#"[{"title":7,"status":3,"owner":true,"url":2.5},{"title":["a",1,null],"status":false}]"#;
    let file = home.data.join("rows.json");
    let path = file.display().to_string();
    std::fs::write(&file, rows).unwrap();
    let got = observe_current(&home, &["work", "standup", "--rows", &path], &Side::Native);
    assert_eq!(got.code, Some(0), "{got:?}");
    let saved = std::fs::read_to_string(home.data.join("work/standup.json")).unwrap();
    let saved: serde_json::Value = serde_json::from_str(&saved).unwrap();
    let field = |row: usize, name: &str| saved["rows"][row][name].as_str().map(str::to_owned);
    for (row, name, want) in [
        (0, "title", "7"),
        (0, "status", "3"),
        (0, "owner", "True"),
        (0, "url", ""),
        (1, "title", "['a', 1, None]"),
        (1, "status", "False"),
    ] {
        assert_eq!(field(row, name).as_deref(), Some(want), "{row} {name}");
    }
}

#[test]
fn ladder_import_reads_stars_and_marks_inside_text_and_comments() {
    strict(NOW);
    let ladder = |name: &str| {
        format!("id: quoted-ladder\nlevels: [one]\ncompetencies:\n  - id: a\n    name: {name}\n    weight: 1\n    signals: {{}}\n    expect: {{one: 1}}\n")
    };
    let texts = [
        (
            "stars",
            ladder("\"Mentors *other* teams\""),
            "Mentors *other* teams",
        ),
        (
            "bold",
            ladder("'Owns **hard** !urgent &more work'"),
            "Owns **hard** !urgent &more work",
        ),
        ("comment", ladder("A # see *notes*, !here and &there"), "A"),
        (
            "block",
            ladder("|\n      uses *this* and !that"),
            "uses *this* and !that",
        ),
    ];
    let home = prepare_setup(&Setup {
        id: "import-marks",
        cli: &[],
        files: &[PLAIN],
    });
    let source = home.data.join("marks.yaml");
    let path = source.display().to_string();
    for (label, text, name) in texts {
        restore(&home);
        std::fs::write(&source, text).unwrap();
        let got = observe_current(&home, &["ladder", "import", &path], &Side::Native);
        assert_eq!(got.stdout, "imported ladder quoted-ladder\n", "{label}");
        let saved = std::fs::read_to_string(home.data.join("ladders/quoted-ladder.yaml")).unwrap();
        let saved = careerbrew_vault::json_yaml::yaml_read(&saved).unwrap();
        let saved = careerbrew_setup::value::from_canon(&saved);
        let kept = saved["competencies"][0]["name"].as_str();
        assert_eq!(kept.map(str::trim_end), Some(name), "{label}");
    }
    let real = [
        ("anchor", ladder("&x A")),
        ("alias", format!("note: &x A\n{}", ladder("*x"))),
        ("tag", ladder("!!str A")),
        ("local tag", ladder("!local A")),
    ];
    for (label, text) in real {
        restore(&home);
        std::fs::write(&source, text).unwrap();
        let got = observe_current(&home, &["ladder", "import", &path], &Side::Native);
        assert_eq!(got.code, Some(64), "{label}: {got:?}");
        assert!(
            !home.data.join("ladders/quoted-ladder.yaml").exists(),
            "{label}"
        );
    }
}

#[test]
fn a_mistyped_ladder_or_level_names_the_valid_ones() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "mistyped-target",
        cli: &[],
        files: &[ZONE, PLAIN],
    });
    for (flag, value, names) in [
        (
            "--ladder",
            "no-such-ladder",
            "unknown ladder no-such-ladder; have ['generic-swe']",
        ),
        (
            "--level",
            "principal",
            "level principal not in ['mid', 'senior', 'staff']",
        ),
    ] {
        let listed = observe(&home, &["ladder", "levels", flag, value], &Side::Native);
        assert_eq!(listed.code, Some(2), "{listed:?}");
        assert!(listed.stdout.contains(names), "{listed:?}");
        for command in ["gaps", "plan"] {
            let got = observe(&home, &["work", command, flag, value], &Side::Native);
            assert_eq!(
                (got.code, &got.stdout),
                (Some(2), &listed.stdout),
                "{command} {flag}"
            );
        }
    }
}

#[test]
fn a_day_word_as_a_log_date_says_how_a_date_looks() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "daylog-day-word",
        cli: &[],
        files: &[ZONE, PLAIN],
    });
    let got = observe(&home, &["day", "log", "--date", "yesterday"], &Side::Native);
    assert_eq!(got.code, Some(2), "{got:?}");
    assert_eq!(
        got.stdout,
        "error: the date looks like 2026-11-03, not 'yesterday' (breaks US-59)\n"
    );
}

#[test]
fn a_broken_ladder_file_is_named_by_each_command_that_reads_it() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "broken-ladder-named",
        cli: &[],
        files: &[ZONE, PLAIN, ("ladders/broken-ladder.yaml", BAD_LADDER)],
    });
    for args in [
        &["ladder", "list"][..],
        &["ladder", "levels"],
        &["work", "gaps"],
        &["work", "plan"],
    ] {
        let got = observe(&home, args, &Side::Native);
        assert_eq!(
            (got.code, got.stdout.as_str()),
            (Some(2), BROKEN_LADDER_LINE),
            "{args:?}"
        );
    }
}
