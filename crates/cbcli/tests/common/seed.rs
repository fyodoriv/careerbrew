//! Capture only synthetic setup state for commands the native CLI still refuses.
//! Never record a home key. Re-seal each text file with the new home's key.
use super::common::{self, Home, Setup};
use super::oracle::{answer, next_case, recording};
use careerbrew_vault::store::Store;
use serde_json::{json, Value};
use std::process::Command;
use std::{
    fs,
    path::{Component, Path},
};

/// Keep setup identifiers distinct but repeatable. Only the pinned setup
/// process gets this generator. Both CLI runs keep their ordinary randomness.
pub fn fixture_command(h: &Home, args: &[&str], index: usize) -> Command {
    assert!(recording());
    let mut cmd = common::setup_python(h);
    cmd.env("CAREERBREW_NATIVE", "off")
        .args([
            "-c",
            r#"
import itertools, random, sys, uuid
from careerbrew.console import main
index = int(sys.argv.pop(1))
sequence = itertools.count(1 + index * 1000)
uuid.uuid4 = lambda: uuid.UUID(int=next(sequence), version=4)
if sys.argv[1:3] in (["learn", "answer"], ["cards", "grade"]):
    from fsrs import Card
    original = Card.__init__
    def initialize(card, *args, **kwargs):
        if not args and kwargs.get("card_id") is None:
            kwargs["card_id"] = 1700000000000 + next(sequence)
        original(card, *args, **kwargs)
    Card.__init__ = initialize
    random.seed(index)
raise SystemExit(main())
"#,
        ])
        .arg(index.to_string())
        .args(args);
    cmd
}

pub fn prepare_setup(setup: &Setup) -> Home {
    let empty = Setup {
        id: setup.id,
        files: setup.files,
        cli: &[],
    };
    let mut h = super::oracle::prepare_setup(&empty);
    h.fixture = serde_json::to_string(&(setup.id, setup.files, setup.cli)).unwrap();
    if !setup.cli.is_empty() {
        let signature = json!(setup.cli);
        seed(&h, signature, || {
            for (i, args) in setup.cli.iter().enumerate() {
                let mut cmd = fixture_command(&h, args, i);
                if args.starts_with(&["learn", "start"]) {
                    // Stage a fixed source, independent of edits to the product README.
                    fs::write(h.home.join("README.md"), "# Synthetic queue\n").unwrap();
                    cmd.current_dir(&h.home);
                }
                let out = cmd.output().unwrap();
                assert!(out.status.success(), "{}: setup {args:?}", setup.id);
            }
        });
        snapshot(&h);
    }
    h
}

pub fn snapshot(h: &Home) {
    let _ = fs::remove_file(h.data.join("logs/events.jsonl"));
    let live = h.home.parent().unwrap();
    let snap = live.with_file_name("snap");
    fs::remove_dir_all(&snap).unwrap();
    common::copy_tree(live, &snap);
}

fn capture(h: &Home, dir: &Path, store: &Store, files: &mut Value, initial: bool) {
    for entry in fs::read_dir(dir).unwrap() {
        let entry = entry.unwrap();
        let path = entry.path();
        let rel = path.strip_prefix(&h.data).unwrap().to_str().unwrap();
        if rel == "logs" {
            continue;
        }
        let kind = entry.file_type().unwrap();
        if kind.is_dir() {
            capture(h, &path, store, files, initial);
            continue;
        }
        assert!(kind.is_file());
        let bytes = fs::read(&path).unwrap();
        // Intentional difference (#3234). Restoring a sealed file adds the lock.
        if bytes.is_empty() && common::PUBLICATION_LOCKS.contains(&rel) {
            continue;
        }
        let sealed = bytes.starts_with(b"CBV1\n") || bytes.starts_with(b"gAAAAA");
        let mut text = if sealed {
            store.read_text(&path, None, false).unwrap().unwrap()
        } else {
            String::from_utf8(bytes).unwrap()
        };
        if !initial && matches!(rel, "day/cursors.json" | "day/watch.json") {
            // Watcher bookkeeping uses real time and process usage. Freeze
            // those setup inputs before either implementation sees the home.
            let mut value: Value = serde_json::from_str(&text).unwrap();
            freeze(&mut value);
            text = serde_json::to_string(&value).unwrap();
        }
        text = text
            .replace(h.home.to_str().unwrap(), "<home>")
            .replace(h._dir.path().to_str().unwrap(), "<root>");
        if rel == "plugins.lock.json" {
            text = text.replace(common::repo().to_str().unwrap(), "<repo>");
        }
        files[rel] = json!({"sealed":sealed,"text":text});
    }
}

fn freeze(v: &mut Value) {
    if let Some(map) = v.as_object_mut() {
        for (k, v) in map {
            match k.as_str() {
                "at" | "last_good" => *v = json!("2026-12-02T10:00:00"),
                "cpu_ms" => *v = json!(0),
                "rss_mb" => *v = json!(0.0),
                "cpu_history" => *v = json!([0]),
                _ => freeze(v),
            }
        }
    }
}

fn check_signature(saved: &Value, current: &Value, key: &str) {
    assert_eq!(saved, current, "{key}: stale setup");
}

// Sign plaintext, including the starting watcher files. Random encryption
// keys and output-only clock normalization must not hide fixture changes.
fn signature(h: &Home, store: &Store, args: Value) -> (Value, Value) {
    let mut files = json!({});
    if h.data.exists() {
        capture(h, &h.data, store, &mut files, true);
    }
    files.sort_all_objects();
    (
        json!({"args":args,"start":careerbrew_day::sha256_hex(&files.to_string())}),
        files,
    )
}

#[test]
#[should_panic(expected = "stale setup")]
fn a_one_byte_fixture_edit_invalidates_setup() {
    let h = super::oracle::prepare_setup(&Setup {
        id: "seed-change",
        cli: &[],
        files: &[(".plaintext", ""), ("fixture.txt", "a")],
    });
    let keys =
        |create| careerbrew_vault::synthetic::key_for_data(&h.data, Path::new(&h.key), create);
    let store = Store::new(&h.data, true, &keys);
    let (before, _) = signature(&h, &store, json!(["step"]));
    fs::write(h.data.join("fixture.txt"), "b").unwrap();
    let (after, _) = signature(&h, &store, json!(["step"]));
    check_signature(&before, &after, "fixture");
}

pub fn seed(h: &Home, args: Value, build: impl FnOnce()) {
    let key = format!("setup/{}", next_case());
    assert_eq!(h.data, h._dir.path().join("live/data"));
    let keys =
        |create| careerbrew_vault::synthetic::key_for_data(&h.data, Path::new(&h.key), create);
    let store = Store::new(&h.data, true, &keys);
    let (signature, initial) = signature(h, &store, args);
    let saved = answer(
        &key,
        json!([super::oracle::start(h, &[]), signature]),
        || {
            build();
            let mut files = json!({});
            capture(h, &h.data, &store, &mut files, false);
            json!({"inputs":signature,"files":files})
        },
    );
    check_signature(&saved["inputs"], &signature, &key);
    let files = saved["files"].as_object().unwrap();
    if !recording() {
        // A setup command can remove an input, such as an obsolete page
        // during a second import. Only remove files we found in this home.
        for rel in initial.as_object().unwrap().keys() {
            if !files.contains_key(rel) {
                fs::remove_file(h.data.join(rel)).unwrap();
            }
        }
    }
    for (rel, file) in files {
        assert!(Path::new(rel)
            .components()
            .all(|p| matches!(p, Component::Normal(_))));
        if recording()
            && !matches!(
                rel.as_str(),
                "day/cursors.json" | "day/watch.json" | "plugins.lock.json"
            )
        {
            continue;
        }
        let path = h.data.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let restored = file["text"]
            .as_str()
            .unwrap()
            .replace("<home>", h.home.to_str().unwrap())
            .replace("<root>", h._dir.path().to_str().unwrap());
        let text = restored.as_str();
        if file["sealed"].as_bool().unwrap() {
            store.write_text(&path, text).unwrap();
        } else {
            fs::write(path, text).unwrap();
        }
    }
}
