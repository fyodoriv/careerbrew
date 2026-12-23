//! Live Python parity for newly native commands in the sealed init fixture.
mod common;
#[path = "common/sealed_day.rs"]
mod sealed_day;

use std::fs;

#[test]
fn a_sealed_staff_home_grades_like_python() {
    common::strict("2026-11-20T09:00:00");
    let mut h = sealed_day::home(common::prepare_setup, false);
    common::with_env(&mut h, "TZ", "UTC");
    fs::write(
        h._dir.path().join("snap/data/settings.yaml"),
        sealed_day::STAFF_SETTINGS,
    )
    .unwrap();
    for args in [
        &["day", "pm-grade"][..],
        &["day", "pm-grade", "--json"],
        &["day", "pm-grade", "--record"],
    ] {
        common::assert_same(&h, args, true, "sealed staff PM grade");
        common::observe(&h, args, &common::Side::Python);
        let python = sealed_day::sealed_texts(&h);
        common::observe(&h, args, &common::Side::Native);
        assert_eq!(
            sealed_day::sealed_texts(&h),
            python,
            "{args:?}: sealed text"
        );
    }
}

#[test]
fn repeating_a_sealed_ask_keeps_the_original_record() {
    common::strict("2026-11-20T09:00:00");
    let h = sealed_day::home(common::prepare_setup, true);
    let args = [
        "day",
        "question",
        "add",
        "/careerbrew",
        "is the page up?",
        "--recheck",
        "https://example.com/x",
    ];
    common::restore(&h);
    let before = sealed_day::sealed_texts(&h);
    common::assert_same(&h, &args, true, "repeat sealed ask");
    common::observe(&h, &args, &common::Side::Native);
    assert_eq!(sealed_day::sealed_texts(&h), before);
}
