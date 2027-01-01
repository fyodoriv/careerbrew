//! Rust against recorded Python on damaged copies of each input file (#2073).
//! One test per command, so nextest runs the commands side by side.
//! The command tests are ignored: only the `broken-inputs` jobs run them, on
//! Linux, because `known.csv` holds Linux results.
//! A known difference is a row of `broken_inputs/known.csv` with its issue.
mod common;
#[path = "common/damage.rs"]
mod damage;
#[path = "python_need/home.rs"]
mod home;
#[path = "python_need/used.rs"]
mod used;

use careerbrew_vault::{store::Store, synthetic::key_for_data};
use common::Home;
use damage::{Case, Difference};
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;
use wait_timeout::ChildExt;

const NOW: &str = "2026-12-03T10:00:00";

/// Used-home commands that start the web app or the watch loop, which do not
/// end.
const SERVERS: &[&str] = &["open", "notify.open", "start", "watcher"];

const OPEN_QUESTION: &str = r#"{"day": "2026-12-03", "handled": {}, "questions": [{"closed": "", "closedAt": "", "createdAt": "2026-12-03T10:00:00-05:00", "id": "q-missing", "options": [], "pick": "", "recheck": "https://example.invalid/check", "source": "agent", "step": "/careerbrew", "text": "Synthetic question"}], "rows": []}"#;

/// `OPEN_QUESTION` with a live stamp of the pinned time.
const STAMPED_QUESTION: &str = r#"{"day": "2026-12-03", "handled": {}, "questions": [{"closed": "", "closedAt": "", "createdAt": "2026-12-03T10:00:00-05:00", "checkedAt": "2026-12-03T10:00:00-05:00", "evidence": "https://example.invalid/evidence/1", "id": "q-missing", "options": [], "pick": "", "recheck": "https://example.invalid/check", "source": "agent", "step": "/careerbrew", "text": "Synthetic question"}], "rows": []}"#;

/// The commands, each in the used home. Add a command here when its used-home
/// row in `config/handover-ledger.csv` turns `done`.
const CASES: &[Case] = &[
    Case {
        name: "signals",
        args: &["signals"],
        files: &[],
        only: "",
    },
    Case {
        name: "work.feed.pull",
        args: &["work", "feed", "pull"],
        files: &[],
        only: "",
    },
    Case {
        name: "cards.grade",
        args: &["cards", "grade", "mine-085dc80f98", "good"],
        files: &[],
        only: "",
    },
    Case {
        name: "cards.review",
        args: &["cards", "review", "--count", "3"],
        files: &[],
        only: "",
    },
    Case {
        name: "draft.fit",
        args: &[
            "draft",
            "fit",
            "--thread",
            "{home}/thread.json",
            "--draft",
            "{home}/draft.txt",
        ],
        files: &[],
        only: "",
    },
    Case {
        name: "learn.list",
        args: &["learn", "list"],
        files: &[],
        only: "",
    },
    Case {
        name: "work.feed.transcript",
        args: &["work", "feed", "transcript", "{home}/session.jsonl"],
        files: &[],
        only: "",
    },
    Case {
        name: "work.live.status",
        args: &["work", "live", "status"],
        files: &[],
        only: "",
    },
    Case {
        name: "work.proofs.save",
        args: &["work", "proofs", "save", "--file", "{home}/proofs.json"],
        files: &[],
        only: "",
    },
    Case {
        name: "checkup",
        args: &["checkup"],
        // Evidence cache keys include the Git source path. Resolve the
        // same fixture from the command's working directory in every run.
        files: &[(
            "work/sources.yaml",
            "sources:\n- {kind: git, path: sample-repo, authors: [sample@example.invalid]}\n",
        )],
        only: "",
    },
    Case {
        name: "work.focus",
        args: &["work", "focus"],
        files: &[],
        only: "",
    },
    Case {
        name: "day.pm-grade",
        args: &["day", "pm-grade"],
        files: &[],
        only: "",
    },
    Case {
        name: "day.send",
        args: &["day", "send"],
        files: &[],
        only: "",
    },
    Case {
        name: "day.inbox",
        args: &["day", "inbox"],
        files: &[],
        only: "",
    },
    Case {
        name: "day.history",
        args: &["day", "history"],
        files: &[],
        only: "",
    },
    Case {
        name: "day.question.add",
        args: &[
            "day",
            "question",
            "add",
            "/careerbrew",
            "q",
            "--recheck",
            "https://example.invalid/check",
        ],
        files: &[],
        only: "",
    },
    Case {
        name: "day.question.check-text",
        args: &["day", "question", "check-text", "Synthetic question"],
        // The used home's recheck is a command the test home cannot start.
        files: &[("day/work-2026-12-03.json", STAMPED_QUESTION)],
        only: "",
    },
    Case {
        name: "day.question.recheck",
        args: &["day", "question", "recheck"],
        files: &[],
        only: "",
    },
    Case {
        name: "day.question.stamp",
        args: &[
            "day",
            "question",
            "stamp",
            "q-missing",
            "--evidence",
            "https://example.invalid/evidence/1",
        ],
        // A stamp needs an open question with an HTTPS recheck.
        files: &[("day/work-2026-12-03.json", OPEN_QUESTION)],
        only: "",
    },
    Case {
        name: "day.render",
        args: &["day", "render"],
        files: &[],
        only: "",
    },
    Case {
        name: "day.update",
        args: &["day", "update", "/careerbrew", "--status", "running"],
        files: &[],
        only: "",
    },
    Case {
        name: "day.check",
        args: &["day", "check"],
        files: &[],
        only: "",
    },
    Case {
        name: "day.next",
        args: &["day", "next"],
        files: &[],
        only: "",
    },
    Case {
        name: "day.plan",
        args: &["day", "plan"],
        files: &[],
        only: "",
    },
    Case {
        name: "day.log",
        args: &["day", "log"],
        files: &[],
        only: "",
    },
    Case {
        name: "day.run",
        args: &["day", "run"],
        files: &[],
        only: "",
    },
    Case {
        name: "day.start",
        args: &["day", "start"],
        files: &[],
        only: "",
    },
    Case {
        name: "day.end",
        args: &["day", "end"],
        files: &[],
        only: "",
    },
    Case {
        name: "indie.run",
        args: &["indie", "run"],
        files: &[],
        only: "",
    },
    // The form of `start` that ends (#2694).
    Case {
        name: "start",
        args: &["start", "--no-refresh", "--no-web", "--no-watch"],
        files: &[],
        only: "",
    },
];

const GOALS: &str = "long_term: []\nqueue:\n- {id: g, kind: interview, title: Synthetic loop, date: '2026-12-10'}\nhistory: []\n";
const WATCH: &str = r#"{"state": "off", "version": 2}"#;
const SOURCES: &str =
    "sources:\n- {name: chat, kind: chat, adapter: file, inbox: /dev/null, required: true}\n";
/// Bound to `SOURCES`: `identity` is the digest of it and of the default
/// settings. Unbound, Python shows none of the saved times.
const RECEIPT: &str = r#"{"cycles": 1, "identity": "f4db0c7c14d541e6f4f9cda4514aa06434726c8a822bf67ce3dd2dc639a1c365", "required": ["chat"], "stored": ["chat"], "status": "ok", "checked_at": "2026-12-03T14:55:00+00:00", "acquired": {"chat": "2026-12-03T14:55:00+00:00"}}"#;

/// Commands that showed a fault in a past review, with the file of the fault.
const PAST: &[Case] = &[
    Case {
        name: "day.check goal date",
        args: &["day", "check"],
        files: &[("goals.yaml", GOALS)],
        only: "goals.yaml",
    },
    Case {
        name: "changes",
        args: &["changes", "--fetch"],
        // `home_of` records the baseline with the command itself.
        files: &[],
        only: "changes/snapshot.json",
    },
    Case {
        name: "day.watch",
        args: &["day", "watch", "status"],
        files: &[("day/watch.json", WATCH)],
        only: "day/watch.json",
    },
    Case {
        name: "work.live.status receipt",
        args: &["work", "live", "status"],
        files: &[
            ("work/live-sources.yaml", SOURCES),
            ("work/feed/direct-cycle.json", RECEIPT),
        ],
        only: "work/feed/direct-cycle.json",
    },
];

/// The files the arguments name, written into the home folder.
const INPUTS: &[(&str, &str)] = &[
    (
        "thread.json",
        r#"{"messages": [{"ts": "1", "text": "Could you rename the flag?", "mine": false}]}"#,
    ),
    ("draft.txt", "Could you rename it before we merge?\n"),
    (
        "session.jsonl",
        include_str!("../../../tests/fixtures/transcripts/feed-cycle.jsonl"),
    ),
    (
        "proofs.json",
        r#"[{"claim":"Built a test suite!","project":"Sample","date":"2026-11-19","status":"merged","role":"led","verdict":"pass","round":2}]"#,
    ),
];

fn fill_used(h: &Home) {
    used::fill(h);
    // A background git maintenance run holds lock files while the home is
    // copied.
    for key in ["maintenance.auto", "gc.auto"] {
        let off = if key == "gc.auto" { "0" } else { "false" };
        let done = std::process::Command::new("git")
            .arg("-C")
            .arg(h.home.join("sample-repo"))
            .args(["config", key, off])
            .status()
            .unwrap();
        assert!(done.success(), "git config {key}");
    }
    for (name, text) in INPUTS {
        std::fs::write(h.home.join(name), text).unwrap();
    }
}

/// The home of one case. These cases show their fault only in a home without
/// the used records.
const PLAIN: &[&str] = &["day.check goal date", "changes", "work.live.status receipt"];

fn home_of(case: &Case) -> Home {
    let mut h = home_with(case.files, !PLAIN.contains(&case.name));
    h.fixture = case.name.into();
    if matches!(case.name, "day.run" | "day.start") {
        // The pinned archive has no Git checkout or remote to refresh.
        common::fake_tools(&mut h, &[("git", "exit 128")]);
    }
    if case.name == "checkup" {
        // Scan the synthetic Git index, with no web build, as in the archive.
        let repo = h.home.join("sample-repo");
        common::with_env(&mut h, "CAREERBREW_NATIVE_REPO", repo.to_str().unwrap());
    }
    if case.name == "work.proofs.save" {
        // The old writer treated the seeded p1 as separate from the proof
        // it saved. Give p1 a distinct key now that the writer matches keys.
        let keys = |create| key_for_data(&h.data, Path::new(&h.key), create);
        let store = Store::new(&h.data, true, &keys);
        let path = h.data.join(damage::PROOF_STORE);
        let original = store.read_text(&path, None, false).unwrap().unwrap();
        let fixture = original.replace(damage::RECORDED_PROOF_KEY, damage::SEED_PROOF_KEY);
        assert_ne!(fixture, original);
        store.write_text(&path, &fixture).unwrap();
        save_snapshot(&h);
    }
    if case.name == "changes" {
        // An empty snapshot makes every ladder new, and that hands over.
        let done = common::observe(&h, &["changes"], &common::Side::Native);
        assert_eq!(done.code, Some(0), "no baseline: {}", done.stdout);
        let _ = std::fs::remove_file(h.data.join("logs/events.jsonl"));
        save_snapshot(&h);
    }
    h
}

/// Makes the live home the one that each damaged copy starts from.
fn save_snapshot(h: &Home) {
    let live = h.home.parent().unwrap();
    let snap = live.with_file_name("snap");
    std::fs::remove_dir_all(&snap).unwrap();
    common::copy_tree(live, &snap);
}

fn home_with(files: &[(&str, &str)], used: bool) -> Home {
    let mut h = home::snapshot(false);
    if used {
        fill_used(&h);
    }
    let keys = |create| key_for_data(&h.data, Path::new(&h.key), create);
    let store = Store::new(&h.data, true, &keys);
    for (name, text) in files {
        let path = h.data.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        store.write_text(&path, text).unwrap();
    }
    common::with_env(&mut h, "TZ", "America/New_York");
    common::with_env(&mut h, "GIT_ALLOW_PROTOCOL", "file");
    // The rows of `init` would count as a write of every command.
    let _ = std::fs::remove_file(h.data.join("logs/events.jsonl"));
    save_snapshot(&h);
    h
}

/// `command,file,damage,outcome,issue` rows. The outcome is part of the row,
/// so a known difference that turns into a write or a panic fails.
const KNOWN: &str = include_str!("broken_inputs/known.csv");

fn row(found: &Difference) -> String {
    format!(
        "{},{},{},{}",
        found.command, found.file, found.damage, found.outcome
    )
}

fn named(name: &str) -> &'static Case {
    CASES.iter().chain(PAST).find(|c| c.name == name).unwrap()
}

fn check(command: &str) {
    common::strict(NOW);
    let case = named(command);
    let started = std::time::Instant::now();
    let damage::Run { all, tried, found } = damage::run(case, 2, &|| home_of(case));
    println!(
        "{command}: {} damaged copies, {} differences, {:.0}s",
        tried.len(),
        found.len(),
        started.elapsed().as_secs_f64()
    );
    let known: Vec<&str> = KNOWN
        .lines()
        .skip(1)
        .filter(|line| line.split(',').next() == Some(command))
        .map(|line| line.rsplit_once(',').unwrap().0)
        .collect();
    let seen: Vec<String> = found.iter().map(row).collect();
    let new: Vec<String> = found
        .iter()
        .filter(|d| !known.contains(&row(d).as_str()))
        .map(Difference::row)
        .collect();
    let mistyped: Vec<&&str> = known
        .iter()
        .filter(|line| {
            let mut fields = line.split(',').skip(1);
            let (file, damage) = (fields.next().unwrap(), fields.next().unwrap());
            !all.iter().any(|(f, d)| f == file && d == damage)
        })
        .collect();
    assert!(
        mistyped.is_empty(),
        "known.csv rows that name no copy: {mistyped:?}"
    );
    let gone: Vec<&&str> = known
        .iter()
        .filter(|line| {
            let mut fields = line.split(',').skip(1);
            let (file, damage) = (fields.next().unwrap(), fields.next().unwrap());
            // Another shard may hold the copy.
            tried.iter().any(|(f, d)| f == file && d == damage) && !seen.iter().any(|s| s == *line)
        })
        .collect();
    // One message for both: one hosted run shows every row to change.
    assert!(
        new.is_empty() && gone.is_empty(),
        "new differences on damaged files:\n\
         | command | file | damage | outcome | Python | Rust |\n|---|---|---|---|---|---|\n{}\n\
         remove these known.csv rows: {gone:?}",
        new.join("\n")
    );
}

#[test]
fn every_known_row_names_a_command_and_an_issue() {
    for line in KNOWN.lines().skip(1) {
        let command = line.split(',').next().unwrap();
        let issue = line.rsplit(',').next().unwrap();
        assert!(
            CASES.iter().chain(PAST).any(|c| c.name == command),
            "known.csv: no command {command}"
        );
        assert!(
            issue
                .strip_prefix('#')
                .is_some_and(|n| n.parse::<u32>().is_ok()),
            "known.csv: a row needs an issue: {line}"
        );
    }
}

#[test]
#[cfg_attr(not(target_os = "linux"), ignore = "the damaged copies run on Linux")]
fn malformed_lapse_base_leaves_card_links_uncached() {
    common::strict(NOW);
    let grade = named("cards.grade");
    let meta = "tutor/card-meta.json";
    let cache = "tutor/public-links.json";

    let valid = home_with(&[(meta, r#"{"lapse_base":{"mine-085dc80f98":2}}"#)], true);
    assert!(!valid.data.join(cache).exists());
    let got = common::observe(&valid, grade.args, &common::Side::Native);
    assert_eq!(got.code, Some(0), "{}", got.stdout);
    assert!(got.stdout.contains("good; next review"));
    assert!(
        valid.data.join(cache).is_file(),
        "control must warm the cache"
    );

    let bad = home_with(
        &[(meta, r#"{"lapse_base":{"mine-085dc80f98":"bad"}}"#)],
        true,
    );
    assert!(!bad.data.join(cache).exists());
    let got = common::observe(&bad, grade.args, &common::Side::Native);
    assert_eq!(got.code, Some(64), "{}", got.stdout);
    assert!(
        !bad.data.join(cache).exists(),
        "refused grade wrote the link cache"
    );
}

#[test]
#[cfg_attr(not(target_os = "linux"), ignore = "the damaged copies run on Linux")]
fn damage_workers_build_homes_with_the_pinned_clock() {
    common::strict(NOW);
    let case = named("changes");
    let run = damage::run(case, 2, &|| {
        assert_eq!(common::pinned_now().as_deref(), Some(NOW));
        home_of(case)
    });
    assert!(run.found.is_empty());
}

#[test]
#[cfg_attr(not(target_os = "linux"), ignore = "the damaged copies run on Linux")]
fn fixed_saved_inputs_match_the_matrix() {
    check_saved_input("work.feed.pull", "plugins.lock.json");
}

#[test]
#[cfg_attr(not(target_os = "linux"), ignore = "the damaged copies run on Linux")]
fn saved_watch_matches_the_matrix() {
    check_saved_input("day.watch", "day/watch.json");
}

// #2694: even a clean turn differs from the recorded Python events and
// cycle statistics. Check the intentional native refusal before any write.
fn damaged_turn(file: &str, raw: &str, key: &str, problem: &str) {
    common::strict_here(NOW);
    let h = home_with(&[("day/watch.json", WATCH), (file, raw)], false);
    common::assert_damage(
        &h,
        &["day", "watch", "once"],
        &format!("error: {file}, item 1, key {key}: {problem} (fix: restore it from a backup). Nothing was changed."),
    );
}

#[test]
fn watch_once_checks_mail_cursor() {
    damaged_turn(
        "day/cursors.json",
        r#"{"mail":{"last_good":"29.11.2026"}}"#,
        "last_good",
        "last_good must be an ISO timestamp",
    );
}

#[test]
fn watch_once_checks_results() {
    damaged_turn(
        "day/2026-12-03.jsonl",
        "{}",
        "id",
        "missing or invalid result id",
    );
}

#[test]
fn watch_once_checks_notifications() {
    damaged_turn(
        "day/notifications.json",
        r#"{"items":[{"id":"x","key":"y","refs":[3]}]}"#,
        "refs",
        "invalid notification refs",
    );
}

#[test]
fn watch_once_checks_plan() {
    damaged_turn(
        "day/plan-2026-12-03.json",
        "{}",
        "schedule",
        "schedule must be a list",
    );
}

#[test]
#[cfg_attr(not(target_os = "linux"), ignore = "the damaged copies run on Linux")]
fn saved_calendars_match_the_matrix() {
    check_saved_input("start", "day/calendars.yaml");
}

#[test]
#[cfg_attr(not(target_os = "linux"), ignore = "the damaged copies run on Linux")]
fn saved_measures_match_the_matrix() {
    check_saved_input("indie.run", "indie/measures.jsonl");
}

#[test]
#[cfg_attr(not(target_os = "linux"), ignore = "the damaged copies run on Linux")]
fn saved_direct_cycle_matches_the_matrix() {
    check_saved_input("work.live.status", "work/feed/direct-cycle.json");
}

#[test]
#[cfg_attr(not(target_os = "linux"), ignore = "the damaged copies run on Linux")]
fn saved_direct_cycle_receipt_matches_the_matrix() {
    check_saved_input("work.live.status receipt", "work/feed/direct-cycle.json");
}

// #2217 intentional difference: refuse damaged records before saving
// even when the recorded run continued or wrote a partial log.
#[test]
#[cfg_attr(not(target_os = "linux"), ignore = "the damaged copies run on Linux")]
fn saved_plan_inputs_match_the_matrix() {
    check_saved_input("day.plan", "work/checks.yaml");
    check_saved_input("day.plan", "telemetry-hec.json");
    check_saved_input("day.plan", "day/plan-2026-12-03.json");
}

#[test]
#[cfg_attr(not(target_os = "linux"), ignore = "the damaged copies run on Linux")]
fn saved_report_inputs_match_the_matrix() {
    check_saved_input("day.pm-grade", "work/checks.yaml");
    check_saved_input("day.pm-grade", "day/plan-2026-12-03.json");
    check_saved_input("day.send", "work/checks.yaml");
    check_saved_input("day.send", "day/plan-2026-12-03.json");
}

#[test]
#[cfg_attr(not(target_os = "linux"), ignore = "the damaged copies run on Linux")]
fn saved_day_plans_match_the_matrix() {
    check_saved_input("day.log", "day/plan-2026-12-03.json");
    check_saved_input("day.end", "day/plan-2026-12-03.json");
    check_saved_input("start", "day/plan-2026-12-03.json");
}

#[test]
#[cfg_attr(not(target_os = "linux"), ignore = "the damaged copies run on Linux")]
fn saved_start_inputs_match_the_matrix() {
    check_saved_input("start", "day/log-2026-12-03.md");
    check_saved_input("start", "goals.yaml");
    check_saved_input("start", "work/evidence.jsonl");
}

fn check_saved_input(command: &str, file: &str) {
    common::strict(NOW);
    let case = named(command);
    let home = home_of(case);
    let found: Vec<_> = damage::differences_for_file(&home, case, file)
        .iter()
        .map(Difference::row)
        .collect();
    assert!(
        found.is_empty(),
        "saved input differences:\n{}",
        found.join("\n")
    );
}

/// The faults that reviews found by hand. A test double that ignores the file
/// must be caught for each.
#[test]
#[cfg_attr(not(target_os = "linux"), ignore = "the fault cases run on Linux")]
fn past_review_faults_are_found() {
    common::strict(NOW);
    // Every case runs before one message, so one hosted run shows them all.
    let mut missed = Vec::new();
    for (command, file, damage) in [
        (
            "day.check goal date",
            "goals.yaml",
            "queue[0].date: date with no quotes",
        ),
        ("day.watch", "day/watch.json", "version: text"),
        (
            "work.live.status receipt",
            "work/feed/direct-cycle.json",
            "checked_at: small z",
        ),
        (
            "work.proofs.save",
            "work/proofs/records.jsonl",
            "no read permission",
        ),
    ] {
        let case = named(command);
        missed.extend(damage::finds(&home_of(case), case, file, damage));
    }
    // Python reads `"pages": []` as no pages, so the right answer is the good
    // one: the suite fails any Rust that answers this copy in another way.
    let case = named("changes");
    let ignored = damage::finds(
        &home_of(case),
        case,
        "changes/snapshot.json",
        "pages: empty list",
    );
    assert!(
        ignored
            .as_ref()
            .is_some_and(|m| m.ends_with(damage::SAME_AS_GOOD)),
        "{ignored:?}"
    );
    assert!(missed.is_empty(), "{missed:#?}");
}

macro_rules! commands {
    ($($test:ident: $command:literal,)*) => {
        $(
            #[test]
            #[ignore = "nightly and part=broken-inputs: too slow for a pull request"]
            fn $test() {
                check($command);
            }
        )*
        const TESTED: &[&str] = &[$($command),*];
    };
}

commands! {
    signals: "signals",
    work_feed_pull: "work.feed.pull",
    cards_grade: "cards.grade",
    cards_review: "cards.review",
    draft_fit: "draft.fit",
    learn_list: "learn.list",
    work_feed_transcript: "work.feed.transcript",
    work_live_status: "work.live.status",
    work_proofs_save: "work.proofs.save",
    checkup: "checkup",
    work_focus: "work.focus",
    day_pm_grade: "day.pm-grade",
    day_send: "day.send",
    day_inbox: "day.inbox",
    day_history: "day.history",
    day_question_add: "day.question.add",
    day_question_check_text: "day.question.check-text",
    day_question_recheck: "day.question.recheck",
    day_question_stamp: "day.question.stamp",
    day_render: "day.render",
    day_update: "day.update",
    day_check: "day.check",
    day_next: "day.next",
    day_plan: "day.plan",
    day_log: "day.log",
    day_run: "day.run",
    day_start: "day.start",
    day_end: "day.end",
    indie_run: "indie.run",
    start_that_ends: "start",
    day_check_goal_date: "day.check goal date",
    changes: "changes",
    day_watch: "day.watch",
    work_live_status_receipt: "work.live.status receipt",
}

#[test]
fn every_done_used_home_row_is_covered() {
    let ledger =
        std::fs::read_to_string(common::repo().join("config/handover-ledger.csv")).unwrap();
    let listed: Vec<&str> = CASES.iter().map(|c| c.name).collect();
    let all: Vec<&str> = CASES.iter().chain(PAST).map(|c| c.name).collect();
    assert_eq!(all, TESTED, "a command of CASES or PAST has no test");
    let done: Vec<&str> = ledger
        .lines()
        .filter(|row| row.contains("(census home used)") && row.contains(",done,"))
        .flat_map(|row| row.split(',').next().unwrap().split(';'))
        .collect();
    assert!(!done.is_empty());
    for command in done {
        assert!(
            listed.contains(&command) || SERVERS.contains(&command),
            "add {command} to CASES in crates/cbcli/tests/broken_inputs.rs"
        );
    }
}

/// What one damaged file holds: text for the store, bytes, or a folder.
enum Damaged {
    Text(&'static str),
    NotUtf8,
    Folder,
}

/// What one turn left behind.
struct Turn {
    code: Option<i32>,
    err: String,
    /// Any saved file changed.
    changed: bool,
    /// The damaged file is as it was.
    kept: bool,
    cursors: serde_json::Value,
}

/// `day watch once` in a home where `file` is damaged, beside the `others`.
/// A turn that hangs fails here.
fn watch_once_damaged(file: &str, damage: &Damaged, others: &[(&str, &str)]) -> Turn {
    let text = match damage {
        Damaged::Text(text) => *text,
        _ => "",
    };
    let mut files = vec![("day/watch.json", WATCH)];
    files.extend_from_slice(others);
    files.retain(|(name, _)| *name != file);
    files.push((file, text));
    let h = home_with(&files, false);
    let path = h.data.join(file);
    match damage {
        Damaged::Text(_) => {}
        Damaged::NotUtf8 => std::fs::write(&path, [0xff, 0xfe]).unwrap(),
        Damaged::Folder => {
            std::fs::remove_file(&path).unwrap();
            std::fs::create_dir(&path).unwrap();
        }
    }
    let before = common::data_tree(&h.data);
    let saved = (path.is_dir(), std::fs::read(&path).ok());
    let mut child = common::native_command(&h, &["day", "watch", "once"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    if child
        .wait_timeout(Duration::from_secs(60))
        .unwrap()
        .is_none()
    {
        child.kill().unwrap();
        child.wait().unwrap();
        panic!("{file}: the turn did not end");
    }
    let out = child.wait_with_output().unwrap();
    let keys = |create| key_for_data(&h.data, Path::new(&h.key), create);
    let cursors = Store::new(&h.data, true, &keys)
        .read_text(&h.data.join("day/cursors.json"), None, false)
        .ok()
        .flatten()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default();
    Turn {
        code: out.status.code(),
        err: String::from_utf8(out.stderr).unwrap(),
        changed: common::data_tree(&h.data) != before,
        kept: (path.is_dir(), std::fs::read(&path).ok()) == saved,
        cursors,
    }
}

/// Cursors of sources that are all due.
const DUE: &str = r#"{"calendar": {"at": "2020-01-01T10:00:00", "ok": true}, "feed": {"at": "2020-01-01T10:00:00", "ok": true}, "mail": {"at": "2020-01-01T10:00:00", "ok": true, "last_good": "2020-01-01T10:00:00"}}"#;
const OLD: &str = "2020-01-01T10:00:00";

/// The source read its input and moved on.
fn moved(turn: &Turn, source: &str) -> bool {
    let cursor = &turn.cursors[source];
    cursor["ok"] == true && cursor["at"].as_str().is_some_and(|at| at != OLD)
}

/// The forms of a file that holds a mapping: cut off, wrong type, not UTF-8
/// and a folder in place of the file.
fn forms(cut: &'static str) -> [(&'static str, Damaged); 4] {
    [
        ("cut off", Damaged::Text(cut)),
        ("wrong type", Damaged::Text("3")),
        ("not UTF-8", Damaged::NotUtf8),
        ("a folder", Damaged::Folder),
    ]
}

// #2694: each file that one watch turn reads. The turn stops, names the file
// and the next step, and changes no saved file. Python gives a traceback or
// guesses here, so these are native answers.
#[test]
fn watch_once_names_each_damaged_file() {
    common::strict_here(NOW);
    const JSON: &str = r#"{"items": [{"id": "a"#;
    const YAML: &str = "items: [{id: \"a";
    let mut cases = Vec::new();
    for file in [
        "day/cursors.json",
        "day/inbox.json",
        "day/plan-2026-12-03.json",
        "day/signal-resets.json",
        "day/watch.json",
        "plugins.lock.json",
        "day/2026-12-03.jsonl",
        "metrics.jsonl",
        "work/evidence.jsonl",
        "work/feed/events.jsonl",
        "work/feed/originals.jsonl",
    ] {
        cases.extend(forms(JSON).map(|(form, damage)| (file, form, damage)));
    }
    for file in [
        "goals.yaml",
        "machine.yaml",
        "profile.yaml",
        "settings.yaml",
        "work/connectors.yaml",
        "work/feed-rules.yaml",
        "work/projects.yaml",
        "work/sources.yaml",
        "work/tasks.yaml",
        "work/team.yaml",
    ] {
        cases.extend(forms(YAML).map(|(form, damage)| (file, form, damage)));
    }
    // Any text is a term list.
    cases.push(("sensitive-terms.txt", "not UTF-8", Damaged::NotUtf8));
    cases.push(("sensitive-terms.txt", "a folder", Damaged::Folder));
    // A cut notification list is read as far as it goes (#2693).
    cases.push(("day/notifications.json", "wrong type", Damaged::Text("3")));
    cases.push(("day/notifications.json", "not UTF-8", Damaged::NotUtf8));
    cases.push(("day/notifications.json", "a folder", Damaged::Folder));
    // A turn only lists these. The loop record has its own test.
    for file in [
        "day/pm-resets.json",
        "day/work-2026-12-03.json",
        "work/checks.yaml",
    ] {
        cases.push((file, "a folder", Damaged::Folder));
    }
    let mut wrong = Vec::new();
    for (file, form, damage) in &cases {
        let Turn {
            code, err, changed, ..
        } = watch_once_damaged(file, damage, &[]);
        let named = err.starts_with(&format!("error: {file}"))
            && err.contains("(fix: ")
            && err.ends_with("Nothing was changed.\n");
        if code != Some(1) || !named || changed {
            wrong.push(format!(
                "{file}, {form}: {code:?} changed={changed} {err:?}"
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

// A damaged source list stops that source only. The others move on.
#[test]
fn watch_once_names_a_damaged_source_list() {
    common::strict_here(NOW);
    for (file, source) in [("day/calendars.yaml", "calendar"), ("mail.yaml", "mail")] {
        for (form, damage) in forms("accounts: [{id: \"a") {
            let turn = watch_once_damaged(file, &damage, &[("day/cursors.json", DUE)]);
            let case = format!("{file}, {form}: {} {}", turn.err, turn.cursors);
            assert_eq!(turn.code, Some(0), "{case}");
            assert_eq!(
                turn.err,
                format!("warning: {file} cannot be read, so this turn skipped it (fix: restore it from a backup).\n"),
                "{case}"
            );
            assert!(turn.kept, "{case}");
            assert_eq!(turn.cursors[source]["ok"], false, "{case}");
            if source == "mail" {
                assert_eq!(turn.cursors[source]["last_good"], OLD, "{case}");
            }
            assert!(moved(&turn, "feed"), "{case}");
        }
    }
}

// A source that is not due was not read, so its damage skipped nothing.
#[test]
fn watch_once_says_nothing_of_a_source_that_is_not_due() {
    common::strict_here(NOW);
    const FRESH: &str = r#"{"mail": {"at": "2999-01-01T00:00:00", "ok": true}}"#;
    let turn = watch_once_damaged(
        "mail.yaml",
        &Damaged::Text("accounts: [{id: \"a"),
        &[("day/cursors.json", FRESH)],
    );
    assert_eq!((turn.code, turn.err.as_str()), (Some(0), ""));
    assert_eq!(turn.cursors["mail"]["at"], "2999-01-01T00:00:00");
}

// A damaged loop record does not stop the rest of the turn.
#[test]
fn watch_once_warns_about_a_damaged_loop_record() {
    common::strict_here(NOW);
    for (form, damage) in forms("{\"loops\": [") {
        let turn = watch_once_damaged("day/loops.json", &damage, &[("day/cursors.json", DUE)]);
        let case = format!("{form}: {} {}", turn.err, turn.cursors);
        assert_eq!(turn.code, Some(0), "{case}");
        assert_eq!(
            turn.err,
            "warning: day/loops.json cannot be read, so this turn did not check the loop record (fix: restore it from a backup).\n",
            "{case}"
        );
        assert!(turn.kept, "{case}");
        assert!(moved(&turn, "feed"), "{case}");
    }
}

// Every turn reads the calendar list, also when the calendar is not due.
#[test]
fn watch_once_warns_about_a_calendar_list_that_is_not_due() {
    common::strict_here(NOW);
    const FRESH: &str = r#"{"calendar": {"at": "2999-01-01T00:00:00", "ok": true}}"#;
    let turn = watch_once_damaged(
        "day/calendars.yaml",
        &Damaged::Text("accounts: [{id: \"a"),
        &[("day/cursors.json", FRESH)],
    );
    assert_eq!(
        (turn.code, turn.err.as_str()),
        (Some(0), "warning: day/calendars.yaml cannot be read, so this turn skipped it (fix: restore it from a backup).\n")
    );
    assert_eq!(turn.cursors["calendar"]["at"], "2999-01-01T00:00:00");
}

// The watcher stays one process for many turns, so it says each cause once.
#[test]
fn the_watcher_logs_each_damaged_file_once() {
    common::strict_here(NOW);
    let damaged = "accounts: [{id: \"a";
    let h = home_with(
        &[
            ("day/watch.json", r#"{"state": "on", "version": 2}"#),
            ("day/calendars.yaml", damaged),
            ("mail.yaml", damaged),
            ("day/loops.json", "{\"loops\": ["),
        ],
        false,
    );
    let mut child = common::native_command(&h, &["__day-watch", "--interval=1", "--turns=2"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    if child
        .wait_timeout(Duration::from_secs(60))
        .unwrap()
        .is_none()
    {
        child.kill().unwrap();
        child.wait().unwrap();
        panic!("the watcher did not end");
    }
    let out = child.wait_with_output().unwrap();
    let log = String::from_utf8(out.stdout).unwrap();
    for file in ["day/calendars.yaml", "mail.yaml", "day/loops.json"] {
        let warned = log
            .lines()
            .filter(|line| line.starts_with(&format!("warning: {file} ")))
            .count();
        assert_eq!(warned, 1, "{file}: {log}");
    }
}

// These two are read only when a sent update is saved.
#[test]
fn watch_once_names_each_damaged_sent_input() {
    common::strict_here(NOW);
    const SENT: (&str, &str) = ("day/pm-sent-2026-12-03.md", "sample update\n");
    let mut wrong = Vec::new();
    for file in ["day/pm-edits.jsonl", "day/pm-resets.json"] {
        for (form, damage) in forms("{\"day\": \"2026") {
            let turn = watch_once_damaged(file, &damage, &[SENT]);
            let named = turn.err.starts_with(&format!("error: {file}"))
                && turn.err.contains("(fix: ")
                && turn.err.ends_with("Nothing was changed.\n");
            if turn.code != Some(1) || !named || turn.changed || !turn.kept {
                wrong.push(format!(
                    "{file}, {form}: {:?} changed={} {:?}",
                    turn.code, turn.changed, turn.err
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
