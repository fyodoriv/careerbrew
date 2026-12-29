//! The four hand-overs of #2171, served natively: `work task --link` with a
//! value that is not a plain web address, `checkup` on a corporate machine,
//! `work project check --since` with a URL source and no plugin, and
//! `day send` with a task that holds an impact record. Each case compares
//! the native answer with Python's recorded one.
mod common;
#[path = "common/oracle.rs"]
mod oracle;
use oracle::{assert_same, compare_live, prepare_setup};

use common::{fake_tools, observe, strict, synthetic_index, with_env, Home, Setup, Side};

const NOW: &str = "2026-11-30T09:00:00";
const PLAIN: (&str, &str) = (".plaintext", "");
const ZONE: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\n");

fn home(
    id: &'static str,
    cli: &'static [&'static [&'static str]],
    files: &'static [(&'static str, &'static str)],
) -> Home {
    let mut h = prepare_setup(&Setup { id, cli, files });
    synthetic_index(&mut h);
    with_env(&mut h, "CAREERBREW_NATIVE_PYTHON", "/nonexistent/python");
    h
}

fn task(links: &[&str]) -> Vec<String> {
    let mut args: Vec<String> = [
        "work",
        "task",
        "Synthetic task",
        "--source",
        "agent",
        "--why",
        "a synthetic reason",
    ]
    .map(String::from)
    .to_vec();
    for link in links {
        args.extend(["--link".to_owned(), (*link).to_owned()]);
    }
    args
}

fn same(h: &Home, args: &[String], label: &str) {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    assert_same(h, &args, true, label);
}

/// Another scheme, an upper-case scheme, no host, plain text, a blank value,
/// quotes, spaces to collapse, and more than eight links.
#[test]
fn a_task_link_that_is_not_a_plain_web_address_matches_python() {
    strict(NOW);
    let h = home("h2171-link", &[], &[PLAIN, ZONE]);
    same(
        &h,
        &task(&[
            "ftp://example.com/a",
            "mailto:someone@example.com",
            "HTTPS://Example.COM/Path",
            "https://",
            "https://:80/x",
        ]),
        "schemes and hosts",
    );
    same(
        &h,
        &task(&[
            "plain   text  here",
            "Docs = HTTPS://example.com/guide",
            "PR=https://",
            "it's \"quoted\" \\ text",
            "",
            "example.com/page?next=https://example.com",
        ]),
        "labels and plain text",
    );
    let long = format!("ftp://example.com/{}", "a".repeat(320));
    let label = format!("{}=https://example.com", "b".repeat(90));
    let args = task(&[&long, &label]);
    let args: Vec<_> = args.iter().map(String::as_str).collect();
    oracle::assert_whole_task_link(&h, &args, &long, "long values");
    same(
        &h,
        &task(&["", "a", "b", "c", "d", "e", "f", "g", "h", "i"]),
        "more than eight links",
    );
}

const CORPORATE: (&str, &str) = ("machine.yaml", "role: corporate\n");

/// The home of a corporate checkup. `push` is the push address of `origin`
/// in the synthetic repository that `GIT_DIR` names for the scan.
fn corporate(id: &'static str, push: &str, files: &'static [(&'static str, &'static str)]) -> Home {
    let mut h = home(id, &[], files);
    oracle::checkup_fixture(&mut h);
    // Readiness adds a row for a native program older than the source, and
    // only Python can see one here (a test build never adds it). Answer that
    // one check, so both sides read a current program.
    fake_tools(
        &mut h,
        &[(
            "bash",
            "case \"$*\" in *build-native.sh\\ --check) exit 0 ;; esac\nexec /bin/bash \"$@\"",
        )],
    );
    let config = h._dir.path().join("scan/.git/config");
    let mut saved = std::fs::read_to_string(&config).unwrap();
    saved.push_str(&format!(
        "[remote \"origin\"]\n\turl = https://example.com/synthetic.git\n\tpushurl = {push}\n"
    ));
    std::fs::write(config, saved).unwrap();
    h
}

/// The three corporate rows: push disabled and no synced target, then a
/// clone that can push and a backup target in a synced folder.
#[test]
fn checkup_on_a_corporate_machine_matches_python() {
    strict(NOW);
    let h = corporate("h2171-checkup-page", "DISABLED", &[PLAIN, ZONE, CORPORATE]);
    assert_same(&h, &["checkup", "--offline"], true, "corporate checkup");
    const FILES: &[(&str, &str)] = &[
        PLAIN,
        CORPORATE,
        (
            "settings.yaml",
            "timezone: Etc/UTC\nrun_pages: false\nbackup_targets: ['~/Dropbox/synthetic']\n",
        ),
    ];
    let h = corporate("h2171-checkup-fail", "git@example.com:synthetic.git", FILES);
    let (failed, _) = compare_live(&h, &["checkup", "--offline"], true, "corporate fails");
    assert!(
        failed.stdout.contains("FAIL  pull-only clone"),
        "{failed:?}"
    );
    assert_same(&h, &["checkup"], true, "corporate checkup online");
    // The host starts with a two-byte character.
    let h = corporate(
        "h2171-checkup-wide",
        "git@über.example.com:team/repo.git",
        FILES,
    );
    let (failed, _) = compare_live(&h, &["checkup", "--offline"], true, "wide host fails");
    assert!(
        failed.stdout.contains("FAIL  pull-only clone"),
        "{failed:?}"
    );
}

const URL_SOURCES: (&str, &str) = (
    "work/projects.yaml",
    r#"projects:
  alpha:
    sources:
      - {kind: url, ref: 'https://example.com/policy'}
      - {kind: url, ref: 'https://example.com/status', checked_at: '2026-11-18T12:00:00+00:00'}
      - {kind: url, ref: 'https://docs.google.com/document/d/synthetic'}
      - {kind: repo, ref: 'https://github.com/demo/synthetic/pull/1'}
      - {kind: chat, ref: 'https://example.slack.com/archives/C0SYNTH'}
"#,
);

/// A URL source with no plugin installed: never read, checked, and behind a
/// sign-in page.
#[test]
fn project_check_since_a_url_source_matches_python() {
    strict(NOW);
    let h = home("h2171-since", &[], &[PLAIN, ZONE, URL_SOURCES]);
    let all = ["work", "project", "check", "alpha", "--since"];
    assert_same(&h, &all, true, "every url source");
    let one = [
        "work",
        "project",
        "check",
        "alpha",
        "https://example.com/policy",
        "--since",
    ];
    assert_same(&h, &one, true, "one url source");
}

const EXPECTED: (&str, &str) = (
    "work/tasks.yaml",
    "tasks:\n\
     - {id: t001, title: Ship the synthetic report, status: open, impact: 3, urgency: 3, estimate_h: 1.0, competencies: [], due: null, source: user, why: '', added_at: '2026-11-27T09:00:00+00:00', links: [], expected_impact: {who: the support team, hypothesis: fewer synthetic pages, metric: pages a week}}\n",
);
const MEASURED: (&str, &str) = (
    "work/tasks.yaml",
    "tasks:\n\
     - {id: t001, title: Ship the synthetic report, status: done, impact: 3, urgency: 3, estimate_h: 1.0, competencies: [], due: null, source: user, why: '', added_at: '2026-11-27T09:00:00+00:00', done_at: '2026-11-30T08:00:00+00:00', links: [], measured_impact: {result: pages fell from 9 to 4, evidence: ['https://example.com/board'], at: '2026-11-30T08:30:00+00:00'}}\n\
     - {id: t002, title: Fix the synthetic alert, status: open, impact: 3, urgency: 3, estimate_h: 1.0, competencies: [], due: null, source: user, why: '', added_at: '2026-11-27T09:00:00+00:00', links: [], expected_impact: {who: the on-call engineer}}\n",
);

/// The update and its preview for a task with an expected impact, and for one
/// measured today. A plugin that grants reading shows the notes on each line.
#[test]
fn day_send_with_an_impact_record_matches_python() {
    strict(NOW);
    for (id, tasks) in [
        ("h2171-send-expected", EXPECTED),
        ("h2171-send-measured", MEASURED),
    ] {
        let files: &'static [(&'static str, &'static str)] =
            Box::leak(Box::new([PLAIN, ZONE, tasks]));
        let h = home(id, &[], files);
        assert_same(&h, &["day", "send"], true, "preview");
        assert_same(&h, &["day", "send", "--yes"], true, "send");
    }
    let h = home(
        "h2171-send-shown",
        &[&["plugin", "add", "tests/fixtures/plugin-1249-business"]],
        &[PLAIN, ZONE, MEASURED],
    );
    assert_same(
        &h,
        &["day", "send", "--via", "slack"],
        true,
        "shown preview",
    );
    let mut h = home("h2171-send-zero", &[], &[PLAIN, ZONE, EXPECTED]);
    with_env(&mut h, "CAREERBREW_EXTRA_KNOWLEDGE", "0");
    assert_same(
        &h,
        &["day", "send"],
        true,
        "preview with extra knowledge off",
    );
}

/// One open task of the plan and one measured today, with the given records.
fn impact_home(id: &'static str, expected: &str, measured: &str) -> common::Home {
    let task = |id: &str, status: &str, record: String| {
        format!(
            "- {{id: {id}, title: Ship the synthetic report {id}, status: {status}, impact: 3, \
             urgency: 3, estimate_h: 1.0, competencies: [], due: null, source: user, why: '', \
             added_at: '2026-11-27T09:00:00+00:00', links: [], {record}}}\n"
        )
    };
    let tasks = format!(
        "tasks:\n{}{}",
        task("t001", "open", format!("expected_impact: {expected}")),
        task("t002", "done", format!("measured_impact: {measured}")),
    );
    let files: &'static [(&'static str, &'static str)] =
        Box::leak(Box::new([PLAIN, ZONE, ("work/tasks.yaml", &*tasks.leak())]));
    home(id, &[], files)
}

/// The report prints `str()` of each value it reads (day/log.py, `_why`), so
/// a number, a date, a list or a map is served as Python prints it.
#[test]
fn day_send_prints_an_impact_that_is_not_text_as_python_does() {
    strict(NOW);
    let measured = "{result: pages fell, evidence: [a], at: '2026-11-30T08:30:00+00:00'}";
    for (number, (expected, measured)) in [
        ("{at: 2026-11-30T08:30:00+00:00}", measured),
        (
            "{who: [the team, 2, 1.5, true, null, 2026-12-01]}",
            measured,
        ),
        (
            "{who: {b: 1, a: it's}, hypothesis: 0.1, metric: 2027-01-01}",
            measured,
        ),
        ("{who: 12, hypothesis: .inf, metric: .nan}", measured),
        ("{who: false, hypothesis: [], metric: 0}", measured),
        ("null", "{result: 7, evidence: [a], at: 2026-01-01}"),
        (
            "null",
            "{result: pages fell, evidence: abc, at: 2026-11-30}",
        ),
        (
            "null",
            "{result: pages fell, evidence: {a: 1, b: 2}, at: 2026-11-30 08:30:00}",
        ),
        ("[]", "''"),
        (
            "{who: [2026-12-01 08:30:00, 2026-12-01T08:30:05.5Z], \
             hypothesis: {from: 2026-12-01T08:00:00+05:30}, metric: [2026-12-01T00:00:00-05:00]}",
            measured,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let id = Box::leak(format!("h2171-impact-{number}").into_boxed_str());
        let h = impact_home(id, expected, measured);
        assert_same(&h, &["day", "send"], true, expected);
        assert_same(&h, &["day", "send", "--yes"], true, expected);
    }
}

/// `.get` on a text, `len` of a number and `join` of a number each stop
/// Python, so native names the record and sends nothing.
#[test]
fn day_send_names_an_impact_record_python_stops_on() {
    strict(NOW);
    let today = "'2026-11-30T08:30:00+00:00'";
    for (number, (expected, measured)) in [
        ("fewer synthetic pages", "null".to_owned()),
        ("null", "[1]".to_owned()),
        ("null", format!("{{result: 7, at: {today}}}")),
        (
            "null",
            format!("{{result: fell, evidence: 3, at: {today}}}"),
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let id = Box::leak(format!("h2171-crash-{number}").into_boxed_str());
        let h = impact_home(id, expected, &measured);
        for args in [&["day", "send"][..], &["day", "send", "--yes"]] {
            assert_ne!(
                oracle::control(&h, args).code,
                Some(0),
                "{expected} {measured}"
            );
            let native = observe(&h, args, &Side::Native);
            assert_eq!(
                native.code,
                Some(2),
                "{expected} {measured}: {}",
                native.stdout
            );
            assert!(
                native
                    .stdout
                    .contains("expected_impact or measured_impact that the day report cannot read")
                    && native.stdout.contains("nothing was sent"),
                "{expected} {measured}: {}",
                native.stdout
            );
            // No day log, no plan and no send mark.
            assert!(
                !native
                    .files
                    .iter()
                    .any(|row| row.starts_with("day/work-") || row.starts_with("day/pm-sent-")),
                "{expected} {measured}: {:?}",
                native.files
            );
        }
    }
}

/// A number field a person can type by hand: `float()` reads some, and
/// scores the default for the others (work/priorities.py, `_num`).
const ODD_NUMBERS: [(&str, &str, &str); 8] = [
    ("underscore", "impact", "'1_0'"),
    ("other-digit", "impact", "'١'"),
    ("control", "impact", "\"2\\x01\""),
    ("separator", "impact", "\"5\\x1c\""),
    ("timestamp", "impact", "2026-11-20 10:00:00"),
    ("urgency-word", "urgency", "high"),
    ("urgency-text", "urgency", "'1_0'"),
    ("estimate-text", "estimate_h", "'1_0'"),
];

#[test]
fn focus_stops_before_writing_a_nonfinite_score() {
    strict(NOW);
    for field in ["impact", "urgency"] {
        for value in [".inf", "-.inf", ".nan"] {
            let tasks =
                format!("tasks:\n- id: t001\n  title: Synthetic task\n  {field}: {value}\n");
            let h = home(
                "nonfinite-score",
                &[],
                Box::leak(Box::new([PLAIN, ZONE, ("work/tasks.yaml", tasks.leak())])),
            );
            common::assert_damage(&h, &["work","focus"], &format!("error: work/tasks.yaml, line 4: invalid {field} (fix: restore it from a backup). Nothing was changed."));
        }
    }
}

/// The order of the two tasks and the saved day follow each score.
#[test]
fn focus_reads_odd_task_numbers_as_python_does() {
    strict(NOW);
    for (name, field, value) in ODD_NUMBERS {
        let task = |id: &str, odd: Option<(&str, &str)>| {
            let given = |key: &str, usual: &str| match odd {
                Some((named, value)) if named == key => value.to_owned(),
                _ => usual.to_owned(),
            };
            format!(
                "- {{id: {id}, title: Ship the synthetic report {id}, status: open, impact: {}, \
                 urgency: {}, estimate_h: {}, competencies: [], due: null, source: user, why: '', \
                 added_at: '2026-11-27T09:00:00+00:00', links: []}}\n",
                given("impact", "3"),
                given("urgency", "3"),
                given("estimate_h", "1.0"),
            )
        };
        // Equal scores keep the file order, so a second task that reads as 3
        // stays second.
        let second = matches!(name, "separator" | "urgency-text");
        let odd = Some((field, value));
        let tasks = format!(
            "tasks:\n{}{}",
            task("t001", odd.filter(|_| !second)),
            task("t002", odd.filter(|_| second)),
        );
        let files: &'static [(&'static str, &'static str)] =
            Box::leak(Box::new([PLAIN, ZONE, ("work/tasks.yaml", &*tasks.leak())]));
        let id = Box::leak(format!("h2171-number-{name}").into_boxed_str());
        let h = home(id, &[], files);
        assert_same(&h, &["work", "focus"], true, name);
    }
}

/// `float()` reads a bool as 1 or 0 and refuses a list or a mapping, which
/// then counts as the default (work/priorities.py, `_num` and `estimate`).
#[test]
fn focus_reads_a_number_field_that_holds_no_number_as_python_does() {
    strict(NOW);
    let values = [
        ("true", "true"),
        ("false", "false"),
        ("list", "[5, 2026-12-01]"),
        ("map", "{a: 5, b: 2026-12-01 08:30:00}"),
    ];
    for field in ["urgency", "estimate_h"] {
        for (name, value) in values {
            // The short PM draft takes a title of plain words only.
            let task = |id: &str, title: &str, urgency: &str, odd: bool| {
                let given = |key: &str, usual: &str| {
                    if odd && key == field {
                        value.to_owned()
                    } else {
                        usual.to_owned()
                    }
                };
                format!(
                    "- {{id: {id}, title: {title}, status: open, impact: 3, \
                     urgency: {}, estimate_h: {}, competencies: [], due: null, source: user, \
                     why: '', added_at: '2026-11-27T09:00:00+00:00', links: []}}\n",
                    given("urgency", urgency),
                    given("estimate_h", "2.0"),
                )
            };
            // The titles earn the same ladder bonus, so the values alone give
            // the order: each urgency answer of `float()` gives its own.
            let tasks = format!(
                "tasks:\n{}{}{}",
                task("t001", "Ship the synthetic report", "3", true),
                task("t002", "Ship the synthetic summary", "0.5", false),
                task("t003", "Ship the synthetic note", "2", false)
            );
            let files: &'static [(&'static str, &'static str)] =
                Box::leak(Box::new([PLAIN, ZONE, ("work/tasks.yaml", &*tasks.leak())]));
            let id = Box::leak(format!("h2171-{field}-{name}").into_boxed_str());
            let h = home(id, &[], files);
            assert_same(&h, &["work", "focus"], true, value);
            assert_same(&h, &["day", "send"], true, value);
            assert_same(&h, &["day", "pm-grade"], true, value);
            assert_same(&h, &["day", "plan"], true, value);
        }
    }
}
