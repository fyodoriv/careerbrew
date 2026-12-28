//! The focus build of `careerbrew_day::focus` (#1073), through the commands
//! that print it: `work focus` names each horizon's first id, and the day log
//! that `day pm-grade` and `day send` keep holds the focus advice. One home per
//! input group, then homes with all of them. The build cases live in one test:
//! `strict` sets the clock for the whole test binary.
mod common;
#[path = "python_need/home.rs"]
mod home;
#[path = "common/oracle.rs"]
mod oracle;
use careerbrew_vault::{store::Store, synthetic::key_for_data};
use common::{strict, strict_here, Setup};
use oracle::{assert_same, prepare_setup};

const FOCUS: &[&[&str]] = &[&["work", "focus"]];
const ALL: &[&[&str]] = &[&["work", "focus"], &["day", "pm-grade"], &["day", "send"]];

const PLAIN: (&str, &str) = (".plaintext", "");
const SETTINGS: (&str, &str) = ("settings.yaml", "run_pages: false\n");
const HOURS: (&str, &str) = (
    "settings.yaml",
    "run_pages: false\nwork_start: '08:00'\nwork_end: '13:00'\nwork_days: [0, 1, 2, 3]\n",
);
/// One task per horizon: today's, a later day's, and a large one.
const TASKS: (&str, &str) = (
    "work/tasks.yaml",
    "tasks:
- id: t001
  title: Ship the synthetic billing export
  impact: 5
  estimate_h: 3
  due: '2026-12-02'
- id: t002
  title: Write a design doc for the synthetic cache
  impact: 4
  estimate_h: 2
- id: t003
  title: Review the synthetic change
  estimate_h: 2
- id: t004
  title: Migrate the synthetic queue
  estimate_h: 5
- id: t005
  title: Tidy the synthetic notes
  impact: 1
  estimate_h: 4
",
);
/// An impact that is not a number, or a number in a text (`float` reads it).
const TEXT_IMPACT: (&str, &str) = (
    "work/tasks.yaml",
    "tasks:
- id: t001
  title: Ship the synthetic billing export
  impact: fewer paging alerts
  estimate_h: 3
  due: '2026-12-02'
- id: t002
  title: Write a design doc for the synthetic cache
  impact: ' 5 '
  estimate_h: 2
- id: t003
  title: Review the synthetic change
  impact:
  estimate_h: 2
- id: t004
  title: Migrate the synthetic queue
  impact: ''
  estimate_h: 5
",
);
/// An impact that is a list, a mapping, a bool or a decimal number: `float`
/// reads the last two, and each reason prints the value as Python does. The
/// mapping keeps its order and its number key.
const ODD_IMPACT: (&str, &str) = (
    "work/tasks.yaml",
    "tasks:
- id: t001
  title: Ship the synthetic billing export
  impact: [2, \"it's one\", 4.5]
  estimate_h: 3
  due: '2026-12-02'
- id: t002
  title: Write a design doc for the synthetic cache
  impact: {b: 1, a: true, 2: null, c: []}
  estimate_h: 2
- id: t003
  title: Review the synthetic change
  impact: true
  estimate_h: 2
- id: t004
  title: Migrate the synthetic queue
  impact: 4.5
  estimate_h: 1
- id: t005
  title: Read the synthetic runbook
  impact: false
  estimate_h: 1
",
);
/// One hour each, so every reason is printed: both bools, a nested mapping,
/// decimals in a list and text that is not ASCII.
const PRINTED_IMPACT: (&str, &str) = (
    "work/tasks.yaml",
    "tasks:
- id: t001
  title: Ship the synthetic billing export
  impact: true
  estimate_h: 1
- id: t002
  title: Write a design doc for the synthetic cache
  impact: false
  estimate_h: 1
- id: t003
  title: Review the synthetic change
  impact: {outer: {inner: [1.5, \"naïve café\"], 3: {}}}
  estimate_h: 1
- id: t004
  title: Migrate the synthetic queue
  impact: [0.1, 2.0, \"日本\", [true, null]]
  estimate_h: 1
",
);
/// A collection with colliding keys cannot be printed without losing an entry.
#[test]
fn focus_rejects_impact_mappings_with_joined_keys() {
    strict("2026-11-30T10:00:00");
    for (id, value) in [
        ("focus-key-bool-int", "{1: a, true: b}"),
        ("focus-key-int-float", "{1: a, 1.0: b}"),
        ("focus-key-nan", "{.nan: a, .nan: b}"),
        ("focus-key-nested", "[{x: {0: a, false: b}}]"),
    ] {
        let tasks = format!(
            "tasks:\n- id: t001\n  title: Ship the synthetic billing export\n  impact: {value}\n"
        );
        let files: &'static [(&'static str, &'static str)] = Box::leak(Box::new([
            PLAIN,
            SETTINGS,
            ("work/tasks.yaml", &*tasks.leak()),
        ]));
        for args in [&["work", "focus"][..], &["day", "plan"]] {
            let home = common::prepare_setup(&Setup {
                id,
                cli: &[],
                files,
            });
            if args[0] == "work" {
                common::restore(&home);
                common::assert_damage(
                    &home,
                    args,
                    "error: work/tasks.yaml, line 4: invalid impact (fix: restore it from a backup). Nothing was changed.",
                );
            } else {
                common::assert_refused_unwritten(&home, args, id);
            }
        }
    }
}

const RATIOS: (&str, &str) = (
    "metrics.jsonl",
    "{\"metric\": \"estimate_ratio\", \"value\": 2, \"task\": \"t001\"}
{\"metric\": \"estimate_ratio\", \"value\": 1.5, \"task\": \"t002\"}
{\"metric\": \"estimate_ratio\", \"value\": 1.5, \"task\": \"t003\"}
",
);
const YESTERDAY: (&str, &str) = (
    "day/plan-2026-11-29.json",
    "{\"schedule\": [{\"task\": \"t005\", \"start\": \"09:00\"}]}\n",
);
const KEPT: (&str, &str) = (
    "day/plan-2026-11-30.json",
    "{\"schedule\": [{\"task\": \"t003\", \"title\": \"Review the synthetic change\", \"reason\": \"impact 3\", \"start\": \"2026-11-30T09:00\", \"end\": \"2026-11-30T11:00\"}]}\n",
);
const EVENT: (&str, &str) = (
    "work/projects.yaml",
    "projects:
  synthetic-loop:
    memory: ''
    created_at: '2026-11-01T09:00:00+00:00'
    stale_after_days: 7
    sources: []
    kind: prep
    event_on: '2026-12-01T14:00'
    tasks: [t001]
",
);
/// A private word, and a task id and a project name that break it over two
/// lines.
const TERMS: (&str, &str) = ("sensitive-terms.txt", "zorble quix\n");
const SPLIT_TASK: (&str, &str) = (
    "work/tasks.yaml",
    "tasks:\n- {id: \"zorble\\nquix\", title: Synthetic split id, impact: 5, estimate_h: 1}\n",
);
const SPLIT_EVENT: (&str, &str) = (
    "work/projects.yaml",
    "projects:
  \"zorble\\nquix\":
    memory: ''
    created_at: '2026-11-01T09:00:00+00:00'
    stale_after_days: 7
    sources: []
    kind: prep
    event_on: '2026-12-01T14:00'
    tasks: []
",
);
/// A calendar source that only Python reads.
/// A ladder no native command serves.
const OTHER_LADDER: (&str, &str) = ("settings.yaml", "run_pages: false\nladder: other\n");
const LEARN: (&str, &str) = (
    "goals.yaml",
    "queue:\n- {id: g, kind: learn, title: Synthetic graphs, topics: [graphs], minutes_per_day: 90}\n",
);
const ZONE: (&str, &str) = (
    "settings.yaml",
    "run_pages: false\ntimezone: America/Toronto\nwork_days: [0, 1, 2, 3, 4, 5, 6]\n",
);

fn serve(id: &'static str, files: &'static [(&'static str, &'static str)], forms: &[&[&str]]) {
    for args in forms {
        // Each form starts from the same home: the first one keeps a plan.
        let home = prepare_setup(&Setup {
            id,
            cli: &[],
            files,
        });
        // #817: Sunday is not a workday. Monday matches the no-carry
        // recording and leaves the extra Sunday file untouched.
        if id == "focus-carry" && !oracle::recording() {
            let original = oracle::replay_case(&home, args, id);
            let mut expected = oracle::recorded_case("focus-tasks", args);
            let sunday = original["python"]["files"]
                .as_array()
                .unwrap()
                .iter()
                .find(|v| v.as_str().unwrap().starts_with("day/plan-2026-11-29.json "))
                .unwrap();
            let files = expected["python"]["files"].as_array_mut().unwrap();
            files.push(sunday.clone());
            files.sort_by(|a, b| a.as_str().cmp(&b.as_str()));
            let got = common::observe(&home, args, &common::Side::Native);
            oracle::compare(&expected, &got, true, id);
            continue;
        }
        if id == "focus-all" && !oracle::recording() {
            // #817: with gates and study time, dropping Sunday's priority
            // changes the saved Monday schedule. Pin both exact digests.
            let mut expected = oracle::replay_case(&home, args, id);
            let files = expected["python"]["files"].as_array_mut().unwrap();
            let plan = files
                .iter_mut()
                .find(|row| row.as_str() == Some("day/plan-2026-11-30.json 2704 05a7c7351de89e36"))
                .unwrap();
            *plan = serde_json::json!("day/plan-2026-11-30.json 2704 2ab8ec63983d2f3e");
            let got = common::observe(&home, args, &common::Side::Native);
            oracle::compare(&expected, &got, true, id);
            continue;
        }
        assert_same(&home, args, true, id);
    }
}

const INFINITE_IMPACT: (&str, &str) = (
    "work/tasks.yaml",
    "tasks:
- id: t001
  title: Ship the synthetic billing export
  impact: .inf
",
);

#[test]
fn scores_written_by_work_task_are_valid() {
    strict("2026-11-30T10:00:00");
    let home = common::prepare_setup(&Setup {
        id: "large-task-scores",
        cli: &[],
        files: &[PLAIN, SETTINGS],
    });
    for field in ["--impact", "--urgency"] {
        for args in ALL {
            common::restore(&home);
            common::mark_test_owner(&home.data);
            let task = common::observe_configured(
                &home,
                &[
                    "work",
                    "task",
                    "Synthetic task",
                    field,
                    "1000000000000000",
                    "--hours",
                    "1",
                ],
                &common::Side::Native,
                |cmd| {
                    cmd.env("CAREERBREW_TEST_OWNER", "1");
                },
            );
            assert_eq!(task.code, Some(0));
            let path = home.data.join("work/tasks.yaml");
            let saved = std::fs::read_to_string(&path).unwrap();
            assert!(saved.contains(&format!("{}: 1000000000000000", &field[2..])));
            let seen = common::observe_current(&home, args, &common::Side::Native);
            // The unconfigured sender returns the draft without sending.
            let code = if args[1] == "send" { 2 } else { 0 };
            assert_eq!(seen.code, Some(code), "{field} {args:?}: {}", seen.stdout);
            assert_eq!(std::fs::read_to_string(path).unwrap(), saved);
        }
    }
}

#[test]
fn saved_large_scores_match_python() {
    strict("2026-11-30T10:00:00");
    const fn files(tasks: &'static str) -> [(&'static str, &'static str); 3] {
        [PLAIN, SETTINGS, ("work/tasks.yaml", tasks)]
    }
    type Case = (&'static str, [(&'static str, &'static str); 3]);
    const CASES: &[Case] = &[
        (
            "long-impact",
            files("tasks:\n- {id: t001, title: Large integer, impact: 999999999999999999999999}\n"),
        ),
        (
            "decimal-impact",
            files("tasks:\n- {id: t001, title: Decimal boundary, impact: 1000000000000000.5}\n"),
        ),
        (
            "text-impact",
            files("tasks:\n- {id: t001, title: Text exponent, impact: '1e16'}\n"),
        ),
        (
            "text-urgency",
            files("tasks:\n- {id: t001, title: Negative urgency, urgency: '-1e15'}\n"),
        ),
        (
            "decimal-exponent",
            files("tasks:\n- {id: t001, title: Decimal exponent, impact: -1.25e+20}\n"),
        ),
    ];
    for (id, files) in CASES {
        for args in ALL {
            let home = prepare_setup(&Setup {
                id,
                cli: &[],
                files,
            });
            let want = oracle::control(&home, args);
            let got = common::observe(&home, args, &common::Side::Native);
            assert_eq!(got, want, "{id} {args:?}");
        }
    }
}

#[test]
fn malformed_task_scores_stop_before_writes() {
    strict("2026-11-30T10:00:00");
    let home = common::prepare_setup(&Setup {
        id: "focus-infinite-impact",
        cli: &[],
        files: &[PLAIN, SETTINGS, INFINITE_IMPACT],
    });
    for value in [".inf", "[2026-01-01]"] {
        common::restore(&home);
        let path = home.data.join(INFINITE_IMPACT.0);
        std::fs::write(&path, INFINITE_IMPACT.1.replace(".inf", value)).unwrap();
        common::assert_damage(
            &home,
            &["work", "focus"],
            "error: work/tasks.yaml, line 4: invalid impact (fix: restore it from a backup). Nothing was changed.",
        );
        std::fs::write(path, INFINITE_IMPACT.1.replace(".inf", "3")).unwrap();
        assert_eq!(
            common::observe_current(&home, &["work", "focus"], &common::Side::Native).code,
            Some(0)
        );
    }
}

/// A ref can hold a line break inside a private term, and inside the host of
/// a sign-in link, which Python then reads as a reference.
const SPLIT_TERM: &[(&str, &str)] = &[
    PLAIN,
    SETTINGS,
    TASKS,
    ("profile.yaml", "sensitive: [zorblequix]\n"),
    (
        "work/projects.yaml",
        "projects:\n  alpha:\n    tasks: []\n    sources:\n    - {kind: memory, ref: \"notes/zorble\\nquix.md\"}\n    - {kind: url, ref: \"https://sla\\nck.com/x\"}\n",
    ),
];

#[test]
fn a_term_split_by_a_line_break_stays_hidden() {
    strict_here("2026-11-30T10:00:00");
    for args in [&["day", "next"][..], &["work", "focus"][..]] {
        let fresh = || {
            prepare_setup(&Setup {
                id: "focus-stale-split-term",
                cli: &[],
                files: SPLIT_TERM,
            })
        };
        assert_same(&fresh(), args, true, "a split term in a stale note");
        let out = common::observe(&fresh(), args, &common::Side::Native).stdout;
        assert!(out.contains("stale: alpha memory"), "{out}");
        for part in ["zorble", "quix", "ck.com"] {
            assert!(!out.contains(part), "{out}");
        }
    }
}

#[test]
fn the_focus_build_matches_python() {
    strict("2026-11-30T10:00:00");
    serve("focus-tasks", &[PLAIN, SETTINGS, TASKS], ALL);
    serve("focus-ratios", &[PLAIN, SETTINGS, TASKS, RATIOS], ALL);
    serve("focus-carry", &[PLAIN, SETTINGS, TASKS, YESTERDAY], ALL);
    serve("focus-kept", &[PLAIN, SETTINGS, TASKS, KEPT], ALL);
    serve("focus-hours", &[PLAIN, HOURS, TASKS], ALL);
    serve(
        "focus-log-all",
        &[PLAIN, HOURS, TASKS, RATIOS, YESTERDAY, KEPT],
        ALL,
    );
    serve("focus-gates", &[PLAIN, SETTINGS, TASKS, EVENT], FOCUS);
    serve("focus-study", &[PLAIN, SETTINGS, TASKS, LEARN], FOCUS);
    serve(
        "focus-all",
        &[PLAIN, HOURS, TASKS, RATIOS, YESTERDAY, EVENT, LEARN],
        FOCUS,
    );

    // With no task, with nothing left of the day, and on a day off.
    serve("focus-no-tasks", &[PLAIN, SETTINGS], ALL);
    // A ladder that cannot be used empties three horizons, with the reason.
    serve("focus-other-ladder", &[PLAIN, OTHER_LADDER, TASKS], FOCUS);
    // A ref over two lines would slip past the redaction of each line. With no
    // private word the same home is served, so the word is why it is refused.
    // This part has no Python: the homes with no private word only prove that
    // the word is why the other two are refused.
    type Files = &'static [(&'static str, &'static str)];
    let split: [(&str, Files, bool); 4] = [
        ("focus-split-task", &[PLAIN, SETTINGS, SPLIT_TASK], true),
        (
            "focus-split-gate",
            &[PLAIN, SETTINGS, TASKS, SPLIT_EVENT],
            true,
        ),
        (
            "focus-split-task-term",
            &[PLAIN, SETTINGS, SPLIT_TASK, TERMS],
            false,
        ),
        (
            "focus-split-gate-term",
            &[PLAIN, SETTINGS, TASKS, SPLIT_EVENT, TERMS],
            false,
        ),
    ];
    for (id, files, served) in split {
        let home = common::prepare_setup(&Setup {
            id,
            cli: &[],
            files,
        });
        if served {
            let served = common::observe(&home, &["work", "focus"], &common::Side::Native);
            assert_eq!(served.code, Some(0), "{id}: {served:?}");
        } else {
            common::assert_refused_unwritten(&home, &["work", "focus"], id);
        }
    }
    strict("2026-11-30T18:00:00");
    serve("focus-after-hours", &[PLAIN, SETTINGS, TASKS], ALL);
    strict("2026-12-05T10:00:00");
    serve("focus-day-off", &[PLAIN, SETTINGS, TASKS], ALL);

    // The clocks go forward at 02:00 on 2027-03-14 in that zone: one run
    // half an hour before, and one whose week crosses the change.
    strict("2027-03-12T16:00:00");
    serve("focus-clock-change-week", &[PLAIN, ZONE, TASKS], FOCUS);
    strict("2027-03-14T01:30:00");
    serve("focus-clock-change", &[PLAIN, ZONE, TASKS], ALL);
    serve(
        "focus-clock-change-study",
        &[PLAIN, ZONE, TASKS, LEARN],
        FOCUS,
    );
    serve("text-impact", &[PLAIN, SETTINGS, TEXT_IMPACT], ALL);
    serve("odd-impact", &[PLAIN, SETTINGS, ODD_IMPACT], ALL);
    serve(
        "printed-impact",
        &[PLAIN, SETTINGS, PRINTED_IMPACT],
        &[&["day", "plan"], &["day", "next"]],
    );
    serve(
        "odd-impact-plan",
        &[PLAIN, SETTINGS, ODD_IMPACT],
        &[&["day", "plan"], &["day", "next"]],
    );
}

/// A home `init` made holds `mail.yaml` and `work/sources.yaml`; `work focus`
/// reads neither, so it answers natively. The text is what Python printed for
/// the same home.
#[test]
fn a_fresh_home_answers_natively() {
    let dir = tempfile::tempdir().unwrap();
    let run = |args: &[&str]| {
        let out = std::process::Command::new(common::BIN)
            .env_clear()
            .current_dir(common::repo())
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", dir.path())
            .env(
                "CAREERBREW_HOME",
                careerbrew_vault::test_home::marked(dir.path().join("data")),
            )
            .env("CAREERBREW_KEY_FILE", dir.path().join("backup.key"))
            .env("CAREERBREW_EVENTS", "off")
            .env("CAREERBREW_NOW", "2026-11-20T09:20")
            .env("TZ", "America/New_York")
            .args(args)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(0), "{args:?}: {out:?}");
        String::from_utf8(out.stdout).unwrap()
    };
    run(&["init"]);
    let why = "  why: run in your terminal or open the Dashboard view\n";
    let want = [
        "Right now: see the web app\n",
        why,
        "Today: nothing yet. Add a task with hours (Week view) and today gets a time-blocked plan.\n",
        "This week: nothing yet. Nothing beyond today fits this week: add tasks with due dates.\n",
        "This month: nothing yet. No task is due within 31 days or bigger than a day.\n",
        "This quarter: delivery\n",
        why,
        "This year: impact\n",
        why,
        "This company: delivery\n",
        why,
    ]
    .concat();
    assert_eq!(run(&["work", "focus"]), want);
}

/// The census's plugin home: a signed plugin that adds only a private word.
/// `work focus` answers natively there and hides the word.
#[test]
fn a_plugin_word_is_hidden_natively() {
    let home = home::snapshot(true);
    common::restore(&home);
    let word = concat!("census-test-", "term-1237");
    let keys = |create| key_for_data(&home.data, std::path::Path::new(&home.key), create);
    Store::new(&home.data, true, &keys)
        .write_text(
            &home.data.join("work/tasks.yaml"),
            &format!("tasks:\n- {{id: {word}, title: Synthetic, impact: 5, estimate_h: 1}}\n"),
        )
        .unwrap();
    let args = ["work", "focus"];
    let seen = common::observe_configured(&home, &args, &common::Side::Native, |cmd| {
        cmd.env("CAREERBREW_NOW", "2026-11-20T09:20")
            .env("TZ", "America/New_York");
    });
    assert_eq!(seen.code, Some(0), "{seen:?}");
    assert!(
        seen.stdout.starts_with("Right now: [REDACTED]\n"),
        "{seen:?}"
    );
    assert!(!seen.stdout.contains(word), "{seen:?}");
}
