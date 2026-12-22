//! `day` commands in an encrypted home as `careerbrew init` leaves it:
//! empty source lists and the default settings.
mod common;
#[path = "common/oracle.rs"]
mod oracle;

use common::{strict, Home, Setup, Side};
use std::{fs, path::Path};

const NOW: &str = "2026-11-20T09:00:00";
const WORK: &str = "day/work-2026-11-20.json";
const PLAN: &str = "day/plan-2026-11-20.json";
const QUESTIONS: &str = r#"{"day":"2026-11-20","handled":{},"rows":[],"questions":[{"id":"q1","step":"/careerbrew","text":"is the page up?","recheck":"https://example.com/x","createdAt":"2026-11-20T08:00:00+00:00"}]}"#;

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

/// The files `careerbrew init` writes, sealed as it seals them.
/// The planner, and a second ask with a recheck, hand a seeded day to
/// Python: those cases seed none.
fn home(day_file: bool) -> Home {
    let h = oracle::prepare_setup(&Setup {
        id: "sealed-day",
        cli: &[],
        files: &[(
            "settings.yaml",
            "timezone: Etc/UTC\nladder: generic-swe\ntarget_level: senior\nbackup_targets: [~/Backups/careerbrew]\n",
        )],
    });
    let snap = h._dir.path().join("snap");
    let root = snap.join("data");
    let key = careerbrew_vault::synthetic::key_for_data(&root, &snap.join("home/backup.key"), true)
        .unwrap();
    for (file, text) in [
        ("day/calendars.yaml", "calendars: []\n"),
        ("mail.yaml", "accounts: []\n"),
        ("work/sources.yaml", "sources: []\n"),
        (
            if day_file { WORK } else { "day/calendars.yaml" },
            if day_file {
                QUESTIONS
            } else {
                "calendars: []\n"
            },
        ),
    ] {
        let path = root.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, careerbrew_vault::seal(&key, text.as_bytes()).unwrap()).unwrap();
    }
    h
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

fn sealed_texts(h: &Home) -> serde_json::Value {
    let key = fs::read_to_string(&h.key).unwrap();
    let mut files = Vec::new();
    tree(&h.data, &mut files);
    let root = h._dir.path().to_str().unwrap();
    files
        .into_iter()
        .filter(|(_, bytes)| {
            bytes.starts_with(careerbrew_vault::MAGIC) || bytes.starts_with(b"gAAAAA")
        })
        .map(|(path, bytes)| {
            let text = careerbrew_vault::open(Some(key.trim()), &bytes).unwrap();
            let rel = Path::new(&path).strip_prefix(&h.data).unwrap();
            let text = String::from_utf8(text).unwrap().replace(root, "<root>");
            (rel.display().to_string(), serde_json::Value::from(text))
        })
        .collect::<serde_json::Map<_, _>>()
        .into()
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

    // An abbreviated flag is Python's to read.
    assert_untouched(&home(false), &["day", "send", "--ye"], "a short flag");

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
fn start_home() -> Home {
    let mut h = home(true);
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
    // A ladder `init` does not write stays with Python.
    let other = home(true);
    apply(&other, &Change::Write(SETTINGS, "ladder: other\n"));
    assert_untouched(&other, &args, "another ladder");
    for (change, label) in [
        (
            Change::Write(SETTINGS, "target_level: staff\nwork_checkouts: []\n"),
            "another level",
        ),
        (
            Change::Write(SETTINGS, "backup_targets: [1]\nwork_checkouts: []\n"),
            "a backup folder that is not text",
        ),
        (Change::Cut(WORK), "a cut day file"),
    ] {
        let other = start_home();
        apply(&other, &change);
        assert_untouched(&other, &args, label);
    }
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
    let h = home(true);
    let args = ["day", "run"];
    let want = oracle::answer("day-run", oracle::start(&h, &args), || {
        oracle::result(&common::observe(&h, &args, &Side::Python))
    });
    let mut got = oracle::result(&common::observe(&h, &args, &Side::Native));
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

/// Every folder, and every file with its bytes, under the case's home.
fn tree(dir: &Path, out: &mut Vec<(String, Vec<u8>)>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let name = path.display().to_string();
        if path.is_dir() {
            out.push((name, Vec::new()));
            tree(&path, out);
        } else {
            out.push((name, fs::read(&path).unwrap()));
        }
    }
    out.sort();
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
    &[Change::Write(
        "work/sources.yaml",
        "sources:\n- kind: url\n  ref: https://example.com/s\n",
    )],
    &[Change::Write(SETTINGS, "ladder: other\n")],
    &[Change::Write(SETTINGS, "target_level: staff\n")],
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
/// event row and no key.
fn assert_untouched(h: &Home, args: &[&str], label: &str) {
    common::restore(h);
    let mut before = Vec::new();
    tree(&h.data, &mut before);
    let had_key = Path::new(&h.key).exists();
    common::assert_refused(h, args, label);
    let mut after = Vec::new();
    tree(&h.data, &mut after);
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

/// The `REFUSED` rows a command serves, because it does not read what the row
/// changes: there it must match Python.
fn never_reads(args: &[&str], row: usize) -> bool {
    match args[1] {
        // Calendars, mail, the level, the backup folders, the zone, the day file.
        "inbox" => matches!(row, 0 | 1 | 4 | 5 | 6 | 8),
        // The backup folders and the zone.
        "pm-grade" | "send" => matches!(row, 5 | 6),
        _ => false,
    }
}

fn unsupported_homes_are_left_alone() {
    for (n, changes) in REFUSED.iter().enumerate() {
        for (args, file) in commands() {
            let mut h = home(seeds_day(args, file));
            for change in *changes {
                apply(&h, change);
            }
            if never_reads(args, n) {
                common::native_checkout(&mut h);
                if matches!(changes, [Change::Cut(_)]) {
                    // The bytes of a cut file are new in each run, so they
                    // cannot sign the case. Without the alias the comparison
                    // never opens the file.
                    h.aliases.pop();
                    let key = format!("cut-{n}-{}", args[1]);
                    let want = oracle::answer(&key, serde_json::json!([NOW, args, file]), || {
                        oracle::result(&common::observe(&h, args, &Side::Python))
                    });
                    let got = oracle::result(&common::observe(&h, args, &Side::Native));
                    assert_eq!(got, want, "row {n}: {args:?}");
                } else {
                    oracle::assert_same(&h, args, true, file);
                }
            } else {
                assert_untouched(&h, args, &format!("row {n}"));
            }
        }
    }

    let args = [
        "day",
        "question",
        "add",
        "/careerbrew",
        "is the page up?",
        "--recheck",
        "https://example.com/x",
    ];
    assert_untouched(&home(true), &args, "the same ask again");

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
            // These read dates or one instant, not the work hours: they follow
            // Python here too.
            if matches!(args[1], "inbox" | "pm-grade" | "send")
                || matches!(args.get(2), Some(&"stamp") | Some(&"check-text"))
            {
                common::native_checkout(&mut h);
                oracle::assert_same(&h, args, true, now);
            } else {
                assert_untouched(&h, args, now);
            }
        }
    }
}
