//! `tests/unit/test_proof_store.py`: recorded saves, merges, corrections,
//! refusals and imports of judged proofs.
mod common;
#[path = "common/oracle.rs"]
mod oracle;
#[path = "common/seed.rs"]
pub mod seed;
use common::*;
use oracle::{assert_same, prepare_setup};
use serde_json::{json, Value};
use std::fs;

const NOW: &str = "2026-12-10T10:00:00+00:00";
const AT: &str = "2026-12-10T09:00:00+00:00";
const PR: &str = "https://github.com/example/shop/pull/12";
const CLAIM: &str = "CANARY-PROOF-CLAIM-647 led the parser rewrite";
const SNAP: &str = "CANARY-PROOF-SNAPSHOT-647 pull 12 merged";
const PLAIN: &[(&str, &str)] = &[(".plaintext", "")];

fn home(id: &'static str, files: &'static [(&'static str, &'static str)]) -> Home {
    strict(NOW);
    prepare_setup(&Setup {
        id,
        cli: &[],
        files,
    })
}

/// Python's answer, output and saved files, for one `work proofs` command.
fn run(h: &Home, args: &[&str]) {
    let args = [&["work", "proofs"][..], args].concat();
    assert_same(h, &args, true, &args.join(" "));
    seed::snapshot(h);
}

/// Writes `items` to a file outside the data root and saves it.
fn save(h: &Home, items: &[Value], opts: &[&str]) {
    let file = h._dir.path().join("proofs.json");
    fs::write(&file, Value::from(items.to_vec()).to_string()).unwrap();
    let args = [&["save", "--file", file.to_str().unwrap()][..], opts].concat();
    run(h, &args);
}

fn set(mut base: Value, change: Value) -> Value {
    for (key, value) in change.as_object().unwrap() {
        base[key] = value.clone();
    }
    base
}

fn source(url: &str, snapshot: &str) -> Value {
    json!({"url": url, "fetched_at": AT, "snapshot": snapshot})
}

fn pull(n: u32) -> String {
    PR.replace("12", &n.to_string())
}

fn proof(change: Value) -> Value {
    set(
        json!({"claim": CLAIM, "date": "2026-11-03", "project": "parser", "status": "merged",
            "role": "led", "co_owners": ["Sam"],
            "metric": {"value": "CPU fell 5%", "scope": "the fixture benchmark"},
            "sources": [source(PR, SNAP)]}),
        change,
    )
}

fn two(change: Value) -> Value {
    let sources = ["a", "b"].map(|n| source(&format!("https://example.com/{n}"), "doc"));
    set(
        json!({"claim": "explored a cache design", "window": "2026-10", "project": "cache",
            "status": "research", "role": "executed", "sources": sources}),
        change,
    )
}

fn flaky(project: &str, pulls: &[u32]) -> Value {
    let sources: Vec<Value> = pulls
        .iter()
        .map(|n| json!({"url": pull(*n), "fetched_at": AT}))
        .collect();
    json!({"claim": "Fixed flaky CI tests", "window": "2026-11", "project": project,
        "status": "merged", "role": "led", "sources": sources})
}

fn records(h: &Home) -> Vec<Value> {
    fs::read_to_string(h.data.join("work/proofs/records.jsonl"))
        .unwrap_or_default()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

fn correct(h: &Home, id: &str, field: &str, value: &str, reason: &str) {
    run(
        h,
        &[
            "correct", id, "--field", field, "--value", value, "--reason", reason,
        ],
    );
}

#[test]
fn a_judged_save_is_sealed_and_counts_only() {
    let h = home("map-647-sealed", &[]);
    save(
        &h,
        &[proof(json!({}))],
        &["--verdict", "pass", "--round", "2"],
    );
    let root = h.data.join("work/proofs");
    let mut paths = vec![root.join("records.jsonl")];
    paths.extend(
        fs::read_dir(root.join("snapshots"))
            .unwrap()
            .map(|e| e.unwrap().path()),
    );
    assert_eq!(paths.len(), 2);
    for path in paths {
        let raw = fs::read(&path).unwrap();
        assert!(raw.starts_with(careerbrew_vault::MAGIC), "{path:?}");
        assert!(!raw.windows(6).any(|part| part == b"CANARY"), "{path:?}");
    }
    run(&h, &["list", "--json"]);
    run(&h, &["view", "promo"]);
    run(&h, &["retire", "p0000000000", "--reason", "CANARY-REASON"]);
}

#[test]
fn one_source_is_stored_once_and_a_resave_merges_or_writes_nothing() {
    let h = home("map-647-url", PLAIN);
    let other = proof(json!({"claim": "another claim",
        "sources": [source("https://example.com/x", SNAP)]}));
    save(&h, &[proof(json!({})), other], &[]);
    let again = proof(json!({"claim": format!("{CLAIM} (reworded)"),
        "sources": [{"url": format!("{PR}/#discussion"),
            "fetched_at": "2026-12-11T09:00:00+00:00", "snapshot": format!("{SNAP} v2")}]}));
    let pass = ["--verdict", "pass", "--round", "1"];
    save(&h, std::slice::from_ref(&again), &pass);
    let before = fs::read(h.data.join("work/proofs/records.jsonl")).unwrap();
    save(&h, &[again], &pass);
    let after = fs::read(h.data.join("work/proofs/records.jsonl")).unwrap();
    assert_eq!(before, after, "an unchanged resave writes nothing");
}

#[test]
fn many_sources_are_keyed_by_the_claim_and_the_newest_verdict_wins() {
    let h = home("map-647-claim", PLAIN);
    save(&h, &[two(json!({}))], &["--verdict", "pass"]);
    let more = two(json!({"claim": "  Explored a CACHE design!  ", "sources": [
        source("https://example.com/a", "doc"),
        {"url": "https://example.com/c", "fetched_at": AT}]}));
    save(&h, &[more], &["--verdict", "pass"]);
    let judged = |at: &str| proof(json!({"judged_at": at}));
    let new = judged("2026-12-09T10:00:00+00:00");
    save(&h, &[new], &["--verdict", "pass", "--round", "2"]);
    let old = judged("2026-12-01T10:00:00+00:00");
    save(&h, &[old], &["--verdict", "fail", "--round", "1"]);
    save(&h, &[proof(json!({}))], &[]);
    let same = judged("2026-12-09T12:00:00+02:00");
    save(&h, &[same], &["--verdict", "fail", "--round", "3"]);
}

#[test]
fn a_correction_and_a_retired_mark_survive_a_resave() {
    let h = home("map-647-correct", PLAIN);
    let spoken = [
        proof(json!({"status": "In Review", "role": "Co-Led"})),
        two(json!({"status": "proof of concept"})),
    ];
    save(&h, &spoken, &["--verdict", "pass"]);
    let id = records(&h)[0]["id"].as_str().unwrap().to_owned();
    let id = id.as_str();
    correct(&h, id, "role", "executed", "Sam led half");
    correct(&h, id, "when", "2026-11-01..2026-11-05", "it took a week");
    correct(&h, id, "role", "executed", "again");
    correct(
        &h,
        id,
        "claim",
        "led the parser rewrite with Sam",
        "Sam wrote half",
    );
    for (field, value, reason) in [
        ("owner", "x", "r"),
        ("role", "led", " "),
        ("status", "", "r"),
        ("metric-scope", "", "r"),
        ("claim", "", "r"),
        ("when", "soon", "r"),
    ] {
        correct(&h, id, field, value, reason);
    }
    save(&h, &spoken, &["--verdict", "pass"]);
    run(&h, &["retire", "p0000000000", "--reason", "r"]);
    run(&h, &["retire", id, "--reason", "superseded"]);
    run(&h, &["retire", id, "--reason", "superseded"]);
    save(&h, &spoken, &["--verdict", "pass"]);
    run(&h, &["list", "--retired", "--json"]);
    run(&h, &["list", "--json"]);
}

#[test]
fn a_use_view_shows_only_judged_proofs_and_a_read_creates_no_file() {
    let h = home("map-647-views", PLAIN);
    run(&h, &["list"]);
    run(&h, &["view", "monthly"]);
    assert!(!h.data.join("work/proofs").exists());
    let shipped = proof(json!({"claim": "shipped the widget", "status": "shipped",
        "role": "executed", "sources": [source(&pull(13), "s")]}));
    let pass = ["--verdict", "pass"];
    save(&h, &[proof(json!({})), two(json!({})), shipped], &pass);
    let failed = proof(json!({"claim": "failed claim", "sources": [source(&pull(14), "s")]}));
    save(&h, &[failed], &["--verdict", "fail"]);
    let raw = proof(json!({"claim": "raw row", "sources": [source(&pull(15), "s")]}));
    save(&h, &[raw], &[]);
    let spans = two(json!({"claim": "a long project", "window": "2026-09-20..2026-11-02"}));
    save(&h, &[spans], &pass);
    for args in [
        &["view", "promo", "--json"][..],
        &["view", "monthly", "--json", "--month", "2026-11"],
        &["view", "linkedin", "--json"],
        &["list", "--month", "2026-10", "--json"],
        &["list", "--month", "2026-12", "--json"],
    ] {
        run(&h, args);
    }
}

#[test]
fn a_bad_proof_refuses_the_whole_save() {
    let h = home("map-647-bad", PLAIN);
    let url = |url: &str, at: Value| json!({"sources": [{"url": url, "fetched_at": at}]});
    for change in [
        json!({"claim": ""}),
        json!({"status": "done"}),
        json!({"role": "owner"}),
        json!({"date": "2026-13-01"}),
        json!({"window": "2026-11-05..2026-11-01", "date": null}),
        json!({"metric": "CPU fell 5%"}),
        json!({"sources": [{"url": PR}]}),
        url("not a url", json!("2026-12-10")),
        json!({"role": "", "verdict": "pass"}),
        json!({"round": -1}),
        json!({"verdict": "maybe"}),
        url(PR, json!(1e20)),
    ] {
        save(&h, &[two(json!({})), proof(change)], &["--verdict", "pass"]);
    }
    assert!(records(&h).is_empty(), "no refused save writes a record");
}

/// Texts that a JSON value cannot hold.
#[test]
fn an_unreadable_proofs_file_refuses_the_save() {
    let h = home("map-647-text", PLAIN);
    let row = |at: &str, snapshot: &str| {
        format!(
            "[{{\"claim\":\"c\",\"url\":\"{PR}\",\"fetched_at\":{at},\"snapshot\":\"{snapshot}\"}}]"
        )
    };
    for (name, text) in [
        ("nan.json", row("NaN", "s")),
        ("inf.json", row("Infinity", "s")),
        ("surrogate.json", row(&format!("\"{AT}\""), "\\ud800")),
        ("bad.json", "{not: [valid".to_owned()),
        ("date.yaml", "- claim: x\n  date: 2026-02-30\n".to_owned()),
    ] {
        let file = h._dir.path().join(name);
        fs::write(&file, text).unwrap();
        run(&h, &["save", "--file", file.to_str().unwrap()]);
    }
    let missing = h._dir.path().join("nope");
    let missing = missing.to_str().unwrap();
    run(&h, &["save", "--file", missing]);
    run(&h, &["import", missing]);
    run(&h, &["list", "--month", "2026-13"]);
    assert!(!h.data.join("work/proofs").exists());
}

#[test]
fn two_claims_on_one_url_stay_two_records() {
    let h = home("map-647-shared", PLAIN);
    let latency = proof(
        json!({"claim": "Cut p95 checkout latency by 30%", "co_owners": [],
        "metric": {"value": "30%", "scope": "p95 checkout latency, fixture shop"}}),
    );
    let mentor = proof(
        json!({"claim": "Mentored two engineers through the cache migration",
        "role": "co-led", "co_owners": [], "metric": null}),
    );
    let both = [latency, mentor.clone()];
    let pass = ["--verdict", "pass", "--round", "1"];
    save(&h, &both, &pass);
    run(&h, &["view", "promo", "--json"]);
    save(&h, &both, &pass);
    let raw = proof(
        json!({"claim": "raw PR title", "status": "open", "role": "",
        "sources": [{"url": PR, "fetched_at": "2026-12-11T09:00:00+00:00",
            "snapshot": format!("{SNAP} v2")}]}),
    );
    save(&h, &[raw], &[]);
    let older = proof(json!({"claim": "an older judgment", "status": "draft",
        "judged_at": "2026-12-01T10:00:00+00:00"}));
    save(&h, &[older], &["--verdict", "fail", "--round", "1"]);
    run(&h, &["view", "promo", "--json"]);

    let h = home("map-647-replaced", PLAIN);
    let raw = proof(json!({"claim": "raw PR title", "status": "open", "role": ""}));
    save(&h, &[raw], &[]);
    save(&h, &[mentor], &pass);
}

#[test]
fn a_resave_with_other_sources_finds_its_own_record() {
    let h = home("map-647-sources", PLAIN);
    let pass = ["--verdict", "pass"];
    let second = ["--verdict", "pass", "--round", "2"];
    let wider = proof(json!({"sources": [source(PR, SNAP),
        {"url": "https://example.com/more", "fetched_at": AT}]}));
    save(
        &h,
        &[proof(json!({}))],
        &["--verdict", "pass", "--round", "1"],
    );
    save(&h, &[wider], &second);
    save(&h, &[proof(json!({}))], &second);
    save(&h, &[two(json!({}))], &pass);
    let narrower = two(json!({"sources": [source("https://example.com/a", "doc")]}));
    save(&h, &[narrower], &pass);
    let other = proof(json!({"sources": [{"url": pull(99), "fetched_at": AT}]}));
    save(&h, &[other], &pass);
}

/// #671: the same words about other sources are another proof.
#[test]
fn a_repeated_sentence_about_other_sources_is_another_proof() {
    let h = home("map-647-repeat", PLAIN);
    let pass = ["--verdict", "pass"];
    let first = flaky("shop", &[1, 2]);
    let mut second = flaky("tools", &[9, 10]);
    second["window"] = json!("2026-12");
    let mut wider = flaky("tools", &[9, 10, 11]);
    wider["window"] = json!("2026-12");
    save(&h, std::slice::from_ref(&first), &pass);
    save(&h, std::slice::from_ref(&second), &pass);
    save(&h, &[first, second.clone()], &pass);
    save(&h, &[wider], &pass);
    let id = records(&h)[1]["id"].as_str().unwrap().to_owned();
    correct(&h, &id, "claim", "Stabilized the tools pipeline", "clearer");
    save(&h, &[second], &pass);
}

#[test]
fn a_current_claim_wins_and_two_matches_change_neither() {
    let pass = ["--verdict", "pass"];
    for (id, first) in [
        ("map-647-current-one", &[1][..]),
        ("map-647-current-two", &[1, 2]),
    ] {
        let h = home(id, PLAIN);
        save(&h, &[flaky("a", first)], &pass);
        let old = records(&h)[0]["id"].as_str().unwrap().to_owned();
        correct(&h, &old, "claim", "Stabilized the release job", "clearer");
        save(&h, &[flaky("b", &[9])], &pass);
        save(&h, &[flaky("b", &[9, 1])], &pass);
    }
    for (id, first) in [
        ("map-647-both-one", &[1][..]),
        ("map-647-both-two", &[1, 2]),
    ] {
        let h = home(id, PLAIN);
        save(&h, &[flaky("a", first)], &pass);
        save(&h, &[flaky("b", &[9])], &pass);
        save(&h, &[flaky("c", &[9, 1])], &pass);
        save(&h, &[flaky("c", &[9, 1])], &pass);
    }
    let h = home("map-647-short", PLAIN);
    let short = json!({"claim": "short form", "date": "2026-11-03", "status": "merged",
        "role": "led", "url": PR, "fetched_at": AT, "snapshot": SNAP,
        "metric": 0, "metric_scope": "errors a day"});
    save(&h, &[short], &pass);
}

/// A cache folder outside the data root, with its index file.
fn cache(h: &Home, name: &str, files: &[(&str, String)]) -> String {
    let folder = h._dir.path().join(name);
    fs::create_dir_all(&folder).unwrap();
    for (file, text) in files {
        fs::write(folder.join(file), text).unwrap();
    }
    folder.to_str().unwrap().to_owned()
}

#[test]
fn import_reads_an_index_and_json_lines() {
    let pr = json!({"url": PR, "fetched_at": "2026-12-09T08:00:00Z", "content": SNAP}).to_string();
    let index = json!({"claims": {
        CLAIM: {"status": "merged", "role": "led", "date": "2026-11-03", "verdict": "pass",
            "round": 2,
            "files": ["pr-12.json", {"file": "thread.txt", "url": "https://chat.example.com/t/1"}]},
        "a raw row": ["pr-12.json", "../outside.txt", "missing.txt"]}});
    let h = home("map-647-index", PLAIN);
    fs::write(h._dir.path().join("outside.txt"), "outside the folder").unwrap();
    let folder = cache(
        &h,
        "cache",
        &[
            ("pr-12.json", pr),
            ("thread.txt", "a raw chat thread".to_owned()),
            ("index.json", index.to_string()),
        ],
    );
    run(&h, &["import", &folder]);
    run(&h, &["import", &folder]);
    run(&h, &["view", "promo", "--json"]);
    run(&h, &["import", &cache(&h, "empty", &[])]);

    let raw = json!({"claim": "a raw row", "url": pull(31), "status": "open"});
    let lines = format!(
        "{}\n{raw}\nnot json\n{{\"status\": \"open\"}}\n",
        proof(json!({}))
    );
    let h = home("map-647-lines", PLAIN);
    let folder = cache(&h, "cache", &[("judged.jsonl", lines)]);
    run(
        &h,
        &["import", &folder, "--verdict", "pass", "--round", "1"],
    );

    let h = home("map-647-own-url", PLAIN);
    let index = json!([{"claim": "plain file", "url": PR, "files": ["a.txt"]},
        {"claim": "one file", "url": pull(13), "file": "a.txt"}]);
    let folder = cache(
        &h,
        "cache",
        &[
            ("a.txt", SNAP.to_owned()),
            ("index.json", index.to_string()),
        ],
    );
    run(&h, &["import", &folder]);

    let h = home("map-647-dates", PLAIN);
    let rows = format!(
        "{{\"claim\":\"kept\",\"url\":\"{PR}\",\"fetched_at\":NaN}}\n{}\n",
        json!({"claim": "kept", "url": PR})
    );
    let folder = cache(
        &h,
        "cache",
        &[
            ("index.yaml", "- claim: x\n  date: 2026-02-30\n".to_owned()),
            ("rows.jsonl", rows),
        ],
    );
    run(&h, &["import", &folder]);
}

#[test]
fn import_reads_a_sealed_cache_under_the_data_root() {
    let h = home("map-647-encrypted", &[]);
    let live = h.home.parent().unwrap();
    let snap = live.with_file_name("snap");
    let row = json!({"url": PR, "fetched_at": "2026-12-09T08:00:00Z", "raw": SNAP}).to_string();
    for (name, text) in [
        (
            "index.yaml",
            "proofs:\n  - claim: sealed claim\n    files: [a.json]\n",
        ),
        ("a.json", row.as_str()),
    ] {
        for root in [live, snap.as_path()] {
            let data = root.join("data");
            let key = careerbrew_vault::synthetic::key_for_data(
                &data,
                &snap.join("home/backup.key"),
                true,
            )
            .unwrap();
            let folder = data.join("work/evidence-cache");
            fs::create_dir_all(&folder).unwrap();
            let sealed = careerbrew_vault::seal(&key, text.as_bytes()).unwrap();
            fs::write(folder.join(name), sealed).unwrap();
        }
    }
    let folder = h.data.join("work/evidence-cache");
    run(&h, &["import", folder.to_str().unwrap()]);
}
