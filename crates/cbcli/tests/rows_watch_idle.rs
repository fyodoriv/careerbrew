//! The live-view list of `tests/unit/test_watch_idle.py` (#2075).

use regex::Regex;
use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

/// API paths of the web app's live views:
/// `useData(api.<name>, ..., { live: true })` in `web/src`.
fn live_paths() -> BTreeSet<String> {
    let web = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../web/src");
    let used = Regex::new(r"useData(?:<\w+>)?\((?:\(\) => )?api\.(\w+)\b[^;\n]*\{ live: true[ ,}]")
        .unwrap();
    let mut names = BTreeSet::new();
    for entry in fs::read_dir(&web).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|e| e == "ts" || e == "tsx") {
            let text = fs::read_to_string(path).unwrap();
            names.extend(used.captures_iter(&text).map(|c| c[1].to_owned()));
        }
    }
    let api = fs::read_to_string(web.join("api.ts")).unwrap();
    names
        .iter()
        .map(|name| {
            let path = Regex::new(&format!(
                r#"(?m)^\s+{name}: (?:\([^)]*\) => call|view)<.*?>\(["`](/api/[\w/-]+)"#
            ))
            .unwrap();
            let found = path.captures(&api);
            found.unwrap_or_else(|| panic!("api.{name} has no /api/ path"))[1].to_owned()
        })
        .collect()
}

#[test]
fn the_live_view_list_is_read_from_the_web_app() {
    let live = live_paths();
    for path in [
        "/api/today",
        "/api/week",
        "/api/focus/",
        "/api/feed/asks",
        "/api/notifications",
        "/api/daylog",
        "/api/inbox",
        "/api/standup",
    ] {
        assert!(live.contains(path), "{path}: {live:?}");
    }
}
