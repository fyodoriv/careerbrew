use super::common::{before_schema, Home, Setup};
use std::{fs, path::Path};

pub const WORK: &str = "day/work-2026-11-20.json";
pub const QUESTIONS: &str = r#"{"day":"2026-11-20","handled":{},"rows":[],"questions":[{"id":"q1","step":"/careerbrew","text":"is the page up?","recheck":"https://example.com/x","createdAt":"2026-11-20T08:00:00+00:00"}]}"#;

pub const STAFF_SETTINGS: &str = "target_level: staff\n";

pub const URL_SOURCES: &str = "sources:\n- kind: url\n  ref: https://example.com/s\n";

/// The files `careerbrew init` writes, sealed as it seals them.
/// The planner, and a second ask with a recheck, hand a seeded day to
/// Python: those cases seed none.
pub fn home(prepare: impl FnOnce(&Setup) -> Home, day_file: bool) -> Home {
    let h = prepare(&Setup {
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

pub fn sealed_texts(h: &Home) -> serde_json::Value {
    sealed_texts_but(h, "")
}

/// As `sealed_texts`, with no look at `skip`, a file no key opens.
#[allow(dead_code)]
pub fn sealed_texts_but(h: &Home, skip: &str) -> serde_json::Value {
    let key = fs::read_to_string(&h.key).unwrap();
    let mut files = Vec::new();
    tree(&h.data, &mut files);
    let root = h._dir.path().to_str().unwrap();
    files
        .into_iter()
        .filter(|(path, bytes)| {
            (skip.is_empty() || Path::new(path) != h.data.join(skip))
                && (bytes.starts_with(careerbrew_vault::MAGIC) || bytes.starts_with(b"gAAAAA"))
        })
        .map(|(path, bytes)| {
            let text = careerbrew_vault::open(Some(key.trim()), &bytes).unwrap();
            let rel = Path::new(&path).strip_prefix(&h.data).unwrap();
            let text = String::from_utf8(text).unwrap().replace(root, "<root>");
            // Intentional difference (#1): the saved work day says its schema
            // version and when it was written.
            let text = if rel.starts_with("day") && rel.display().to_string().contains("work-2") {
                before_schema(&text)
            } else {
                text
            };
            (rel.display().to_string(), serde_json::Value::from(text))
        })
        .collect::<serde_json::Map<_, _>>()
        .into()
}

/// Every folder, and every file with its bytes, under the case's home.
pub fn tree(dir: &Path, out: &mut Vec<(String, Vec<u8>)>) {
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
