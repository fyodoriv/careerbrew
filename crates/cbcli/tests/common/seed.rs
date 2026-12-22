//! Capture only synthetic setup state for commands the native CLI still refuses.
//! Never record a home key. Re-seal each text file with the new home's key.
use crate::common::{self, Home};
use crate::oracle::{answer, next_case, recording};
use careerbrew_vault::store::Store;
use serde_json::{json, Value};
use std::{
    fs,
    path::{Component, Path},
};

pub fn snapshot(h: &Home) {
    let _ = fs::remove_file(h.data.join("logs/events.jsonl"));
    let live = h.home.parent().unwrap();
    let snap = live.with_file_name("snap");
    fs::remove_dir_all(&snap).unwrap();
    common::copy_tree(live, &snap);
}

fn capture(h: &Home, dir: &Path, store: &Store, files: &mut Value) {
    for entry in fs::read_dir(dir).unwrap() {
        let entry = entry.unwrap();
        let path = entry.path();
        let rel = path.strip_prefix(&h.data).unwrap().to_str().unwrap();
        if rel == "logs" {
            continue;
        }
        let kind = entry.file_type().unwrap();
        if kind.is_dir() {
            capture(h, &path, store, files);
            continue;
        }
        assert!(kind.is_file());
        let bytes = fs::read(&path).unwrap();
        let sealed = bytes.starts_with(b"CBV1\n") || bytes.starts_with(b"gAAAAA");
        let text = if sealed {
            store.read_text(&path, None, false).unwrap().unwrap()
        } else {
            String::from_utf8(bytes).unwrap()
        };
        assert!(!text.contains(h._dir.path().to_str().unwrap()));
        files[rel] = json!({"sealed":sealed,"text":text});
    }
}

pub fn seed(h: &Home, signature: Value, build: impl FnOnce()) {
    let key = format!("setup/{}", next_case());
    assert_eq!(h.data, h._dir.path().join("live/data"));
    let keys =
        |create| careerbrew_vault::synthetic::key_for_data(&h.data, Path::new(&h.key), create);
    let store = Store::new(&h.data, true, &keys);
    let saved = answer(&key, || {
        build();
        let mut files = json!({});
        capture(h, &h.data, &store, &mut files);
        json!({"inputs":signature,"files":files})
    });
    assert_eq!(saved["inputs"], signature, "{key}: stale setup");
    for (rel, file) in saved["files"].as_object().unwrap() {
        assert!(Path::new(rel)
            .components()
            .all(|p| matches!(p, Component::Normal(_))));
        if recording() {
            continue;
        }
        let path = h.data.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let text = file["text"].as_str().unwrap();
        if file["sealed"].as_bool().unwrap() {
            store.write_text(&path, text).unwrap();
        } else {
            fs::write(path, text).unwrap();
        }
    }
}
