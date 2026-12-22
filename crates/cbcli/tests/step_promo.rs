//! `work promo` for a known ladder and level against the Python CLI, in a
//! home `init` made (issue #1279). The model is off: Python and Rust then
//! write the fixed summary.
mod common;
use common::{assert_same, observe, strict, Home, Scenario, Side};

const NOW: &str = "2026-12-03T10:00:00+00:00";

const EVIDENCE: (&str, &str) = (
    "work/evidence.jsonl",
    "{\"at\": \"2026-11-02T09:00:00+00:00\", \"id\": \"e1\", \"impact\": \"saved 2 h a week\", \"tags\": [\"mentoring\", \"delivery\"], \"title\": \"Mentored two juniors: design review\", \"url\": \"https://example.com/pr/1\"}\n{\"at\": \"2024-01-02T09:00:00+00:00\", \"id\": \"e2\", \"tags\": [\"design\"], \"title\": \"Led the zyxquo-works migration design\"}\n",
);

const GOALS: (&str, &str) = (
    "goals.yaml",
    "long_term:\n- id: g1\n  text: lead and mentor a team\nqueue: []\n",
);

fn home(id: &'static str, files: &'static [(&'static str, &'static str)]) -> Home {
    strict(NOW);
    let mut h = common::prepare(&Scenario {
        id,
        cli: &[&["init"]],
        files,
        serves: &[],
        must_refuse: false,
        odd_key_path: false,
    });
    h.env.push(("CAREERBREW_LLM".into(), "off".into()));
    h
}

#[test]
fn promotion_case_matches_python() {
    let h = home("promo-evidence", &[EVIDENCE, GOALS]);
    for args in [
        &["work", "promo"][..],
        &["work", "promo", "--level", "staff"],
        &["work", "promo", "--show"],
    ] {
        assert_same(&h, args, true, "work.promo");
    }
    let made = observe(&h, &["work", "promo"], &Side::Native);
    assert_eq!(made.code, Some(0), "{}", made.stdout);
    assert!(h.data.join("out/promo-generic-swe-senior.md").is_file());
}

#[test]
fn promotion_case_with_no_evidence_and_a_pro_link_matches_python() {
    let h = home(
        "promo-empty",
        &[(
            "settings.yaml",
            "ladder: generic-swe\npro_data_url: https://example.com/pro\n",
        )],
    );
    assert_same(&h, &["work", "promo"], true, "work.promo");
}

#[test]
fn printed_lines_are_redacted_as_python_redacts_them() {
    let h = home(
        "promo-terms",
        &[EVIDENCE, ("sensitive-terms.txt", "senior\nzyxquo-works\n")],
    );
    assert_same(&h, &["work", "promo", "--show"], true, "work.promo");
}

/// Goal and evidence shapes Python may read another way stay with Python.
#[test]
fn odd_inputs_are_left_to_python() {
    let cases: [(&str, &[(&str, &str)]); 2] = [
        ("promo-odd-goals", &[("goals.yaml", "long_term: 5\n")]),
        (
            "promo-odd-evidence",
            &[("work/evidence.jsonl", "{\"title\": 5}\n")],
        ),
    ];
    for (id, files) in cases {
        let h = home(id, files);
        let got = observe(&h, &["work", "promo"], &Side::Native);
        assert_eq!(got.code, Some(64), "{id}: {}", got.stdout);
        assert!(!h.data.join("out/promo-generic-swe-senior.md").exists());
    }
}
