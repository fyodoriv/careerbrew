//! `jobs metric income-per-hour` (#2301) against recorded Python answers: the
//! income cases of `tests/unit/test_job_search.py`. Synthetic data only.
mod common;
#[allow(dead_code)]
#[path = "common/oracle.rs"]
mod oracle;

use common::*;
use oracle::{assert_same, prepare_setup};

const NOW: &str = "2026-12-07T10:00:00";
const PREFERENCES: &str = "jobs/preferences-2027.yaml";

fn check(id: &'static str, files: Vec<(&'static str, &'static str)>) -> common::Home {
    strict(NOW);
    let mut all = vec![(".plaintext", "")];
    all.extend(files);
    let home = prepare_setup(&Setup {
        id,
        cli: &[],
        files: all.leak(),
    });
    let text: &[&str] = &["jobs", "metric", "income-per-hour"];
    let json: &[&str] = &["jobs", "metric", "income-per-hour", "--json"];
    for args in [text, json] {
        assert_same(&home, args, true, id);
    }
    home
}

#[test]
fn saved_preferences_give_the_ratio_or_name_the_key() {
    for (id, preferences) in [
        ("income-ratio", "current_pay_cad_year: 96000\ncurrent_hours_week: 40\n"),
        ("income-pair-and-weeks", "current_pay_cad_year: [80000, 120000]\ncurrent_hours_week: 50\nworking_weeks_year: 50\n"),
        ("income-text-numbers", "current_pay_cad_year: ' 96_000 '\ncurrent_hours_week: '40'\n"),
        ("income-one-hour", "current_pay_cad_year: 48000\ncurrent_hours_week: 1\n"),
        ("income-pair-default-weeks", "current_pay_cad_year: [90000, 110000]\ncurrent_hours_week: 40\n"),
        ("income-hours-half", "current_pay_cad_year: 90000\ncurrent_hours_week: 0.5\n"),
        ("income-half-even", "current_pay_cad_year: 2250\ncurrent_hours_week: 40\nworking_weeks_year: 50\n"),
        ("income-cents", "current_pay_cad_year: 12345.67\ncurrent_hours_week: 1\nworking_weeks_year: 1\n"),
        ("income-millions", "current_pay_cad_year: 5000000\ncurrent_hours_week: 1\nworking_weeks_year: 1\n"),
        ("income-pay-words", "current_pay_cad_year: synthetic-lots\ncurrent_hours_week: 40\n"),
        ("income-pay-three", "current_pay_cad_year: [1, 2, 3]\ncurrent_hours_week: 40\n"),
        ("income-pay-reversed", "current_pay_cad_year: [120000, 80000]\ncurrent_hours_week: 40\n"),
        ("income-pay-bool", "current_pay_cad_year: true\ncurrent_hours_week: 40\n"),
        ("income-pay-date", "current_pay_cad_year: 2026-01-02\ncurrent_hours_week: 40\n"),
        ("income-pay-zero", "current_pay_cad_year: 0\ncurrent_hours_week: 40\n"),
        ("income-pay-zero-pair", "current_pay_cad_year: [0, 0]\ncurrent_hours_week: 40\n"),
        ("income-pay-negative", "current_pay_cad_year: -1\ncurrent_hours_week: 40\n"),
        ("income-hours-nan", "current_pay_cad_year: 90000\ncurrent_hours_week: nan\n"),
        ("income-hours-zero", "current_pay_cad_year: 90000\ncurrent_hours_week: 0\n"),
        ("income-hours-under-one", "current_pay_cad_year: 90000\ncurrent_hours_week: 0.99\n"),
        ("income-hours-missing", "current_pay_cad_year: 90000\n"),
        ("income-weeks-over", "current_pay_cad_year: 90000\ncurrent_hours_week: 40\nworking_weeks_year: 53\n"),
        ("income-not-a-map", "- not\n- a\n- mapping\n"),
        ("income-empty", ""),
        ("income-bad-yaml", "synthetic-marker: ["),
        ("income-bad-indent", "current_pay_cad_year: 96000\n  current_hours_week: 40\n"),
        ("income-open-quote", "current_pay_cad_year: '96000\ncurrent_hours_week: 40\n"),
        ("income-bracket-left-of-indent", "extra:\n  list: [\n    1\n]\ncurrent_pay_cad_year: 96000\ncurrent_hours_week: 40\n"),
        ("income-repeated-key", "current_pay_cad_year: 1\ncurrent_hours_week: 40\ncurrent_pay_cad_year: 96000\n"),
        ("income-number-key", "7: synthetic\ncurrent_pay_cad_year: 96000\ncurrent_hours_week: 40\n"),
        ("income-merge-key", "base: &b {current_hours_week: 40}\n<<: *b\ncurrent_pay_cad_year: 96000\n"),
        ("income-wide-digits", "current_pay_cad_year: '\u{ff19}\u{ff16}_\u{ff10}\u{ff10}\u{ff10}'\ncurrent_hours_week: '\u{664}\u{660}'\n"),
        ("income-spaced-digits", "current_pay_cad_year: \"\\u00a096000\\u3000\"\ncurrent_hours_week: '\u{967}\u{966}.\u{96b}'\n"),
        ("income-superscript", "current_pay_cad_year: '9\u{b2}'\ncurrent_hours_week: 40\n"),
        ("income-wide-letters", "current_pay_cad_year: '\u{ff41}'\ncurrent_hours_week: 40\n"),
    ] {
        check(id, vec![(PREFERENCES, preferences)]);
    }
}

/// A refused YAML tag and a broken seal both stop before a write.
#[test]
fn an_unreadable_preference_stops_before_writes() {
    strict(NOW);
    let id = "income-yaml-the-reader-refuses";
    let home = prepare_setup(&Setup {
        id,
        cli: &[],
        files: &[
            (".plaintext", ""),
            (
                PREFERENCES,
                "extra: ! 'a'\ncurrent_pay_cad_year: 96000\ncurrent_hours_week: 40\n",
            ),
        ],
    });
    let args = &["jobs", "metric", "income-per-hour"];
    restore(&home);
    assert_damage(&home,args,"error: jobs/preferences-2027.yaml, line 1: unreadable preferences (fix: restore it from a backup). Nothing was changed.");
    std::fs::write(home.data.join(PREFERENCES), b"CBV1\nbroken").unwrap();
    assert_damage(&home,args,"error: jobs/preferences-2027.yaml, item 1, key preferences: unreadable preferences (fix: restore it from a backup). Nothing was changed.");
    std::fs::write(home.data.join(PREFERENCES), PAY).unwrap();
    assert_eq!(observe_current(&home, args, &Side::Native).code, Some(0));
}

#[test]
fn a_missing_preferences_file_names_the_file() {
    check("income-no-file", vec![]);
}

#[test]
fn the_careerbrew_bet_adds_its_lines_and_baseline() {
    for (id, bets, readings) in [
        ("income-bet-lines", "bets:\n  careerbrew:\n    state: active\n    measure: uv run careerbrew jobs metric income-per-hour\n    success: 1.05\n    pivot: 1.0\n", "{\"bet\":\"careerbrew\",\"at\":\"2026-11-02T10:00:00+00:00\",\"value\":0.5,\"baseline\":true}\n{\"bet\":\"careerbrew\",\"at\":\"2026-11-03T10:00:00+00:00\",\"value\":0.8,\"baseline\":true}\n{\"bet\":\"careerbrew\",\"at\":\"2026-11-04T10:00:00+00:00\",\"value\":0.7,\"baseline\":true,\"removed\":true}\n{\"bet\":\"careerbrew\",\"at\":\"2026-11-05T10:00:00+00:00\",\"value\":0.95}\n"),
        ("income-bet-no-baseline", "bets:\n  careerbrew:\n    state: active\n    measure: uv run careerbrew jobs metric income-per-hour\n    success: 2\n    pivot: 1.0\n", "{\"bet\":\"careerbrew\",\"at\":\"2026-11-05T10:00:00+00:00\",\"value\":0.95}\n"),
        ("income-bet-falls", "bets:\n  careerbrew:\n    state: active\n    measure: careerbrew jobs metric income-per-hour\n    success: 2\n    pivot: 1.0\n", "{\"bet\":\"careerbrew\",\"at\":\"2026-11-03T10:00:00+00:00\",\"value\":1.2,\"baseline\":true}\n"),
        ("income-bet-zero-baseline", "bets:\n  careerbrew:\n    state: active\n    measure: uv run careerbrew jobs metric income-per-hour\n    success: 2\n    pivot: 1.0\n", "{\"bet\":\"careerbrew\",\"at\":\"2026-11-03T10:00:00+00:00\",\"value\":0,\"baseline\":true}\n"),
        ("income-bet-other-measure", "bets:\n  careerbrew:\n    state: active\n    measure: careerbrew jobs metric hours-total\n    success: 1.05\n    pivot: 1.0\n", "{\"bet\":\"careerbrew\",\"at\":\"2026-11-03T10:00:00+00:00\",\"value\":0.8,\"baseline\":true}\n"),
    ] {
        let home = check(
            id,
            vec![
                (PREFERENCES, "current_pay_cad_year: 48\ncurrent_hours_week: 1\n"),
                ("indie/bets.yaml", bets),
                ("indie/measures.jsonl", readings),
            ],
        );
        // An agent reads the two lines of the bet, and no reading.
        assert_same(&home, &["indie", "bet", "careerbrew"], true, id);
    }
}

const BET: &str = "bets:\n  careerbrew:\n    state: active\n    measure: careerbrew jobs metric income-per-hour\n    success: 2\n    pivot: 1.0\n";
const PAY: &str = "current_pay_cad_year: 48\ncurrent_hours_week: 1\n";

/// A reading whose value is `value`, or has none.
fn reading(value: &str) -> &'static str {
    let value = if value.is_empty() {
        String::new()
    } else {
        format!("\"value\":{value},")
    };
    Box::leak(
        format!("{{\"bet\":\"careerbrew\",\"at\":\"2026-11-03T10:00:00+00:00\",{value}\"baseline\":true}}\n")
            .into_boxed_str(),
    )
}

#[test]
fn a_huge_integer_is_read_as_float_does() {
    let huge = format!(
        "current_pay_cad_year: 1{}\ncurrent_hours_week: 40\n",
        "0".repeat(400)
    );
    for (id, preferences) in [
        ("income-ten-to-400", &*huge.leak()),
        (
            "income-pay-two-to-60",
            "current_pay_cad_year: 1152921504606846976\ncurrent_hours_week: 40\n",
        ),
        (
            "income-hours-two-to-60",
            "current_pay_cad_year: 48\ncurrent_hours_week: -1152921504606846976\n",
        ),
    ] {
        check(id, vec![(PREFERENCES, preferences)]);
    }
}

#[test]
fn a_false_baseline_value_is_printed_with_no_change() {
    for (id, value) in [
        ("income-base-null", "null"),
        ("income-base-text", "\"\""),
        ("income-base-list", "[]"),
        ("income-base-map", "{}"),
        ("income-base-false", "false"),
        ("income-base-true", "true"),
    ] {
        let files = vec![
            (PREFERENCES, PAY),
            ("indie/bets.yaml", BET),
            ("indie/measures.jsonl", reading(value)),
        ];
        check(id, files);
    }
}

#[test]
fn a_baseline_reading_with_no_value_is_named() {
    let files = vec![
        (PREFERENCES, PAY),
        ("indie/bets.yaml", BET),
        ("indie/measures.jsonl", reading("")),
    ];
    check("income-base-no-value", files);
}

/// A home whose preferences file is made by `make`.
fn odd_file(id: &'static str, make: impl Fn(&std::path::Path)) -> common::Home {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id,
        cli: &[],
        files: &[(".plaintext", ""), ("indie/bets.yaml", BET)],
    });
    for data in [home.data.clone(), home._dir.path().join("snap/data")] {
        std::fs::create_dir_all(data.join("jobs")).unwrap();
        make(&data.join(PREFERENCES));
    }
    home
}

#[test]
fn a_file_that_cannot_be_read_as_text_is_answered() {
    let args: &[&str] = &["jobs", "metric", "income-per-hour"];
    let id = "income-not-utf8";
    let home = odd_file(id, |path| {
        std::fs::write(path, b"current_pay_cad_year: \xff\n").unwrap();
    });
    assert!(assert_same(&home, args, true, id));

    // Python ends in a traceback; native says why in one line.
    let home = odd_file("income-folder", |path| {
        std::fs::create_dir_all(path).unwrap();
    });
    let got = observe(&home, args, &Side::Native);
    assert_eq!(got.code, Some(1), "{}", got.stdout);
    assert!(
        got.stdout.contains("is a folder, not a file"),
        "{}",
        got.stdout
    );

    // A truthy text baseline is a `TypeError` in Python.
    let files = vec![
        (".plaintext", ""),
        (PREFERENCES, PAY),
        ("indie/bets.yaml", BET),
        ("indie/measures.jsonl", reading("\"abc\"")),
    ];
    let home = prepare_setup(&Setup {
        id: "income-base-word",
        cli: &[],
        files: files.leak(),
    });
    let got = observe(&home, args, &Side::Native);
    assert_eq!(got.code, Some(1), "{}", got.stdout);
    assert!(got.stdout.contains("is not a number"), "{}", got.stdout);
}

/// PyYAML raises a plain error on these, so Python prints a traceback. The
/// native answer names the file.
#[test]
fn a_value_yaml_cannot_build_names_the_file() {
    strict(NOW);
    for (id, preferences) in [
        ("income-month-13", "start: 2026-13-01\n"),
        ("income-int-tag", "current_hours_week: !!int five\n"),
        ("income-bool-tag", "extra: !!bool maybe\n"),
    ] {
        let home = prepare_setup(&Setup {
            id,
            cli: &[],
            files: vec![(".plaintext", ""), (PREFERENCES, preferences)].leak(),
        });
        let got = observe(&home, &["jobs", "metric", "income-per-hour"], &Side::Native);
        assert!(got.code.is_some_and(|code| code != 0 && code != 64), "{id}");
        assert!(
            got.stdout
                .contains("preferences-2027.yaml is not valid YAML"),
            "{id}: {}",
            got.stdout
        );
    }
}

#[test]
fn only_the_last_live_baseline_needs_a_finite_value() {
    let args = &["jobs", "metric", "income-per-hour"];
    let home = odd_file("income-not-utf8", |p| std::fs::write(p, PAY).unwrap());
    let path = home.data.join("indie/measures.jsonl");
    for value in ["NaN", "Infinity", "-Infinity", "1e999"] {
        std::fs::write(&path, format!("{}\n{}", reading("1"), reading(value))).unwrap();
        assert_damage(&home,args,"error: indie/measures.jsonl, line 3: value must be finite (fix: restore it from a backup). Nothing was changed.");
        std::fs::write(&path, reading("1")).unwrap();
        assert_eq!(observe_current(&home, args, &Side::Native).code, Some(0));
    }
}
