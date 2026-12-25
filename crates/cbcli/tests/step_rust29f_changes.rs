//! The start's refresh after a change of the shipped company data (#1835):
//! parity with the Python CLI in synthetic homes.
mod common;
// Refresh supplies its own comparison for clock and usage fields.
#[allow(dead_code)]
#[path = "common/oracle.rs"]
mod oracle;
#[allow(dead_code)]
#[path = "common/refresh.rs"]
mod refresh;

use common::*;
use refresh::*;

const NOW: &str = "2026-11-30T09:00:00";
const PLAIN: (&str, &str) = (".plaintext", "");
const ARGS: &[&str] = &["start", "--no-watch", "--no-web"];

/// A home whose console script names the checkout the binary came from:
/// a recording runs the pinned Python in another one.
fn started(setup: Setup) -> Home {
    let mut h = home(setup, false);
    native_checkout(&mut h);
    h
}

/// Edit the stored `changes` snapshot, as an upgrade of the shipped
/// knowledge leaves it behind.
fn edit_snapshot(h: &Home, edit: impl FnOnce(&mut serde_json::Value)) {
    let keys = |create| {
        careerbrew_vault::synthetic::key_for_data(&h.data, std::path::Path::new(&h.key), create)
    };
    let store =
        careerbrew_vault::store::Store::new(&h.data, !h.data.join(".plaintext").exists(), &keys);
    let path = h.data.join("changes/snapshot.json");
    let text = store.read_text(&path, None, false).unwrap().unwrap();
    let mut value = serde_json::from_str(&text).unwrap();
    edit(&mut value);
    store.write_text(&path, &value.to_string()).unwrap();
}

/// One company changed, one added and one removed since the snapshot.
fn move_companies(snapshot: &mut serde_json::Value) {
    let companies = snapshot["companies"].as_object_mut().unwrap();
    let ids: Vec<String> = companies.keys().take(2).cloned().collect();
    companies.insert(ids[0].clone(), "0000000000000000".into());
    companies.remove(&ids[1]);
    companies.insert("zz-synthetic".into(), "1111111111111111".into());
}

/// A company data change is noted by the refresh itself: the pivot rows,
/// their events, and a rebuild although today's log exists.
#[test]
fn a_company_change_is_noted_like_python() {
    strict(NOW);
    for (id, files) in [
        ("rust29f-company-plain", &[PLAIN][..]),
        ("rust29f-company-sealed", &[][..]),
    ] {
        let h = started(Setup {
            id,
            cli: &[ARGS],
            files,
        });
        edit_snapshot(&h, move_companies);
        age_cursors(&h);
        let want = run(&h, ARGS, &Side::Native, false);
        assert!(
            want.events.iter().any(|e| e.contains("changes.pivot")),
            "{id}: {:?}",
            want.events
        );
        assert!(want.stdout.contains("start: ok"), "{id}: {}", want.stdout);
        same(&h, ARGS, false, id);
    }
}

/// The start after that one serves the home with the pivot rows in it.
#[test]
fn a_start_after_a_noted_change_stays_native_like_python() {
    strict(NOW);
    let h = started(Setup {
        id: "rust29f-company-again",
        cli: &[ARGS],
        files: &[PLAIN],
    });
    edit_snapshot(&h, move_companies);
    age_cursors(&h);
    let first = run(&h, ARGS, &Side::Native, false);
    assert_eq!(first.code, Some(0), "{first:?}");
    age_cursors(&h);
    same(&h, ARGS, false, "after a noted change");
}

/// A changed ladder re-plans: that start is still Python's.
#[test]
fn a_ladder_change_goes_to_python() {
    strict(NOW);
    let h = started(Setup {
        id: "rust29f-ladder",
        cli: &[ARGS],
        files: &[PLAIN],
    });
    edit_snapshot(&h, |snapshot| {
        snapshot["ladders"]["generic-swe"] = "0000000000000000".into();
    });
    age_cursors(&h);
    assert_refused(&h, ARGS, "ladder change");
}
