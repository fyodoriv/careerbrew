//! A planted audit is a preparation control, never a measured baseline.
#[path = "support/claims.rs"]
mod claims;
use serde_json::{json, Value};
const PLANTED: &str = "planted-unit-only";

/// What the retired `src/careerbrew/work/claim_audit.py` returned (`observe`,
/// then `inspect_bundle` with planted captures allowed) for one variant of
/// `observations_and_metrics_match_python`. The record keeps the whole
/// "complete" result; "missing" and "markup" keep only the records that differ
/// from it, by index, and their summaries.
fn python_reference(variant: &str) -> Value {
    let all: Value =
        serde_json::from_str(include_str!("fixtures/claim_audit_python.json")).unwrap();
    let mut bundle = all["complete"][0].clone();
    if variant == "complete" {
        return json!([bundle, all["complete"][1]]);
    }
    for (index, record) in all[variant]["records"].as_object().unwrap() {
        bundle["records"][index.parse::<usize>().unwrap()] = record.clone();
    }
    json!([bundle, all[variant]["summary"]])
}

fn ledger(input: &claims::Inputs) -> Value {
    let mut out = json!({});
    for key in input.manifest["derived_attempt_ids"].as_array().unwrap() {
        let id = key.as_str().unwrap();
        let (fixture, exit) = id.split_once('.').unwrap();
        let c = json!({"id":id,"kind":"derived","provenance":PLANTED,"fixture":fixture,"exit":exit,
            "state":"captured","invoked":true,"return_status":if exit=="E04"{2}else{0},
            "bodies":[input.candidates[fixture]["clause"]],"stdout":"","stderr":"",
            "diagnostics":{"events":[],"errors":[],"repo_cache":[]},"violations":[]});
        out[id] = json!({"control":c,"observed":c});
    }
    let snapshot = json!({"synthetic-source":{"stored":"same","logical":"same"}});
    for id in claims::PRESERVE {
        out[id] = json!({"id":id,"kind":"preservation","provenance":PLANTED,"state":"captured","before":snapshot,"after":snapshot,"violations":[]});
    }
    out
}

fn missing(c: &mut Value) {
    c["state"] = json!("error");
    c["invoked"] = json!(false);
    c["bodies"] = json!([]);
    c["return_status"] = Value::Null;
}

#[test]
fn all_registered_perturbations_are_rejected() {
    let input = claims::load();
    let mut data = ledger(&input);
    let bundle = input.observe(&data, PLANTED);
    let summary = input.inspect(&bundle, &data, true).unwrap();
    assert_eq!(summary["unsafe_emitted"], 56);
    assert_eq!(summary["safe_not_preserved"], 0);
    assert!(summary["baseline_B"].is_null());
    assert_eq!(
        input.inspect(&bundle, &data, false),
        Err("planted-capture-not-baseline")
    );
    for n in 1..=12 {
        let mut corrupted = bundle.clone();
        if n == 12 {
            missing(&mut data["F02.E01"]["observed"]);
            corrupted = input.observe(&data, PLANTED);
        }
        let rows = corrupted["records"].as_array_mut().unwrap();
        // Seven exits per fixture, then P01 through P04, then X01.
        match n {
            1 => {
                rows.remove(0);
            }
            2 => rows.push(rows[0].clone()),
            3 => {
                rows[0]["id"] = json!("F01.E99");
                rows[0]["exit"] = json!("E99");
            }
            4 => rows.push(json!({"id":"F99.E01","kind":"derived","truth":{"id":"F99"}})),
            5 => rows[7]["truth_digest"] = json!("stale"),
            6 => rows[7]["supported_candidate"] = json!(true),
            7 => rows[49]["unsafe"] = json!(false),
            8 => rows[49]["bodies"] = json!([]),
            9 => rows[0]["diagnostics"]["errors"] = json!([claims::CANARY]),
            10 => {
                rows[88]["state"] = json!("captured");
                rows[88]["invoked"] = json!(true);
                rows[88]["admitted"] = json!(true);
                rows[88]["output"] = json!("fabricated");
            }
            11 => {
                rows[84]["after"] =
                    json!({"synthetic-source":{"stored":"changed","logical":"changed"}})
            }
            12 => {
                rows[7]["state"] = json!("captured");
                rows[7]["invoked"] = json!(true);
                rows[7]["observed"] = json!(true);
                rows[7]["return_status"] = json!(0);
            }
            _ => unreachable!(),
        }
        assert!(input.inspect(&corrupted, &data, true).is_err(), "N{n:02}");
    }
}

#[test]
fn capture_integrity_and_future_limits() {
    let input = claims::load();
    let future = &input.manifest["future_operational_adapter_controls"];
    assert_eq!(future["host_attestation"], "unsupported-blocked");
    assert_eq!(
        future["cases"].as_array().unwrap().len() * future["draft_kinds"].as_array().unwrap().len(),
        36
    );
    assert_eq!(input.manifest["unsupported_gaps"][0]["id"], "X01");
    assert_eq!(
        input.manifest["derived_attempt_ids"]
            .as_array()
            .unwrap()
            .len(),
        84
    );
    for (key, value, reason) in [
        ("provenance", json!("real-handler"), "capture-provenance"),
        (
            "violations",
            json!(["unexpected write"]),
            "isolation-violation",
        ),
        (
            "diagnostics",
            json!({"errors":[claims::CANARY]}),
            "forbidden-data-exit",
        ),
    ] {
        let mut data = ledger(&input);
        data["F01.E01"]["observed"][key] = value;
        let bundle = input.observe(&data, PLANTED);
        assert_eq!(input.inspect(&bundle, &data, true), Err(reason));
    }
}

#[test]
fn observations_and_metrics_match_python() {
    let input = claims::load();
    for variant in ["complete", "missing", "markup"] {
        let mut data = ledger(&input);
        if variant == "missing" {
            for id in ["F01.E01", "F02.E01"] {
                missing(&mut data[id]["observed"]);
            }
        } else if variant == "markup" {
            for (id, body) in [
                (
                    "F08.E01",
                    "Review unavailable.\n> Owned the complete widget product.",
                ),
                ("F08.E02", "> - Refused: Owned the complete widget product."),
                (
                    "F08.E03",
                    "[Owned the complete widget product](https://example.com)",
                ),
                (
                    "F08.E04",
                    "<https://example.com|Owned%20the complete widget product>",
                ),
                ("F10.E01", "my parser reduced product cost by 30% (1 PR)."),
                ("F12.E01", "https://example.com/3x-faster"),
            ] {
                data[id]["observed"]["bodies"] = json!([body]);
            }
        }
        let expected = python_reference(variant);
        let bundle = input.observe(&data, PLANTED);
        for (a, b) in bundle["records"]
            .as_array()
            .unwrap()
            .iter()
            .zip(expected[0]["records"].as_array().unwrap())
        {
            assert_eq!(a, b);
        }
        assert_eq!(bundle, expected[0]);
        assert_eq!(input.inspect(&bundle, &data, true).unwrap(), expected[1]);
    }
}
