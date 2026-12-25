//! Work and day writes in synthetic homes. The oracle checks Python parity.
//! Check the stored bytes too, since ciphertext varies on every write.
mod common;
#[path = "common/oracle.rs"]
mod oracle;

use common::{strict, Home, Setup};
use std::fs;

const TASK: &str = "tasks:\n- id: t001\n  title: Write the parser\n  estimate_h: 1.0\n";
const NOW: &str = "2026-11-20T09:00:00";

fn home(sealed: bool, terms: bool, task: bool) -> Home {
    let h = oracle::prepare_setup(&Setup {
        id: "work-store",
        cli: &[],
        files: &[],
    });
    let snap = h._dir.path().join("snap");
    let root = snap.join("data");
    fs::create_dir_all(&root).unwrap();
    if !sealed {
        fs::write(root.join(".plaintext"), "").unwrap();
    }
    if terms {
        fs::write(
            root.join("sensitive-terms.txt"),
            "done\nplan\nteam\nquestion\n",
        )
        .unwrap();
    }
    if task {
        fs::create_dir_all(root.join("work")).unwrap();
        let bytes = if sealed {
            let key = careerbrew_vault::synthetic::key_for_data(
                &root,
                &snap.join("home/backup.key"),
                true,
            )
            .unwrap();
            careerbrew_vault::seal(&key, TASK.as_bytes()).unwrap()
        } else {
            TASK.as_bytes().to_vec()
        };
        fs::write(root.join("work/tasks.yaml"), bytes).unwrap();
    }
    h
}

fn record(h: &Home, file: &str, sealed: bool) -> Vec<u8> {
    let raw = fs::read(h.data.join(file)).unwrap();
    assert_eq!(raw.starts_with(careerbrew_vault::MAGIC), sealed, "{file}");
    if sealed {
        let key = fs::read_to_string(&h.key).unwrap();
        careerbrew_vault::open(Some(key.trim()), &raw).unwrap()
    } else {
        raw
    }
}

#[test]
fn work_and_day_writes_match_python() {
    strict(NOW);
    let cases: &[(&[&str], &[&str])] = &[
        (
            &["work", "done", "t001", "1.5"],
            &["work/tasks.yaml", "metrics.jsonl"],
        ),
        (&["work", "priority", "set", "notes"], &["settings.yaml"]),
        (&["work", "team", "add", "Sam Lee"], &["work/team.yaml"]),
        (
            &["work", "task", "T", "--why", "x"],
            &["work/tasks.yaml", "day/inbox.json"],
        ),
        (
            &[
                "day",
                "question",
                "add",
                "/careerbrew",
                "q",
                "--recheck",
                "https://example.com/x",
            ],
            &["day/work-2026-11-20.json"],
        ),
        (&["day", "next"], &["day/plan-2026-11-20.json"]),
    ];
    for &(args, files) in cases {
        let mut expected = Vec::new();
        for (sealed, terms) in [(false, false), (false, true), (true, false), (true, true)] {
            let h = home(sealed, terms, args[1] == "done");
            oracle::assert_same(&h, args, true, "work and day storage");
            let records = files
                .iter()
                .map(|file| record(&h, file, sealed))
                .collect::<Vec<_>>();
            if expected.is_empty() {
                expected = records;
            } else {
                assert_eq!(records, expected, "{args:?}");
            }
        }
    }
}

#[test]
fn missing_or_wrong_key_cannot_change_the_task_or_append_a_metric() {
    strict(NOW);
    for wrong in [false, true] {
        let h = home(true, false, true);
        common::restore(&h);
        let path = h.data.join("work/tasks.yaml");
        let before = fs::read(&path).unwrap();
        fs::remove_file(&h.key).unwrap();
        if wrong {
            let other = home(true, false, true);
            common::restore(&other);
            fs::copy(&other.key, &h.key).unwrap();
        }
        let result =
            common::observe_current(&h, &["work", "done", "t001", "1.5"], &common::Side::Native);
        assert_eq!(result.code, Some(2));
        assert!(result.stdout.is_empty() && result.events.is_empty());
        assert_eq!(fs::read(path).unwrap(), before);
        assert!(!h.data.join("metrics.jsonl").exists());
        assert_eq!(std::path::Path::new(&h.key).exists(), wrong);
    }
}

#[test]
fn unreadable_metrics_refuse_before_the_first_write() {
    strict(NOW);
    let h = home(true, false, true);
    let other = home(true, false, true);
    common::restore(&h);
    common::restore(&other);
    let path = h.data.join("work/tasks.yaml");
    let before = fs::read(&path).unwrap();
    let foreign = fs::read_to_string(&other.key).unwrap();
    let metrics = h.data.join("metrics.jsonl");
    let sealed = careerbrew_vault::seal(foreign.trim(), b"{}\n").unwrap();
    fs::write(&metrics, &sealed).unwrap();
    let result =
        common::observe_current(&h, &["work", "done", "t001", "1.5"], &common::Side::Native);
    assert_eq!(result.code, Some(2));
    assert!(result
        .stdout
        .starts_with("error: cannot decrypt a data file"));
    assert!(result.events.iter().any(|row| row.contains("cli.error")));
    assert_eq!(fs::read(path).unwrap(), before);
    assert_eq!(fs::read(metrics).unwrap(), sealed);
}
