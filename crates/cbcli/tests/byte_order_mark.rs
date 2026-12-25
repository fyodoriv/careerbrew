//! A file that starts with a byte-order mark, read by live Python and Rust
//! (#2089). One command per reader: YAML, JSON and JSON lines.
mod common;

use common::{compare_live, observe, prepare_setup, strict, Home, Setup, Side};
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
        for side in [Side::Python, Side::Native] {
            let got = observe(&h, args, &side);
            assert_ne!(got.code, Some(0), "{rel}: {got:?}");
            assert_eq!(fs::read(&path).unwrap(), bytes, "{rel}");
        }
    }
}
