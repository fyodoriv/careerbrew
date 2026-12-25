//! The `used` home: made-up data of every kind the app writes in daily use
//! (#1995). The fresh homes hold little, so a step that refuses a home
//! because of one more file looks native there. `used.json` holds each file
//! as the app wrote it, from synthetic words only.
use crate::common::{self, Home};
use careerbrew_vault::{store::Store, synthetic::key_for_data};
use std::collections::BTreeMap;
use std::path::Path;

/// The calendar `day/calendars.yaml` names. It sits in the home folder.
const CALENDAR: &str = "BEGIN:VCALENDAR\nVERSION:2.0\nBEGIN:VEVENT\nUID:sample-1\nSUMMARY:Sample sync\nDTSTART:20261203T190000Z\nDTEND:20261203T193000Z\nEND:VEVENT\nEND:VCALENDAR\n";

/// Each file under the data root, by its path there.
pub fn files() -> BTreeMap<String, String> {
    serde_json::from_str(include_str!("used.json")).unwrap()
}

/// Writes the files through the store, so each is sealed as the app seals it,
/// and takes the home's snapshot again.
pub fn fill(h: &Home) {
    let keys = |create| key_for_data(&h.data, Path::new(&h.key), create);
    let store = Store::new(&h.data, true, &keys);
    for (rel, text) in files() {
        let path = h.data.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        // A lock file holds no data and is never sealed.
        if text.is_empty() {
            std::fs::write(&path, "").unwrap();
        } else {
            store.write_text(&path, &text).unwrap();
        }
    }
    std::fs::write(h.home.join("sample.ics"), CALENDAR).unwrap();
    let live = h.home.parent().unwrap();
    let snap = live.with_file_name("snap");
    std::fs::remove_dir_all(&snap).unwrap();
    common::copy_tree(live, &snap);
}
