//! A file that starts with a byte-order mark, read by Rust and compared with
//! the recorded Python answers (#2089). One command per reader: YAML, JSON and JSON lines.
mod common;
#[path = "common/oracle.rs"]
mod oracle;

use common::{observe, strict, Home, Setup, Side};
use oracle::{compare_live, prepare_setup};
use serde_json::json;
use std::{fs, path::PathBuf};

const NOW: &str = "2026-12-03T10:00:00";
const MARK: &[u8] = b"\xef\xbb\xbf";

/// A fresh home with one file written byte for byte. Every run restores the
/// home from `snap`, so the file goes there.
fn home(rel: &str, bytes: &[u8]) -> (Home, PathBuf) {
    let h = prepare_setup(&Setup {
        id: "byte-order-mark",
        cli: &[],
        files: &[],
    });
    let path = h._dir.path().join("snap/data").join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, bytes).unwrap();
    let live = h.data.join(rel);
    (h, live)
}

fn marked(text: &str) -> Vec<u8> {
    [MARK, text.as_bytes()].concat()
}

#[test]
fn a_marked_yaml_file_is_read_whole() {
    strict(NOW);
    let goals =
        "queue:\n- {id: g, kind: interview, title: Synthetic loop, date: '2026-12-10', minutes_per_day: 30}\nhistory: []\n";
    let (h, _) = home("goals.yaml", &marked(goals));
    let (python, _) = compare_live(&h, &["goals", "show"], true, "goals.yaml");
    assert!(python.stdout.contains("Synthetic loop"), "{python:?}");
}

/// Python stops on these files. Rust must stop too and keep the file.
#[test]
fn a_file_python_cannot_read_is_not_read_by_rust() {
    strict(NOW);
    let utf16: Vec<u8> = "\u{feff}queue: []\n"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    let rows: [(&str, Vec<u8>, &[&str]); 3] = [
        (
            "day/watch.json",
            marked(r#"{"state": "off", "version": 2}"#),
            &["day", "watch", "status"],
        ),
        (
            "work/evidence.jsonl",
            marked("{\"id\": \"a\", \"date\": \"2026-12-01\", \"title\": \"x\"}\n"),
            &["work", "gaps"],
        ),
        ("goals.yaml", utf16, &["goals", "show"]),
    ];
    for (rel, bytes, args) in rows {
        let (h, path) = home(rel, &bytes);
        let inputs = json!([oracle::start(&h, args), args]);
        let python = oracle::answer(&format!("stops/{rel}"), inputs, || {
            let got = observe(&h, args, &Side::Python);
            assert_eq!(fs::read(&path).unwrap(), bytes, "{rel}");
            oracle::result(&got)
        });
        assert_ne!(python["code"], 0, "{rel}: {python}");
        let got = observe(&h, args, &Side::Native);
        assert_ne!(got.code, Some(0), "{rel}: {got:?}");
        assert_eq!(fs::read(&path).unwrap(), bytes, "{rel}");
    }
}

/// A card that passes the publish bar.
fn card() -> String {
    let words = "a synthetic queue keeps each job in order so that workers take the oldest job first and every result comes back to the caller with its own id and a short status line that names the step";
    let sections = [
        "In plain words",
        "How it works",
        "Example",
        "Common mistakes",
        "In the interview",
    ]
    .map(|title| format!("    ## {title}\n    {words}\n"))
    .concat();
    format!("- question: \"What does a synthetic queue widget do?\"\n  answer: \"A synthetic queue hands out the oldest job first.\"\n  topic: Synthetic Queues\n  explanation: |\n{sections}")
}

/// Python drops one mark and stops on the second. `cards publish` deletes
/// its input after a publish, so Rust must not drop both.
#[test]
fn cards_publish_keeps_a_file_with_two_marks() {
    strict(NOW);
    let bytes = marked(&format!("\u{feff}{}", card()));
    let (h, path) = home("cards-in.yaml", &bytes);
    let input = path.display().to_string();
    let args = ["cards", "publish", input.as_str()];
    let inputs = json!([oracle::start(&h, &args), oracle::portable_args(&h, &args)]);
    let kept = oracle::answer("two-marks", inputs, || {
        let codes = [Side::Python, Side::Console].map(|side| {
            let got = observe(&h, &args, &side);
            assert_eq!(fs::read(&path).unwrap(), bytes, "{got:?}");
            got.code
        });
        json!(codes)
    });
    assert!(!kept.as_array().unwrap().contains(&json!(0)), "{kept}");
    let got = observe(&h, &args, &Side::Native);
    assert_ne!(got.code, Some(0), "{got:?}");
    assert_eq!(fs::read(&path).unwrap(), bytes, "{got:?}");
}
