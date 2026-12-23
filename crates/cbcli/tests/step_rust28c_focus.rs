//! The focus build of `careerbrew_day::focus` (#1073), through the commands
//! that print it: `work focus` names each horizon's first id, and the day log
//! that `day pm-grade` and `day send` keep holds the focus advice. One home per
//! input group, then homes with all of them. All cases live in one test:
//! `strict` sets the clock for the whole test binary.
mod common;
#[path = "python_need/home.rs"]
mod home;
#[path = "common/oracle.rs"]
mod oracle;
use careerbrew_vault::{store::Store, synthetic::key_for_data};
use common::{strict, Setup};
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
const OUTLOOK: (&str, &str) = (
    "work/sources.yaml",
    "sources:\n- {kind: outlook, token: 'env:SYNTHETIC_OUTLOOK'}\n",
);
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
        assert_same(&home, args, true, id);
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
    let sources = common::prepare_setup(&Setup {
        id: "focus-stale-source-order",
        cli: &[],
        files: &[PLAIN, SETTINGS, TASKS, (
            "work/projects.yaml",
            "projects:
  alpha:
    title: Synthetic source project
    tasks: []
    stale_after_days: 7
    sources:
    - {kind: memory, ref: first.md}
    - {kind: url, ref: 'https://example.com/old', reference: false, checked_at: '2026-11-01T10:00:00+00:00'}
    - {kind: memory, ref: next.md}
    - {kind: memory, ref: fourth.md, checked_at: '2026-11-08T20:00:00+00:00'}
    - {kind: memory, ref: fresh.md, checked_at: '2026-11-29T10:00:00+00:00'}
    - {kind: url, ref: 'https://example.com/reference', reference: true}
",
        )],
    });
    for args in [&["day", "next"][..], &["work", "focus"][..]] {
        let (want, _) = common::compare_live(&sources, args, true, "stale source warnings");
        let lines = want.stdout.lines().collect::<Vec<_>>();
        assert!(lines[0].contains("first.md (never checked"));
        assert!(lines[1].contains("next.md (never checked"));
        assert!(lines[2].contains("example.com/old"));
        assert_eq!(lines[3], "stale: 1 more (careerbrew work project list)");
        assert!(!want.stdout.contains("fresh.md"));
    }
    serve(
        "focus-all",
        &[PLAIN, HOURS, TASKS, RATIOS, YESTERDAY, EVENT, LEARN],
        FOCUS,
    );

    // With no task, with nothing left of the day, and on a day off.
    serve("focus-no-tasks", &[PLAIN, SETTINGS], ALL);
    // A setting only Python serves: no output, no event.
    for args in FOCUS {
        let home = prepare_setup(&Setup {
            id: "focus-refused",
            cli: &[],
            files: &[PLAIN, OTHER_LADDER, TASKS],
        });
        assert!(!assert_same(&home, args, false, "focus-refused"));
    }
    // An Outlook source is a calendar: Python runs the command, before any write.
    let home = common::prepare_setup(&Setup {
        id: "focus-outlook",
        cli: &[],
        files: &[PLAIN, SETTINGS, TASKS, OUTLOOK],
    });
    common::assert_refused_unwritten(&home, &["work", "focus"], "focus-outlook");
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
            .env("CAREERBREW_HOME", dir.path().join("data"))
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
