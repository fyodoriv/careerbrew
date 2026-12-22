//! The project and signal probes normally have nothing to update.
mod common;
#[path = "common/oracle.rs"]
mod oracle;

use common::{strict, Home, Setup, Side};
use std::fs;

const PROJECTS: &str = "work/projects.yaml";
const TEMPLATE: &str = "out/explain-guide.md";
const INBOX_RESET: &str = "day/signal-resets.json";
const PM_RESET: &str = "day/pm-resets.json";
const NOW: &str = "2026-11-20T09:00:00";

const CASES: &[(&[&str], &str)] = &[
    (&["work", "project", "next", "alpha", "t001"], PROJECTS),
    (
        &[
            "work",
            "project",
            "reference",
            "alpha",
            "https://example.com/synthetic",
        ],
        PROJECTS,
    ),
    (&["work", "project", "memory", "alpha", ""], PROJECTS),
    (
        &["work", "project", "set", "alpha", "--title", "New title"],
        PROJECTS,
    ),
    (&["work", "project", "explain", "guide"], TEMPLATE),
    (
        &["signals", "reset", "plugin", "plugin:sample"],
        INBOX_RESET,
    ),
    (&["signals", "reset", "cut", "Alpha"], PM_RESET),
];

fn home(sealed: bool, terms: bool) -> Home {
    let h = oracle::prepare_setup(&Setup {
        id: "sealed-projects",
        cli: &[],
        files: &[("settings.yaml", "timezone: Etc/UTC\n")],
    });
    let snap = h._dir.path().join("snap");
    let root = snap.join("data");
    let key = if sealed {
        Some(
            careerbrew_vault::synthetic::key_for_data(&root, &snap.join("home/backup.key"), true)
                .unwrap(),
        )
    } else {
        fs::write(root.join(".plaintext"), "").unwrap();
        None
    };
    if terms {
        fs::write(
            root.join("sensitive-terms.txt"),
            "alpha\nguide\nsample\nreset\n",
        )
        .unwrap();
    }
    for (file, text) in [
        (PROJECTS, "projects:\n  alpha:\n    tasks: []\n    memory: /tmp/old.md\n    sources:\n    - kind: url\n      ref: https://example.com/synthetic\n  guide:\n    tasks: []\n    sources: []\n"),
        ("work/tasks.yaml", "tasks:\n- id: t001\n  title: Write the parser\n  estimate_h: 1.0\n"),
        ("day/inbox.json", r#"{"items":[{"id":"p1","kind":"plugin","status":"accepted","decided_at":"2026-11-10T10:00:00+00:00","origin":"plugin:sample","type":"proposal"}]}"#),
        ("day/pm-edits.jsonl", concat!(r#"{"day":"2026-11-17","draft":"Alpha: test.\nBeta: work.","shown":"Alpha: test.\nBeta: work.","body":"Beta: work."}"#, "\n")),
        (INBOX_RESET, r#"{"resets":{}}"#),
        (PM_RESET, "{}"),
    ] {
        let path = root.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let bytes = match &key {
            Some(key) => careerbrew_vault::seal(key, text.as_bytes()).unwrap(),
            None => text.as_bytes().to_vec(),
        };
        fs::write(path, bytes).unwrap();
    }
    h
}

#[test]
fn project_and_reset_writes_match_python() {
    strict(NOW);
    for &(args, file) in CASES {
        let mut expected = None;
        for (sealed, terms) in [(false, false), (false, true), (true, false), (true, true)] {
            let h = home(sealed, terms);
            oracle::assert_same(&h, args, true, file);
            let bytes = fs::read(h.data.join(file)).unwrap();
            // The generated template belongs in the plaintext output folder.
            let protected = sealed && file != TEMPLATE;
            assert_eq!(
                bytes.starts_with(careerbrew_vault::MAGIC),
                protected,
                "{args:?}"
            );
            let text = if protected {
                let key = fs::read_to_string(&h.key).unwrap();
                careerbrew_vault::open(Some(key.trim()), &bytes).unwrap()
            } else {
                bytes
            };
            if !sealed && file != TEMPLATE {
                assert_ne!(
                    fs::read(h._dir.path().join("snap/data").join(file)).unwrap(),
                    text,
                    "{args:?}"
                );
            }
            assert_eq!(
                expected.get_or_insert_with(|| text.clone()),
                &text,
                "{args:?}"
            );
        }
    }
}

#[test]
fn unreadable_records_stop_before_the_write() {
    strict(NOW);
    for &(args, file) in CASES {
        for missing in [false, true] {
            let h = home(true, false);
            common::restore(&h);
            let source = if file == TEMPLATE { PROJECTS } else { file };
            let path = h.data.join(source);
            let other = home(true, false);
            common::restore(&other);
            let old = fs::read(other.data.join(source)).unwrap();
            fs::write(&path, &old).unwrap();
            if missing {
                fs::remove_file(&h.key).unwrap();
            }
            let got = common::observe_current(&h, args, &Side::Native);
            assert_eq!(got.code, Some(64), "{args:?}");
            assert!(got.stdout.is_empty() && got.events.is_empty());
            assert_eq!(fs::read(&path).unwrap(), old);
            assert_eq!(std::path::Path::new(&h.key).exists(), !missing);
            assert!(!h.data.join(TEMPLATE).exists());
        }
    }
}
