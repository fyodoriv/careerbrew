//! A command with a run page refuses before its first write when the page
//! files cannot be written (issue #1279).
mod common;
use common::{observe, restore, Scenario, Side};

#[test]
fn a_blocked_page_file_refuses_before_the_first_write() {
    let h = common::prepare(&Scenario {
        id: "run-page-blocked",
        cli: &[&["init"]],
        files: &[],
        serves: &[],
        must_refuse: false,
        odd_key_path: false,
    });
    let args = ["indie", "review"];
    let open = observe(&h, &args, &Side::Native);
    assert_eq!(open.code, Some(0), "{}", open.stdout);

    let blocked = h._dir.path().join("snap/data/out/reports/latest.html");
    std::fs::create_dir_all(&blocked).unwrap();
    restore(&h);
    let got = observe(&h, &args, &Side::Native);
    assert_eq!(got.code, Some(64), "{}", got.stdout);
    let wrote = got.events.iter().any(|row| row.contains("indie.review"));
    assert!(!wrote, "{:?}", got.events);
}
