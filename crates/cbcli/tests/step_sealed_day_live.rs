//! Recorded parity for newly native commands in the sealed init fixture.
mod common;
#[path = "common/oracle.rs"]
mod oracle;
#[path = "common/sealed_day.rs"]
mod sealed_day;

use std::fs;

#[test]
fn pm_commands_match_python_with_sealed_records() {
    common::strict("2026-11-20T09:00:00");
    for scenario in ["staff target", "saved sources"] {
        let mut h = sealed_day::home(oracle::prepare_setup, false);
        common::with_env(&mut h, "TZ", "UTC");
        let snap = h._dir.path().join("snap");
        if scenario == "staff target" {
            fs::write(snap.join("data/settings.yaml"), sealed_day::STAFF_SETTINGS).unwrap();
        } else {
            let key = fs::read_to_string(snap.join("home/backup.key")).unwrap();
            let sealed =
                careerbrew_vault::seal(key.trim(), sealed_day::URL_SOURCES.as_bytes()).unwrap();
            fs::write(snap.join("data/work/sources.yaml"), sealed).unwrap();
        }
        for args in [
            &["day", "pm-grade"][..],
            &["day", "pm-grade", "--json"],
            &["day", "pm-grade", "--record"],
            &["day", "send"],
            &["day", "send", "--via", "email"],
        ] {
            oracle::assert_same(&h, args, true, scenario);
            let key = format!("sealed/{}", oracle::next_case());
            let python = oracle::answer(&key, oracle::start(&h, args), || {
                common::observe(&h, args, &common::Side::Python);
                sealed_day::sealed_texts(&h)
            });
            common::observe(&h, args, &common::Side::Native);
            assert_eq!(
                sealed_day::sealed_texts(&h),
                python,
                "{scenario}: {args:?}: sealed text"
            );
        }
    }
}

#[test]
fn repeating_a_sealed_ask_keeps_the_original_record() {
    common::strict("2026-11-20T09:00:00");
    let h = sealed_day::home(oracle::prepare_setup, true);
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
    oracle::assert_same(&h, &args, true, "repeat sealed ask");
    common::observe(&h, &args, &common::Side::Native);
    assert_eq!(sealed_day::sealed_texts(&h), before);
}
