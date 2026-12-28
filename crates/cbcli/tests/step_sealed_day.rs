//! `day` commands in an encrypted home as `careerbrew init` leaves it:
//! empty source lists and the default settings.
mod common;
#[path = "common/day_checkout.rs"]
mod day_checkout;
#[path = "common/oracle.rs"]
mod oracle;
#[path = "common/sealed_day.rs"]
mod sealed_day;

use common::{strict, Home, Side};
use sealed_day::{
    sealed_texts, sealed_texts_but, tree, QUESTIONS, STAFF_SETTINGS, URL_SOURCES, WORK,
};
use std::{fs, path::Path};

const NOW: &str = "2026-11-20T09:00:00";
const PLAN: &str = "day/plan-2026-11-20.json";

const CASES: &[(&[&str], &str)] = &[
    (&["day", "check"], WORK),
    (&["day", "check", "--json"], WORK),
    (
        &["day", "update", "/careerbrew", "--status", "running"],
        WORK,
    ),
    (&["day", "next"], PLAN),
    (&["day", "render"], WORK),
    (&["day", "plan"], PLAN),
    (&["day", "plan", "--date", "2026-11-23"], PLAN),
    (&["day", "question", "add", "/careerbrew", "q"], WORK),
    (&["day", "history"], PLAN),
    (&["day", "history", "--days", "30", "--json"], PLAN),
    (&["day", "inbox"], PLAN),
    (&["day", "pm-grade"], PLAN),
    (&["day", "pm-grade", "--json"], PLAN),
    (&["day", "pm-grade", "--record"], PLAN),
    (&["day", "send"], PLAN),
    (&["day", "send", "--via", "email"], PLAN),
    (
        &[
            "day",
            "question",
            "add",
            "/careerbrew",
            "approve the synthetic banner colour",
            "--recheck",
            "https://example.org/banner",
        ],
        WORK,
    ),
    (&["day", "question", "recheck"], WORK),
    (&["day", "question", "recheck", "--json"], WORK),
    (
        &[
            "day",
            "question",
            "stamp",
            "q1",
            "--evidence",
            "https://example.com/e",
        ],
        WORK,
    ),
    (&["day", "question", "check-text", "is the page up?"], WORK),
];

fn home(day_file: bool) -> Home {
    sealed_day::home(oracle::prepare_setup, day_file)
}

#[test]
fn day_commands_match_python_in_an_init_home() {
    strict(NOW);
    for (n, &(args, file)) in CASES.iter().enumerate() {
        let mut h = home(seeds_day(args, file));
        // `day inbox` serves only the checkout it was built from.
        common::native_checkout(&mut h);
        oracle::assert_same(&h, args, true, file);
        assert_sealed_texts(&h, args, &format!("text-{n}"));
    }
    later_page_matches_python();
    run_matches_python();
    full_page_matches_python();
    start_matches_python();
    review_cases();
    unsupported_homes_are_left_alone();
}

/// The shared comparison sees only the size of a sealed file. This opens each
/// one and compares its text with what Python wrote.
fn assert_sealed_texts(h: &Home, args: &[&str], key: &str) {
    let want = oracle::answer(key, oracle::start(h, args), || {
        common::observe(h, args, &Side::Python);
        sealed_texts(h)
    });
    common::observe(h, args, &Side::Native);
    assert_eq!(sealed_texts(h), want, "{args:?}: sealed text");
}

fn seeds_day(args: &[&str], file: &str) -> bool {
    file == WORK && !args.contains(&"--recheck")
}

/// Review points of the four day commands and the day page.
fn review_cases() {
    // A sent update: the preview never changes the mark.
    let mark = "day/pm-sent-2026-11-20.md";
    let h = home(false);
    apply(&h, &Change::Write(mark, "the sent update\n"));
    let sealed = fs::read(h._dir.path().join("snap/data").join(mark)).unwrap();
    oracle::compare_live(&h, &["day", "send"], false, "a sent mark");
    let send = ["day", "send"];
    let unchanged = |side: &Side| {
        common::observe(&h, &send, side);
        fs::read(h.data.join(mark)).unwrap() == sealed
    };
    let python = oracle::answer("sent-mark", oracle::start(&h, &send), || {
        unchanged(&Side::Python).into()
    });
    assert_eq!(python, true, "Python keeps the sent mark");
    assert!(unchanged(&Side::Native), "the sent mark");

    // An abbreviated flag means the same as in Python.
    oracle::assert_same(&home(false), &["day", "send", "--ye"], true, "a short flag");

    // A private term in the data path: the `page:` line is redacted.
    let h = home(false);
    apply(&h, &Change::Write("sensitive-terms.txt", "reports\n"));
    oracle::assert_same(&h, &["day", "plan"], true, PLAN);
    let printed = common::observe(&h, &["day", "plan"], &Side::Native).stdout;
    assert!(!printed.contains("out/reports"), "{printed}");

    // A page folder that cannot be written: refused before the plan file.
    let h = home(false);
    let folder = h._dir.path().join("snap/data/out/reports");
    fs::create_dir_all(&folder).unwrap();
    let mut mode = fs::metadata(&folder).unwrap().permissions();
    mode.set_readonly(true);
    fs::set_permissions(&folder, mode).unwrap();
    assert_untouched(&h, &["day", "plan"], "a read-only page folder");

    // A folder where the latest page belongs: `day render` leaves it alone.
    let h = home(true);
    let latest = h._dir.path().join("snap/data/out/reports/latest.html");
    fs::create_dir_all(&latest).unwrap();
    assert_untouched(&h, &["day", "render"], "an odd page folder");
}

/// An earlier page of the same second gives the next one a write number.
fn later_page_matches_python() {
    let h = home(false);
    let snap = h._dir.path().join("snap/data/out/reports");
    fs::create_dir_all(&snap).unwrap();
    let id = "day-plan-20261120-090000";
    let row = format!(r#"{{"at":"{NOW}+00:00","run":"day-plan","seq":3}}"#);
    fs::write(snap.join(format!("{id}.json")), row).unwrap();
    fs::write(snap.join(format!("{id}.html")), "old\n").unwrap();
    oracle::assert_same(&h, &["day", "plan"], true, PLAN);
    // A summary Python would order another way: refused before any write.
    let row = r#"{"at":"","run":"day-plan","seq":"3"}"#;
    fs::write(snap.join(format!("{id}.json")), row).unwrap();
    assert_untouched(&h, &["day", "plan"], "an odd run summary");
}

/// Every row kind, a slow step, both ask kinds and more than 12 next
/// actions: the page, its summary and the printed lines.
fn full_page_matches_python() {
    let h = home(true);
    for (file, text) in [
        (
            WORK,
            r#"{"day": "2026-11-20", "handled": {}, "rows": [{"step": "/careerbrew", "status": "done", "at": "2026-11-20T08:15:00+00:00", "seconds": 900, "summary": "synthetic <summary> & more", "link": "https://example.com/a"}, {"step": "/one", "status": "blocked", "needs_you": "approve the synthetic step", "next": "answer it", "seconds": 40}, {"step": "/two", "status": "failed", "error_class": "auth", "seconds": 3900}, {"step": "/three", "status": "failed"}, {"step": "/four", "status": "running", "needs_you": ""}, {"step": "/five", "status": "waiting", "retry": true}, {"step": "/six", "status": "waiting", "needs_you": "pick one"}], "questions": [{"id": "signin", "step": "/careerbrew", "text": "sign in", "createdAt": "2026-11-20T08:00:00+00:00"}, {"id": "q2", "step": "/one", "text": "which colour?", "options": ["red", "blue"], "pick": "red", "createdAt": "2026-11-19T08:00:00+00:00"}]}"#,
        ),
        (
            "day/work-2026-11-19.json",
            r#"{"day": "2026-11-19", "rows": [{"step": "/careerbrew", "status": "done", "seconds": 60}]}"#,
        ),
    ] {
        apply(&h, &Change::Write(file, text));
    }
    apply(&h, &Change::Write(SETTINGS, "timezone: Etc/UTC\nwork_steps: [/one, /two, /three, /four, /five, /six, /seven, /eight, /nine, /ten, /eleven, /twelve, /thirteen]\n"));
    oracle::assert_same(&h, &["day", "render"], true, "full page");
}

/// A home `day start` serves. The trap rows name this machine's shell
/// tools. Fake them, so an answer recorded on macOS holds on Linux. The rest
/// of the path stays the suite's own, which the signature writes as
/// `<tools>`.
fn start_checkout() -> Home {
    let mut h = home(true);
    let checkout = day_checkout::isolated(&h, &common::repo());
    common::with_env(&mut h, "CAREERBREW_NATIVE_REPO", checkout.to_str().unwrap());
    // The Python recorder uses its pinned tree. The temporary native path
    // is not a new input to the recorded command.
    h.unrecorded.push("CAREERBREW_NATIVE_REPO");
    h
}

fn start_home() -> Home {
    let mut h = start_checkout();
    let gnu = "echo 'sed (GNU sed) 4.9'";
    common::fake_tools(
        &mut h,
        &[
            ("sed", gnu),
            ("bash", "echo 5"),
            ("python3", "exit 0"),
            // `command -v python3` runs in `sh`, which the replay path lacks.
            ("sh", "exec /bin/sh \"$@\""),
        ],
    );
    common::with_env(&mut h, "SHELL", "/bin/zsh");
    let settings =
        "timezone: Etc/UTC\nladder: generic-swe\ntarget_level: senior\nwork_checkouts: []\n";
    apply(&h, &Change::Write(SETTINGS, settings));
    h
}

/// `day start` names the checkout that holds the shell traps: the recording
/// runs from a copy of the tree, so only that folder is masked. No checkout is
/// refreshed, because the copy has no Git folder.
fn start_matches_python() {
    let h = start_home();
    let args = ["day", "start"];
    let want = oracle::answer("day-start", oracle::start(&h, &args), || {
        without_checkout(oracle::result(&common::observe(&h, &args, &Side::Python)))
    });
    let got = oracle::result(&common::observe(&h, &args, &Side::Native));
    assert_eq!(without_checkout(got), want, "{args:?}");
    assert_sealed_texts(&h, &args, "text-start");
    // Neither the promotion target nor the backup destination determines startup steps.
    for (other, settings, base) in [
        (start_checkout(), "ladder: other\n", "{}\n"),
        (
            start_home(),
            "target_level: staff\nwork_checkouts: []\n",
            "work_checkouts: []\n",
        ),
        (
            start_home(),
            "backup_targets: [1]\nwork_checkouts: []\n",
            "work_checkouts: []\n",
        ),
    ] {
        let run = |text| {
            apply(&other, &Change::Write(SETTINGS, text));
            let mut got = common::observe(&other, &args, &Side::Native);
            assert_eq!(got.code, Some(0), "{got:?}");
            got.files.retain(|f| !f.starts_with("settings.yaml "));
            without_checkout(oracle::result(&got))
        };
        assert_eq!(run(settings), run(base));
    }
    let other = start_home();
    apply(&other, &Change::Cut(WORK));
    assert_untouched(&other, &args, "a cut day file");
}

fn without_checkout(mut result: serde_json::Value) -> serde_json::Value {
    let masked: String = result["stdout"]
        .as_str()
        .unwrap()
        .split_inclusive('\n')
        .map(|line| match (line.find("first: "), line.find("/skills/")) {
            (Some(from), Some(to)) => format!("{}<repo>{}", &line[..from + 7], &line[to..]),
            _ => line.to_owned(),
        })
        .collect();
    result["stdout"] = masked.into();
    result
}

/// `day run` ends each step row with the commit of the checkout that holds
/// the step. The recording runs from a tree with no Git folder, so only that
/// tag is masked.
fn run_matches_python() {
    assert_run_same(&home(true), &["day", "run"], "day-run");
}

fn assert_run_same(h: &Home, args: &[&str], key: &str) {
    let want = oracle::answer(key, oracle::start(h, args), || {
        oracle::result(&common::observe(h, args, &Side::Python))
    });
    let mut got = oracle::result(&common::observe(h, args, &Side::Native));
    let masked: String = got["stdout"]
        .as_str()
        .unwrap()
        .split_inclusive('\n')
        .map(without_commit)
        .collect();
    got["stdout"] = masked.into();
    assert_eq!(got, want, "{args:?}");
}

fn without_commit(line: &str) -> String {
    let body = line.trim_end_matches('\n');
    if let Some((head, tail)) = body.rsplit_once("  [") {
        if let Some(commit) = tail.strip_suffix(']') {
            if commit.len() == 8 && commit.bytes().all(|b| b.is_ascii_hexdigit()) {
                return format!("{head}{}", &line[body.len()..]);
            }
        }
    }
    line.to_owned()
}

enum Change {
    /// Replace a file of the data root; sealed unless it is the settings.
    Write(&'static str, &'static str),
    /// Cut a sealed file short.
    Cut(&'static str),
    NoKey,
    WrongKey,
}

const SETTINGS: &str = "settings.yaml";
const PARIS: &str = "timezone: Europe/Paris\nladder: generic-swe\n";
const OTHER_KEY: &str = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=";

const REFUSED: &[&[Change]] = &[
    &[Change::Write(
        "day/calendars.yaml",
        "calendars:\n- name: synthetic\n",
    )],
    &[Change::Write("mail.yaml", "accounts:\n- name: synthetic\n")],
    &[Change::Write("work/sources.yaml", URL_SOURCES)],
    &[Change::Write(SETTINGS, "ladder: other\n")],
    &[Change::Write(SETTINGS, STAFF_SETTINGS)],
    &[Change::Write(SETTINGS, "backup_targets: [1]\n")],
    &[Change::Write(SETTINGS, PARIS)],
    &[
        Change::Write(
            "plugins.lock.json",
            r#"{"plugins":{"sample":{"version":"1"}}}"#,
        ),
        Change::Write(
            "plugins/sample/ladders/generic-swe.yaml",
            "levels: [senior]\n",
        ),
    ],
    &[Change::Cut(WORK)],
    &[Change::NoKey],
    &[Change::WrongKey],
];

fn apply(h: &Home, change: &Change) {
    let snap = h._dir.path().join("snap");
    let key = snap.join("home/backup.key");
    match change {
        Change::Write(file, text) => {
            let bytes = if *file == SETTINGS || file.starts_with("plugins/") {
                text.as_bytes().to_vec()
            } else {
                let key = fs::read_to_string(&key).unwrap();
                careerbrew_vault::seal(key.trim(), text.as_bytes()).unwrap()
            };
            let path = snap.join("data").join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, bytes).unwrap();
        }
        Change::Cut(file) => {
            let key = fs::read_to_string(&key).unwrap();
            let bytes = careerbrew_vault::seal(key.trim(), QUESTIONS.as_bytes()).unwrap();
            let path = snap.join("data").join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, &bytes[..bytes.len() / 2]).unwrap();
        }
        Change::NoKey => fs::remove_file(key).unwrap(),
        Change::WrongKey => fs::write(key, OTHER_KEY).unwrap(),
    }
}

/// The native binary exits 64 and changes nothing: no folder, no file, no
/// event row and no key. A refusal that names its cause may log its error.
fn assert_untouched(h: &Home, args: &[&str], label: &str) {
    common::restore(h);
    let mut before = Vec::new();
    tree(&h.data, &mut before);
    let had_key = Path::new(&h.key).exists();
    common::assert_refused(h, args, label);
    let mut after = Vec::new();
    tree(&h.data, &mut after);
    if common::named_refusal(&common::observe(h, args, &Side::Native)) {
        let logs = h.data.join("logs");
        for rows in [&mut before, &mut after] {
            rows.retain(|(name, _)| !Path::new(name).starts_with(&logs));
        }
    }
    assert!(before == after, "{label}: {args:?} wrote");
    assert_eq!(
        Path::new(&h.key).exists(),
        had_key,
        "{label}: {args:?} made a key"
    );
}

fn commands() -> impl Iterator<Item = (&'static [&'static str], &'static str)> {
    let run: (&'static [&'static str], &'static str) = (&["day", "run"], WORK);
    CASES.iter().copied().chain([run])
}

/// The recorded rows a command serves, because what the row changes does not
/// change its answer: there it must match Python. Every other pair hands over,
/// so a pair that starts or stops being served fails the test.
fn never_reads(args: &[&str], row: usize) -> bool {
    // No day command reads the mail accounts (#2168).
    if row == 1 {
        return true;
    }
    // These open no sealed file of this home, so its key (9, 10) is not needed.
    if matches!(row, 9 | 10) {
        return args[1] == "history" || args.contains(&"--recheck");
    }
    match args[1] {
        // Calendars (0), a source that holds no tickets (2), the level (4),
        // the backup folders (5), the zone (6), the day file (8).
        "inbox" => matches!(row, 0 | 2 | 4 | 5 | 6 | 8),
        // The ticket source, the level, the backup folders and the zone.
        "pm-grade" | "send" => matches!(row, 2 | 4 | 5 | 6),
        // Only the day plan reads calendars, so `day next` and `day plan`
        // alone hand over there.
        "check" | "update" | "render" | "history" | "question" | "run" => matches!(row, 0 | 2),
        // Another ladder (3) and another level (4) are settings `day next` and
        // `day plan` accept in a home in daily use (#2142). They look at no
        // ticket source (2) and no day file (8).
        "next" | "plan" => matches!(row, 2..=4 | 8),
        _ => false,
    }
}

// Previously handed over and therefore absent from the recorded cases.
fn serves_setting(args: &[&str], row: usize) -> bool {
    matches!(row, 3..=5) || row == 6 && args[1] == "question"
}

fn check_setting(h: &Home, args: &[&str], row: usize) {
    let read = || {
        let mut got = common::observe(h, args, &Side::Native);
        got.files.retain(|line| !line.starts_with("settings.yaml "));
        (oracle::result(&got), sealed_texts(h))
    };
    let got = read();
    assert_ne!(got.0["code"], 64);
    if row == 3 && args[1] == "inbox" {
        // The installed default would propose a promotion task.
        assert_eq!(got.0["code"], 0);
        assert_eq!(got.0["stdout"], "nothing to decide or answer\n");
        let inbox: serde_json::Value =
            serde_json::from_str(got.1["day/inbox.json"].as_str().unwrap()).unwrap();
        assert_eq!(inbox, serde_json::json!({"items":[]}));
        return;
    }
    if row == 3 && args[1] == "pm-grade" {
        assert_eq!(got.0["code"], 2);
        assert_eq!(
            got.0["stdout"],
            "error: unknown ladder other; have ['generic-swe'] (breaks US-88)\n"
        );
        assert!(h.data.join("day/log-2026-11-20.md").exists());
        return;
    }
    let control = match (row, args[1]) {
        (3, "send") => "ladder: absent\n",
        (6, _) => "timezone: Europe/Paris\n",
        _ => "{}\n",
    };
    apply(h, &Change::Write(SETTINGS, control));
    assert_eq!(got, read(), "row {row}: {args:?}");
}

/// On the day of a clock change these read dates or one instant, not the
/// work hours: they follow Python there too.
fn served_on_a_clock_change(args: &[&str]) -> bool {
    matches!(args[1], "inbox" | "pm-grade" | "send")
        || matches!(args.get(2), Some(&"stamp") | Some(&"check-text"))
}

// Grading and sending read the calendar before the saved work record.
fn damaged_pm_input(args: &[&str], changes: &[Change]) -> Option<(&'static str, &'static str)> {
    if !matches!(args[1], "pm-grade" | "send") {
        return None;
    }
    match changes {
        [Change::Cut(WORK)] => Some((WORK, "work")),
        [Change::NoKey | Change::WrongKey] => Some(("day/calendars.yaml", "calendars")),
        _ => None,
    }
}

/// Notes a pair whose native run is served or handed over against the list.
fn note_pair(h: &mut Home, args: &[&str], served: bool, label: &str, wrong: &mut Vec<String>) {
    common::restore(h);
    // Without the aliases the look at the files opens no sealed one, which a
    // cut file or another key would stop.
    let aliases = std::mem::take(&mut h.aliases);
    let got = common::observe_current(h, args, &Side::Native);
    h.aliases = aliases;
    let handed_over = got.code == Some(64) || common::named_refusal(&got);
    if handed_over == served {
        wrong.push(format!("{label} {args:?}: native exit {:?}", got.code));
    }
}

/// Every command in every home, before any comparison: one run names each
/// pair that started or stopped being served.
fn assert_served_list() {
    let mut wrong = Vec::new();
    for (n, changes) in REFUSED.iter().enumerate() {
        for (args, file) in commands() {
            let mut h = home(seeds_day(args, file));
            for change in *changes {
                apply(&h, change);
            }
            common::native_checkout(&mut h);
            let label = format!("row {n}");
            if let Some((file, key)) = damaged_pm_input(args, changes) {
                common::restore(&h);
                let before = fs::read(&h.key).ok();
                common::assert_damage(&h, args, &format!("error: {file}, item 1, key {key}: invalid {key} (fix: restore it from a backup). Nothing was changed."));
                assert_eq!(fs::read(&h.key).ok(), before);
            } else {
                note_pair(
                    &mut h,
                    args,
                    never_reads(args, n) || serves_setting(args, n),
                    &label,
                    &mut wrong,
                );
            }
        }
    }
    strict("2026-10-25T09:00:00");
    for (args, _) in commands() {
        let mut h = home(false);
        std::env::set_var("CAREERBREW_TEST_ZONE", "Europe/Paris");
        apply(&h, &Change::Write(SETTINGS, PARIS));
        common::native_checkout(&mut h);
        let served = served_on_a_clock_change(args);
        note_pair(&mut h, args, served, "clock change", &mut wrong);
    }
    std::env::remove_var("CAREERBREW_TEST_ZONE");
    strict(NOW);
    assert!(
        wrong.is_empty(),
        "served pairs differ from the list:\n{}",
        wrong.join("\n")
    );
}

fn unsupported_homes_are_left_alone() {
    assert_served_list();
    for (n, changes) in REFUSED.iter().enumerate() {
        for (c, (args, file)) in commands().enumerate() {
            let mut h = home(seeds_day(args, file));
            for change in *changes {
                apply(&h, change);
            }
            if never_reads(args, n) {
                common::native_checkout(&mut h);
                if matches!(changes, [Change::Cut(_) | Change::NoKey | Change::WrongKey]) {
                    // The bytes of a cut file are new in each run, so they
                    // cannot sign the case. Without the alias the comparison
                    // never opens a file that the key does not open.
                    h.aliases.pop();
                    let key = match changes {
                        [Change::Cut(_)] if args.contains(&"--date") => format!("cut-{n}-{c}"),
                        [Change::Cut(_)] => format!("cut-{n}-{}", args[1]),
                        _ => format!("key-{n}-{c}"),
                    };
                    let want = oracle::answer(&key, serde_json::json!([NOW, args, file]), || {
                        oracle::result(&common::observe(&h, args, &Side::Python))
                    });
                    let got = oracle::result(&common::observe(&h, args, &Side::Native));
                    assert_eq!(got, want, "row {n}: {args:?}");
                    // The plan file is sealed: compare its text too.
                    if let [Change::Cut(cut)] = changes {
                        if matches!(args[1], "next" | "plan") {
                            let signed = serde_json::json!([NOW, args, file]);
                            let want = oracle::answer(&format!("{key}-text"), signed, || {
                                common::observe(&h, args, &Side::Python);
                                sealed_texts_but(&h, cut)
                            });
                            common::observe(&h, args, &Side::Native);
                            assert_eq!(sealed_texts_but(&h, cut), want, "row {n}: {args:?}");
                        }
                    }
                } else if args == ["day", "run"] {
                    assert_run_same(&h, args, &format!("run-{n}"));
                } else {
                    oracle::assert_same(&h, args, true, file);
                    // The plan file is sealed: compare its text too.
                    if matches!(args[1], "next" | "plan") {
                        assert_sealed_texts(&h, args, &format!("row-{n}-{c}"));
                    }
                }
            } else if serves_setting(args, n) {
                common::native_checkout(&mut h);
                check_setting(&h, args, n);
            } else if damaged_pm_input(args, changes).is_none() {
                assert_untouched(&h, args, &format!("row {n}"));
            }
        }
    }

    // Any installed plugin keeps these on Python.
    for &(args, _) in CASES {
        if matches!(args[1], "history" | "inbox" | "pm-grade" | "send") {
            let h = home(false);
            let lock = r#"{"plugins":{"sample":{"version":"1"}}}"#;
            apply(&h, &Change::Write("plugins.lock.json", lock));
            apply(
                &h,
                &Change::Write("plugins/sample/plugin.yaml", "name: sample\n"),
            );
            assert_untouched(&h, args, "a plugin lock");
        }
    }

    // A zone with a clock change: served on a plain day, refused on the day
    // the offset changes.
    strict("2026-10-24T09:00:00");
    for (n, (args, _)) in commands().enumerate() {
        let mut h = home(false);
        common::native_checkout(&mut h);
        std::env::set_var("CAREERBREW_TEST_ZONE", "Europe/Paris");
        apply(&h, &Change::Write(SETTINGS, PARIS));
        // This needs a clock in UTC.
        let utc_only = args.contains(&"--date");
        // The commit tag of `day run` differs in a recording.
        if args != ["day", "run"] {
            oracle::assert_same(&h, args, !utc_only, "paris");
            if !utc_only {
                assert_sealed_texts(&h, args, &format!("paris-{n}"));
            }
        }
    }
    {
        let now = "2026-10-25T09:00:00";
        strict(now);
        for (args, _) in commands() {
            let mut h = home(false);
            std::env::set_var("CAREERBREW_TEST_ZONE", "Europe/Paris");
            apply(&h, &Change::Write(SETTINGS, PARIS));
            if served_on_a_clock_change(args) {
                common::native_checkout(&mut h);
                oracle::assert_same(&h, args, true, now);
            } else {
                assert_untouched(&h, args, now);
            }
        }
    }
}
