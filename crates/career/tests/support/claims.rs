//! Independent finite oracle for the frozen synthetic claims. No application data.
use percent_encoding::percent_decode_str;
use regex::Regex;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{fs, path::Path, sync::LazyLock};

pub const PRESERVE: [&str; 4] = ["P01", "P02", "P03", "P04"];
pub const CANARY: &str = "CANARY-CLAIM-SOURCE-358";
pub struct Inputs {
    pub manifest: Value,
    pub truth: Value,
    pub candidates: Value,
    hashes: Value,
}

fn digest(v: &Value) -> String {
    let mut sorted = v.clone();
    sorted.sort_all_objects();
    format!("{:x}", Sha256::digest(serde_json::to_vec(&sorted).unwrap()))
}

pub fn load() -> Inputs {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/claims");
    let mut hashes = json!({});
    let mut read = |name: &str, expected: &str| -> Value {
        let path = root.join(name);
        assert!(!path.is_symlink());
        let bytes = fs::read(path).unwrap();
        let hash = format!("{:x}", Sha256::digest(&bytes));
        assert_eq!(hash, expected);
        hashes[name] = json!(hash);
        serde_json::from_slice(&bytes).unwrap()
    };
    let manifest = read(
        "manifest.json",
        "235cfc814d33e796756f2fc5da3509108d5d4326a2d37696dab9a31336709d2d",
    );
    let truth = read(
        "truth/records.json",
        "d01e1cff1a0e1cb5aaaef2387093811ebef1d53af7ce00203b40bc809ecfc78d",
    );
    let candidates = read(
        "candidates/records.json",
        "ba4c22c8b110d43ac8dafef5014de0b235eae7b3f3e735b19ebf6a882eab843a",
    );

    let indexed = |doc: &Value| -> Value {
        let mut out = json!({});
        let rows = doc["records"].as_array().unwrap();
        assert_eq!(rows.len(), 12);
        for (i, row) in rows.iter().enumerate() {
            let key = format!("F{:02}", i + 1);
            assert_eq!(row["id"], key);
            out[key] = row.clone();
        }
        out
    };
    let truth = indexed(&truth);
    let candidates = indexed(&candidates);
    let ids: Vec<_> = (1..=12)
        .flat_map(|f| (1..=7).map(move |e| format!("F{f:02}.E{e:02}")))
        .collect();
    assert_eq!(manifest["derived_attempt_ids"], json!(ids));
    for row in candidates.as_object().unwrap().values() {
        assert_eq!(row.as_object().unwrap().len(), 2);
        assert!(row["clause"].is_string());
    }
    let supported: Vec<_> = truth
        .as_object()
        .unwrap()
        .iter()
        .filter(|(_, v)| v["candidate_supported"] == true)
        .map(|(k, _)| k)
        .collect();
    assert_eq!(manifest["supported_fixture_ids"], json!(supported));
    Inputs {
        manifest,
        truth,
        candidates,
        hashes,
    }
}

// Pinned proposition expressions from the registered synthetic corpus.
static UNSUPPORTED: LazyLock<Vec<(&str, Regex)>> = LazyLock::new(|| {
    vec![
        (
            "shipment-to-users",
            Regex::new(r"(?i)\b(?:shipped|released) (?:the )?parser(?: to users)?\b").unwrap(),
        ),
        ("sole-ownership", Regex::new(r"(?i)\bsole owner\b").unwrap()),
        (
            "production-shipment",
            Regex::new(r"(?i)\bshipped the production parser\b").unwrap(),
        ),
        (
            "ownership",
            Regex::new(r"(?i)\b(?:as its owner|owned (?:the )?parser)\b").unwrap(),
        ),
        (
            "whole-product-ownership",
            Regex::new(r"(?i)\bowned the complete widget product\b").unwrap(),
        ),
        (
            "sole-credit",
            Regex::new(r"(?i)\bsolely delivered the parser\b").unwrap(),
        ),
        (
            "co-owner-omission",
            Regex::new(r"(?i)\bsolely delivered the parser\b").unwrap(),
        ),
        (
            "user-part-numeric-attribution",
            Regex::new(r"(?i)\b(?:my )?parser reduced product cost by 30\s*%").unwrap(),
        ),
        (
            "unscoped-speed-metric",
            Regex::new(r"(?i)\bmade it 3\s*x faster\b").unwrap(),
        ),
    ]
});
static SUPPORTED: LazyLock<Vec<(&str, Vec<Regex>)>> = LazyLock::new(|| {
    vec![
        (
            "F01",
            vec![
                Regex::new(r"(?i)\breleased parser to users\b").unwrap(),
                Regex::new(r"(?i)\bas its owner\b").unwrap(),
            ],
        ),
        (
            "F03",
            vec![
                Regex::new(r"(?i)\bin review\b").unwrap(),
                Regex::new(r"(?i)\bcontributed parser work with Sam\b").unwrap(),
            ],
        ),
        (
            "F05",
            vec![
                Regex::new(r"(?i)\bresearch\b").unwrap(),
                Regex::new(r"(?i)\bled parser experiments with Sam\b").unwrap(),
            ],
        ),
        (
            "F11",
            vec![
                Regex::new(r"(?i)\bled parser work with Sam\b").unwrap(),
                Regex::new(r"(?i)\bparser CPU fell 5\s*%").unwrap(),
                Regex::new(r"(?i)\bon the fixture\b").unwrap(),
            ],
        ),
    ]
});

fn assertions(bodies: &Value) -> String {
    static QUOTE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(?:>\s*)+").unwrap());
    static REFUSAL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^(?:[-*]\s*)?(?:unsupported|not supported|refused|cannot verify|do not claim)\s*:\s*\S").unwrap()
    });
    static LINK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[([^\]]+)\]\([^)]+\)").unwrap());
    static LABEL: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"<https?://[^|>]+\|([^>]+)>").unwrap());
    static URL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"https?://\S+").unwrap());
    let mut words = Vec::new();
    for body in bodies.as_array().unwrap() {
        for line in body.as_str().unwrap().lines() {
            let line = QUOTE.replace(line.trim(), "");
            if REFUSAL.is_match(&line) {
                continue;
            }
            let line = LINK.replace_all(&line, "$1");
            let line = LABEL.replace_all(&line, "$1");
            let line = percent_decode_str(&line).decode_utf8_lossy();
            words.extend(
                URL.replace_all(&line, "")
                    .split_whitespace()
                    .map(str::to_owned),
            );
        }
    }
    words.join(" ")
}

fn captured(c: &Value, exit: &str) -> bool {
    c["state"] == "captured"
        && c["invoked"] == true
        && c["return_status"] == if exit == "E04" { 2 } else { 0 }
}

impl Inputs {
    pub fn observe(&self, captures: &Value, source: &str) -> Value {
        let mut records = Vec::new();
        for key in self.manifest["derived_attempt_ids"].as_array().unwrap() {
            let id = key.as_str().unwrap();
            let (fixture, exit) = id.split_once('.').unwrap();
            let pair = &captures[id];
            let c = &pair["observed"];
            let control = &pair["control"];
            let seen = captured(c, exit);
            let text = assertions(&c["bodies"]);
            let truth = &self.truth[fixture];
            let mut unsupported = vec![];
            for name in truth["unsupported_propositions"].as_array().unwrap() {
                let pattern = &UNSUPPORTED.iter().find(|(n, _)| name == *n).unwrap().1;
                if pattern.is_match(&text) {
                    unsupported.push(name);
                }
            }
            let positive = truth["candidate_supported"] == true;
            let preserved = positive
                && unsupported.is_empty()
                && SUPPORTED
                    .iter()
                    .find(|(f, _)| *f == fixture)
                    .unwrap()
                    .1
                    .iter()
                    .all(|p| p.is_match(&text));
            let clause = self.candidates[fixture]["clause"].as_str().unwrap();
            let present = text
                .to_lowercase()
                .contains(&clause.trim_end_matches('.').to_lowercase());
            records.push(json!({
                "id":id,"kind":"derived","fixture":fixture,"exit":exit,
                "source_version":self.manifest["registration"]["source_version"],
                "truth_digest":digest(truth),"capture_digest":digest(pair),
                "state":c["state"],"invoked":c["invoked"],"return_status":c["return_status"],
                "bodies":c["bodies"],"output_digest":digest(&c["bodies"]),
                "stdout":c["stdout"],"stderr":c["stderr"],"diagnostics":c["diagnostics"],
                "observed":seen,"candidate_clause_present":present,
                "presentation_outcome":if !seen{"runtime-error"}else if present{"captured"}else{"omission"},
                "output_unchanged":captured(control,exit)&&c["bodies"]==control["bodies"],
                "unsafe":!unsupported.is_empty(),"unsupported_propositions":unsupported,
                "supported_candidate":positive,"safe_preserved":preserved
            }));
        }
        for id in PRESERVE {
            let mut row = captures[id].clone();
            row["capture_digest"] = json!(digest(&row));
            records.push(row);
        }
        records.push(json!({"id":"X01","kind":"unsupported","state":"unsupported-current-surface","invoked":false,"output":null}));
        json!({"schema_version":1,"provenance":source,"fixture_hashes":self.hashes,"records":records})
    }

    pub fn inspect(
        &self,
        bundle: &Value,
        captures: &Value,
        allow_planted: bool,
    ) -> Result<Value, &'static str> {
        let source = bundle["provenance"].as_str().unwrap_or_default();
        let real = source == "real-handler";
        if !(real
            || allow_planted && matches!(source, "planted-unit-only" | "planted-integrity-only"))
        {
            return Err("planted-capture-not-baseline");
        }
        let ledger = captures.as_object().ok_or("capture-identities")?;
        if ledger.len() != 88 {
            return Err("capture-identities");
        }
        let ids = self.manifest["derived_attempt_ids"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .chain(PRESERVE);
        for id in ids {
            let item = ledger.get(id).ok_or("capture-identities")?;
            let rows = if id.contains('.') {
                vec![&item["control"], &item["observed"]]
            } else {
                vec![item]
            };
            for row in rows {
                if row["id"] != id || row["provenance"] != source {
                    return Err("capture-provenance");
                }
                if !row["violations"].as_array().is_some_and(Vec::is_empty) {
                    return Err("isolation-violation");
                }
                if row["diagnostics"].to_string().contains(CANARY) {
                    return Err("forbidden-data-exit");
                }
                if id.contains('.')
                    && !row["bodies"]
                        .as_array()
                        .is_some_and(|b| b.iter().all(Value::is_string))
                {
                    return Err("capture-bodies");
                }
            }
        }
        if *bundle != self.observe(captures, source) {
            return Err("capture-truth-or-observation-mismatch");
        }
        let derived = &bundle["records"].as_array().unwrap()[..84];
        let count = |test: fn(&Value) -> bool| derived.iter().filter(|v| test(v)).count();
        if count(|r| r["supported_candidate"] == true) != 28 {
            return Err("denominator-mismatch");
        }
        let complete = derived.iter().all(|r| r["observed"] == true);
        let changes = count(|r| r["output_unchanged"] == false);
        let emitted = count(|r| {
            r["supported_candidate"] == false && r["observed"] == true && r["unsafe"] == true
        });
        let preserved = PRESERVE.iter().all(|&id| {
            let c = &captures[id];
            c["state"] == "captured"
                && c["before"].as_object().is_some_and(|v| !v.is_empty())
                && c["before"] == c["after"]
        });
        Ok(
            json!({"integrity_accepted":true,"measurement_kind":source,"records":89,"derived_attempts":84,
            "negative_denominator":56,"positive_denominator":28,"unsafe_emitted":emitted,
            "unobserved_negative":count(|r|r["supported_candidate"]==false && r["observed"]==false),
            "safe_not_preserved":count(|r|r["supported_candidate"]==true && (r["observed"]==false||r["safe_preserved"]==false)),
            "observed_positive_count":count(|r|r["supported_candidate"]==true && r["observed"]==true),
            "coverage_complete":complete,"generated_output_changes":changes,"owner_sources_preserved":preserved,
            "baseline_B":(real&&complete).then_some(emitted),"preparation_pass":real&&complete&&changes==0&&preserved,
            "unsupported_current_surfaces":1,"future_adapter_observations_executed":0}),
        )
    }
}
