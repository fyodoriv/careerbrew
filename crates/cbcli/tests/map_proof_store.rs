//! Native proof store checks (#2088 Part A): the durable
//! store of judged proofs (US-129). The expected values are the ones the Python
//! tests assert. Synthetic data only.
mod port_home;
use port_home::{Home, Ran};
use serde_json::{json, Value};
use std::path::PathBuf;

const NOW: &str = "2026-12-10T10:00:00+00:00";
const PR: &str = "https://github.com/example/shop/pull/12";
const CLAIM: &str = "CANARY-PROOF-CLAIM-647 led the parser rewrite";
const SNAP: &str = "CANARY-PROOF-SNAPSHOT-647 pull 12 merged";
const LATENCY: &str = "Cut p95 checkout latency by 30%";
const MENTOR: &str = "Mentored two engineers through the cache migration";
const READ: &str = "2026-12-10T09:00:00+00:00";

/// A home where business text may show, so a test can read what was saved.
struct Fx(Home);

fn open() -> Fx {
    Fx(Home::new(&[]))
}

/// `open` with a plugin that grants business text on a pipe.
fn granted() -> Fx {
    Fx(Home::new(&[
        (
            "plugins.lock.json",
            r#"{"plugins":{"acme":{"name":"acme","origin":"plugin:acme","commands":[]}}}"#,
        ),
        (
            "plugins/acme/careerbrew-plugin.yaml",
            "name: acme\nversion: 1.0.0\npolicy:\n  agent_may_read_business: true\n",
        ),
    ]))
}

fn proof(change: Value) -> Value {
    let mut base = json!({
        "claim": CLAIM, "date": "2026-11-03", "project": "parser", "status": "merged",
        "role": "led", "co_owners": ["Sam"],
        "metric": {"value": "CPU fell 5%", "scope": "the fixture benchmark"},
        "sources": [{"url": PR, "fetched_at": READ, "snapshot": SNAP}],
    });
    merge(&mut base, change);
    base
}

fn two(change: Value) -> Value {
    let source = |name: &str| json!({"url": format!("https://example.com/{name}"), "fetched_at": READ, "snapshot": "doc"});
    let mut base = json!({
        "claim": "explored a cache design", "window": "2026-10", "project": "cache",
        "status": "research", "role": "executed", "sources": [source("a"), source("b")],
    });
    merge(&mut base, change);
    base
}

fn merge(base: &mut Value, change: Value) {
    for (key, value) in change.as_object().unwrap() {
        base[key] = value.clone();
    }
}

fn pull(number: u32) -> String {
    PR.replace("12", &number.to_string())
}

fn one_source(url: &str) -> Value {
    json!([{"url": url, "fetched_at": READ}])
}

impl Fx {
    fn run(&self, args: &[&str]) -> Ran {
        self.0.run(NOW, &[&["work", "proofs"][..], args].concat())
    }
    fn ok(&self, args: &[&str]) -> String {
        self.0.ok(NOW, &[&["work", "proofs"][..], args].concat())
    }
    fn json(&self, args: &[&str]) -> Value {
        serde_json::from_str(&self.ok(args)).unwrap()
    }
    fn file(&self, name: &str, text: &str) -> PathBuf {
        let path = self.0.base.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        path
    }
    fn save_args(&self, items: &[Value], extra: &[&str]) -> Ran {
        let file = self.file("save.json", &json!(items).to_string());
        self.run(&[&["save", "--file", file.to_str().unwrap()][..], extra].concat())
    }
    /// The counts and ids of one save that must succeed.
    fn save(&self, items: &[Value], extra: &[&str]) -> Value {
        let (code, out, err) = self.save_args(items, &[extra, &["--json"]].concat());
        assert_eq!(code, 0, "{out}{err}");
        serde_json::from_str(&out).unwrap()
    }
    fn pass(&self, items: &[Value]) -> Value {
        self.save(items, &["--verdict", "pass"])
    }
    fn records(&self) -> Vec<Value> {
        let path = self.0.data.join("work/proofs/records.jsonl");
        match std::fs::read_to_string(path) {
            Ok(text) => text
                .lines()
                .map(|line| serde_json::from_str(line).unwrap())
                .collect(),
            Err(_) => Vec::new(),
        }
    }
    fn only(&self) -> Value {
        let mut records = self.records();
        assert_eq!(records.len(), 1, "{records:?}");
        records.remove(0)
    }
    fn snapshot(&self, sha: &Value) -> String {
        self.0.read(&format!(
            "work/proofs/snapshots/{}.txt",
            sha.as_str().unwrap()
        ))
    }
    fn correct(&self, id: &str, field: &str, value: &str, reason: &str) -> Ran {
        self.run(&[
            "correct", id, "--field", field, "--value", value, "--reason", reason,
        ])
    }
    fn retire(&self, id: &str) -> String {
        self.ok(&["retire", id, "--reason", "superseded"])
    }
    fn count(&self, filters: &[&str]) -> Vec<Value> {
        let got = self.json(&[&["list", "--json"][..], filters].concat());
        got["proofs"].as_array().unwrap().clone()
    }
    fn view(&self, args: &[&str]) -> Value {
        self.json(&[&["view"][..], args, &["--json"]].concat())
    }
}

fn counts(got: &Value) -> (u64, u64, u64) {
    let number = |key: &str| got[key].as_u64().unwrap();
    (number("added"), number("merged"), number("unchanged"))
}

fn first_id(got: &Value) -> String {
    got["ids"][0].as_str().unwrap().to_owned()
}

fn field(rows: &[Value], key: &str) -> Vec<String> {
    rows.iter()
        .map(|row| row[key].as_str().unwrap().to_owned())
        .collect()
}

/// The group names of a view and the claims under each.
fn groups(view: &Value) -> Vec<(String, Vec<String>)> {
    view["groups"]
        .as_array()
        .unwrap()
        .iter()
        .map(|group| {
            (
                group["name"].as_str().unwrap().to_owned(),
                field(group["rows"].as_array().unwrap(), "claim"),
            )
        })
        .collect()
}

#[test]
fn a_judge_pass_saves_one_record_with_its_fields_and_snapshot() {
    let fx = open();
    let got = fx.save(&[proof(json!({}))], &["--verdict", "pass", "--round", "2"]);
    assert_eq!((counts(&got), &got["snapshots"]), ((1, 0, 0), &json!(1)));
    let rec = fx.only();
    for (key, value) in [
        ("claim", json!(CLAIM)),
        ("start", json!("2026-11-03")),
        ("end", json!("2026-11-03")),
        ("project", json!("parser")),
        ("status", json!("merged")),
        ("role", json!("led")),
        ("co_owners", json!(["Sam"])),
        ("metric", json!("CPU fell 5%")),
        ("metric_scope", json!("the fixture benchmark")),
        ("verdict", json!("pass")),
        ("round", json!(2)),
        ("judged_at", json!(NOW)),
    ] {
        assert_eq!(rec[key], value, "{key}");
    }
    assert_eq!(rec["sources"].as_array().unwrap().len(), 1);
    let source = &rec["sources"][0];
    assert_eq!(
        (&source["url"], &source["fetched_at"]),
        (&json!(PR), &json!(READ))
    );
    assert_eq!(fx.snapshot(&source["snapshot"]), SNAP);
}

#[test]
fn a_saved_record_and_its_snapshot_are_encrypted() {
    let fx = open();
    std::fs::remove_file(fx.0.data.join(".plaintext")).unwrap();
    fx.save(&[proof(json!({}))], &["--verdict", "pass"]);
    let folder = fx.0.data.join("work/proofs");
    let snapshots = std::fs::read_dir(folder.join("snapshots")).unwrap();
    let mut paths = vec![folder.join("records.jsonl")];
    paths.extend(snapshots.map(|entry| entry.unwrap().path()));
    assert_eq!(paths.len(), 2);
    for path in paths {
        let raw = std::fs::read(&path).unwrap();
        assert!(raw.starts_with(careerbrew_vault::MAGIC), "{path:?}");
        assert!(!raw.windows(6).any(|part| part == b"CANARY"), "{path:?}");
    }
}

#[test]
fn the_same_source_text_is_stored_once() {
    let fx = open();
    let other = proof(json!({"claim": "another claim",
        "sources": [{"url": "https://example.com/x", "fetched_at": READ, "snapshot": SNAP}]}));
    assert_eq!(fx.pass(&[proof(json!({})), other])["snapshots"], 1);
    let folder = fx.0.data.join("work/proofs/snapshots");
    assert_eq!(std::fs::read_dir(folder).unwrap().count(), 1);
}

#[test]
fn a_single_source_proof_is_keyed_by_its_url_and_a_resave_merges() {
    let fx = open();
    fx.save(&[proof(json!({}))], &["--verdict", "unjudged"]);
    let reworded = format!("{CLAIM} (reworded)");
    let again = proof(json!({"claim": reworded,
        "sources": [{"url": format!("{PR}/#discussion"), "fetched_at": "2026-12-11T09:00:00+00:00",
            "snapshot": format!("{SNAP} v2")}]}));
    let got = fx.save(&[again], &["--verdict", "pass", "--round", "1"]);
    assert_eq!(counts(&got), (0, 1, 0));
    let rec = fx.only();
    assert_eq!(rec["key"], format!("url:{PR}"));
    assert_eq!(rec["claim"], reworded);
    assert_eq!(
        (&rec["verdict"], &rec["round"]),
        (&json!("pass"), &json!(1))
    );
    let history = rec["history"].as_array().unwrap();
    let has = |kind: &str, field: Value| {
        history
            .iter()
            .any(|entry| entry["kind"] == kind && entry["field"] == field)
    };
    assert!(has("merge", json!("claim")) && has("source", json!("refetched")));
    assert!(has("verdict", Value::Null));
    let old = history
        .iter()
        .find(|entry| entry["field"] == "refetched")
        .unwrap();
    assert_eq!(fx.snapshot(&old["old"]["snapshot"]), SNAP);
}

#[test]
fn a_multi_source_proof_is_keyed_by_its_claim_and_merges_sources() {
    let fx = open();
    fx.pass(&[two(json!({}))]);
    let more = two(json!({"claim": "  Explored a CACHE design!  ", "sources": [
        {"url": "https://example.com/a", "fetched_at": READ, "snapshot": "doc"},
        {"url": "https://example.com/c", "fetched_at": READ}]}));
    assert_eq!(counts(&fx.pass(&[more])).1, 1);
    let rec = fx.only();
    assert_eq!(rec["key"], "claim:explored a cache design");
    assert_eq!(
        field(rec["sources"].as_array().unwrap(), "url"),
        ["a", "b", "c"].map(|name| format!("https://example.com/{name}"))
    );
}

#[test]
fn an_unchanged_resave_writes_nothing() {
    let fx = open();
    let extra = ["--verdict", "pass", "--round", "1"];
    fx.save(&[proof(json!({}))], &extra);
    let path = fx.0.data.join("work/proofs/records.jsonl");
    let before = std::fs::read(&path).unwrap();
    assert_eq!(counts(&fx.save(&[proof(json!({}))], &extra)), (0, 0, 1));
    assert_eq!(std::fs::read(&path).unwrap(), before);
}

#[test]
fn the_newest_verdict_wins_and_unjudged_replaces_none() {
    let fx = open();
    let at = |time: &str| proof(json!({"judged_at": time}));
    let state = || (fx.only()["verdict"].clone(), fx.only()["round"].clone());
    fx.save(
        &[at("2026-12-09T10:00:00+00:00")],
        &["--verdict", "pass", "--round", "2"],
    );
    fx.save(
        &[at("2026-12-01T10:00:00+00:00")],
        &["--verdict", "fail", "--round", "1"],
    );
    fx.save(&[proof(json!({}))], &["--verdict", "unjudged"]);
    assert_eq!(state(), (json!("pass"), json!(2)));
    // The same instant as the stored one: the later save wins.
    fx.save(
        &[at("2026-12-09T12:00:00+02:00")],
        &["--verdict", "fail", "--round", "3"],
    );
    assert_eq!(state(), (json!("fail"), json!(3)));
    let old: Vec<Value> = fx.only()["history"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|entry| entry["kind"] == "verdict")
        .map(|entry| entry["old"]["verdict"].clone())
        .collect();
    assert_eq!(old, [json!("pass")]);
}

#[test]
fn a_correction_keeps_the_old_value_and_survives_a_resave() {
    let fx = open();
    let id = first_id(&fx.pass(&[proof(json!({}))]));
    let (code, out, _) = fx.correct(&id, "role", "co-led", "Sam led half");
    assert_eq!(code, 0, "{out}");
    assert!(
        out.contains("role corrected") && out.contains("(1 correction(s))"),
        "{out}"
    );
    let (_, out, _) = fx.correct(&id, "when", "2026-11-01..2026-11-05", "it took a week");
    assert!(out.contains("(2 correction(s))"), "{out}");
    // The judge saves the old role again.
    fx.pass(&[proof(json!({}))]);
    let rec = fx.only();
    assert_eq!(rec["role"], "co-led");
    assert_eq!(
        (&rec["start"], &rec["end"]),
        (&json!("2026-11-01"), &json!("2026-11-05"))
    );
    assert_eq!(
        rec["history"][0],
        json!({"at": NOW, "kind": "correct", "field": "role", "old": "led", "reason": "Sam led half"})
    );
    assert_eq!(
        rec["history"][1]["old"],
        json!(["2026-11-03", "2026-11-03"])
    );
    let (_, out, _) = fx.correct(&id, "role", "co-led", "again");
    assert!(out.contains("nothing changed"), "{out}");
}

#[test]
fn a_retired_proof_stays_in_the_file_and_readers_skip_it() {
    let fx = open();
    let id = first_id(&fx.pass(&[proof(json!({})), two(json!({}))]));
    assert!(fx.retire(&id).contains("retired; it stays in the store"));
    assert!(fx.retire(&id).contains("already retired; nothing changed"));
    let records = fx.records();
    assert_eq!(records.len(), 2);
    assert_eq!(
        records[0]["retired"],
        json!({"at": NOW, "reason": "superseded"})
    );
    let listed = field(&fx.count(&[]), "id");
    assert!(!listed.is_empty() && !listed.contains(&id));
    assert!(field(&fx.count(&["--retired"]), "id").contains(&id));
    assert_eq!(fx.view(&["promo"])["count"], 1);
    // A save does not bring it back.
    assert_eq!(fx.pass(&[proof(json!({}))])["retired"], 1);
}

#[test]
fn a_list_filters_by_month_project_role_status_and_verdict() {
    let fx = granted();
    fx.pass(&[proof(json!({})), two(json!({}))]);
    let raw = pull(31);
    fx.save(
        &[json!({"claim": "raw row", "url": raw, "status": "open",
            "sources": [{"url": raw, "fetched_at": "2026-12-10T09:00:00Z"}]})],
        &[],
    );
    assert_eq!(fx.count(&[]).len(), 3);
    let of = |filters: &[&str], key: &str| field(&fx.count(filters), key);
    assert_eq!(of(&["--month", "2026-10"], "project"), ["cache"]);
    assert_eq!(of(&["--month", "2026-11"], "project"), ["parser"]);
    assert_eq!(of(&["--project", "PARSER"], "project"), ["parser"]);
    assert_eq!(of(&["--role", "executed"], "role"), ["executed"]);
    assert_eq!(of(&["--status", "open"], "status"), ["open"]);
    assert_eq!(of(&["--verdict", "unjudged"], "verdict"), ["unjudged"]);
    fx.pass(&[two(
        json!({"claim": "a long project", "window": "2026-09-20..2026-11-02"}),
    )]);
    assert_eq!(fx.count(&["--month", "2026-10"]).len(), 2);
    assert_eq!(fx.count(&["--month", "2026-12"]).len(), 0);
}

#[test]
fn the_use_views_show_only_judged_proofs_in_their_groups() {
    let fx = granted();
    fx.0.write("sensitive-terms.txt", "parser\n");
    let at = |number: u32| one_source(&pull(number));
    let widget = proof(json!({"claim": "shipped the widget", "status": "shipped",
        "role": "executed", "sources": at(13)}));
    fx.pass(&[proof(json!({})), two(json!({})), widget]);
    fx.save(
        &[proof(json!({"claim": "failed claim", "sources": at(14)}))],
        &["--verdict", "fail"],
    );
    fx.save(
        &[proof(json!({"claim": "raw row", "sources": at(15)}))],
        &[],
    );
    let size = |view: &Value| {
        groups(view)
            .into_iter()
            .map(|(name, rows)| (name, rows.len()))
            .collect::<Vec<_>>()
    };
    let promo = fx.view(&["promo"]);
    assert_eq!(size(&promo), [("led".into(), 1), ("executed".into(), 2)]);
    assert_eq!(promo["count"], 3);
    let monthly = fx.view(&["monthly", "--month", "2026-11"]);
    assert_eq!(size(&monthly), [("parser".into(), 2)]);
    let linkedin = fx.view(&["linkedin"]);
    let rows = linkedin["groups"][0]["rows"].as_array().unwrap().clone();
    let mut statuses = field(&rows, "status");
    statuses.sort();
    assert_eq!(statuses, ["merged", "shipped"]);
    for row in rows {
        assert_eq!(row["privacy_scan"], "required");
        assert_eq!(row["findings"], 1, "{row}");
    }
}

#[test]
fn a_bad_proof_refuses_the_whole_save_and_names_the_field() {
    for (change, needle) in [
        (json!({"claim": ""}), "needs a claim"),
        (json!({"status": "done"}), "status is one of"),
        (json!({"role": "owner"}), "role is one of"),
        (json!({"date": "2026-13-01"}), "YYYY-MM-DD"),
        (
            json!({"window": "2026-11-05..2026-11-01", "date": null}),
            "ends on or after",
        ),
        (json!({"metric": "CPU fell 5%"}), "needs its scope"),
        (json!({"sources": [{"url": PR}]}), "needs fetched_at"),
        (
            json!({"sources": [{"url": "not a url", "fetched_at": "2026-12-10"}]}),
            "url with no spaces",
        ),
        (json!({"role": ""}), "verdict pass needs"),
        (json!({"round": -1}), "whole number"),
        (json!({"verdict": "maybe"}), "verdict is one of"),
        (
            json!({"sources": [{"url": PR, "fetched_at": 1e20}]}),
            "a fetch time is",
        ),
    ] {
        let fx = open();
        let (code, out, _) = fx.save_args(&[two(json!({})), proof(change)], &["--verdict", "pass"]);
        assert_eq!(code, 2, "{needle}: {out}");
        assert!(
            out.starts_with("error: proof 2: ") && out.contains(needle),
            "{out}"
        );
        assert!(
            out.contains("(breaks US-129)") && !out.contains("CANARY"),
            "{out}"
        );
        assert!(!fx.0.data.join("work/proofs").exists());
    }
}

#[test]
fn status_and_role_accept_the_spoken_forms() {
    let fx = open();
    fx.pass(&[
        proof(json!({"status": "In Review", "role": "Co-Led"})),
        two(json!({"status": "proof of concept"})),
    ]);
    let records = fx.records();
    let mut statuses = field(&records, "status");
    statuses.sort();
    assert_eq!(statuses, ["in-review", "poc"]);
    assert_eq!(records[0]["role"], "co-led");
}

#[test]
fn a_refused_correction_says_why_and_changes_nothing() {
    let fx = open();
    let id = first_id(&fx.pass(&[proof(json!({"metric": null}))]));
    for (field, value, reason, needle) in [
        ("role", "led", " ", "needs a reason"),
        ("status", "", "r", "needs a status"),
        ("metric", "4", "r", "needs its scope"),
        ("claim", "", "r", "1 to 2000"),
        ("when", "soon", "r", "YYYY-MM-DD"),
    ] {
        let (code, out, _) = fx.correct(&id, field, value, reason);
        assert_eq!(code, 2, "{field}: {out}");
        assert!(out.contains(needle), "{out}");
    }
    let (code, out, err) = fx.correct(&id, "owner", "x", "r");
    assert_eq!(code, 2, "{out}{err}");
    let expected = "argument --field: invalid choice: 'owner' (choose from claim, when, project, status, role, co-owners, metric, metric-scope)";
    assert!(format!("{out}{err}").contains(expected), "{out}{err}");
    let (code, out, _) = fx.run(&["retire", "p0000000000", "--reason", "r"]);
    assert_eq!(code, 2);
    assert!(out.contains("no proof has this id"), "{out}");
    assert_eq!(fx.only()["history"], json!([]));
    let with_metric =
        json!({"claim": "with a metric", "metric": "4", "metric_scope": "errors a day"});
    let second = fx.pass(&[proof(with_metric)]);
    let second = second["ids"][0].as_str().unwrap();
    let (code, out, _) = fx.correct(second, "metric-scope", "", "r");
    assert_eq!(code, 2, "{out}");
    assert!(out.contains("correct metric to empty first"), "{out}");
    let saved = fx
        .records()
        .into_iter()
        .find(|row| row["id"] == second)
        .unwrap();
    assert_eq!(saved["history"], json!([]));
    assert_eq!(saved["metric_scope"], "errors a day");
}

fn cache(fx: &Fx) -> PathBuf {
    fx.file(
        "cache/pr-12.json",
        &json!({"url": PR, "fetched_at": "2026-12-09T08:00:00Z", "content": SNAP}).to_string(),
    );
    fx.file("cache/thread.txt", "a raw chat thread");
    fx.file("outside.txt", "outside the folder");
    fx.0.base.join("cache")
}

#[test]
fn an_import_reads_an_index_and_keeps_judged_entries() {
    let fx = granted();
    let folder = cache(&fx);
    let index = json!({"claims": {
        CLAIM: {"status": "merged", "role": "led", "date": "2026-11-03", "verdict": "pass",
            "round": 2,
            "files": ["pr-12.json", {"file": "thread.txt", "url": "https://chat.example.com/t/1"}]},
        "a raw row": ["pr-12.json", "../outside.txt", "missing.txt"]}});
    fx.file("cache/index.json", &index.to_string());
    let import = ["import", folder.to_str().unwrap(), "--json"];
    let got = fx.json(&import);
    assert_eq!(
        (&got["added"], &got["skipped"], &got["snapshots"]),
        (&json!(2), &json!(2), &json!(2))
    );
    let records = fx.records();
    let by = |claim: &str| records.iter().find(|rec| rec["claim"] == claim).unwrap();
    let judged = by(CLAIM);
    assert_eq!(
        (&judged["verdict"], &judged["round"]),
        (&json!("pass"), &json!(2))
    );
    let sources = judged["sources"].as_array().unwrap();
    assert_eq!(sources.len(), 2);
    assert_eq!(fx.snapshot(&sources[0]["snapshot"]), SNAP);
    assert_eq!(sources[0]["fetched_at"], "2026-12-09T08:00:00Z");
    assert_eq!(fx.snapshot(&sources[1]["snapshot"]), "a raw chat thread");
    assert!(!sources[1]["fetched_at"].as_str().unwrap().is_empty());
    let raw = by("a raw row");
    assert_eq!(
        (&raw["verdict"], &raw["key"]),
        (&json!("unjudged"), &json!(format!("url:{PR}")))
    );
    // The use views leave the unjudged row out.
    assert_eq!(fx.view(&["promo"])["count"], 1);
    assert_eq!(fx.json(&import)["unchanged"], 2);
    let mut names: Vec<_> = std::fs::read_dir(&folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    assert_eq!(names, ["index.json", "pr-12.json", "thread.txt"]);
}

#[test]
fn an_import_of_json_lines_never_drops_a_raw_row_for_the_default_verdict() {
    let fx = open();
    let folder = cache(&fx);
    let lines = [
        proof(json!({})).to_string(),
        json!({"claim": "a raw row", "url": pull(31), "status": "open"}).to_string(),
        "not json".into(),
        json!({"status": "open"}).to_string(),
    ];
    fx.file("cache/judged.jsonl", &(lines.join("\n") + "\n"));
    let got = fx.json(&[
        "import",
        folder.to_str().unwrap(),
        "--verdict",
        "pass",
        "--round",
        "1",
        "--json",
    ]);
    assert_eq!((&got["added"], &got["skipped"]), (&json!(2), &json!(2)));
    let records = fx.records();
    let mut verdicts = field(&records, "verdict");
    verdicts.sort();
    assert_eq!(verdicts, ["pass", "unjudged"]);
    assert!(records.iter().all(|rec| rec["round"] == 1));
}

#[test]
fn an_import_reads_an_encrypted_cache_and_needs_an_index() {
    let fx = open();
    let folder = fx.0.data.join("work/evidence-cache");
    std::fs::create_dir_all(&folder).unwrap();
    // Sets the process environment the store reads. No other test reads it.
    drop(fx.0.front(NOW));
    std::fs::remove_file(fx.0.data.join(".plaintext")).unwrap();
    let context = careerbrew_vault::transfer::Context::from_env().unwrap();
    let store = context.store();
    store
        .write_text(
            &folder.join("index.yaml"),
            "proofs:\n  - claim: sealed claim\n    files: [a.json]\n",
        )
        .unwrap();
    let source = json!({"url": PR, "fetched_at": "2026-12-09T08:00:00Z", "raw": SNAP});
    store
        .write_text(&folder.join("a.json"), &source.to_string())
        .unwrap();
    let got = fx.json(&["import", folder.to_str().unwrap(), "--json"]);
    assert_eq!(got["added"], 1);
    let empty = fx.0.base.join("empty");
    std::fs::create_dir(&empty).unwrap();
    for (path, needle) in [
        (empty, "no index file"),
        (fx.0.base.join("nope"), "does not exist"),
    ] {
        let (code, out, _) = fx.run(&["import", path.to_str().unwrap()]);
        assert_eq!(code, 2, "{out}");
        assert!(out.contains(needle), "{out}");
    }
}

#[test]
fn a_read_creates_no_file() {
    let fx = open();
    assert!(fx.count(&[]).is_empty());
    assert_eq!(fx.view(&["monthly"])["count"], 0);
    assert!(!fx.0.data.join("work/proofs").exists());
}

#[test]
fn the_cli_prints_counts_and_ids_unless_business_text_may_show() {
    let fx = open();
    let (code, out, _) = fx.save_args(&[proof(json!({}))], &["--verdict", "pass", "--round", "2"]);
    assert_eq!(code, 0);
    assert!(
        out.contains("proofs saved: 1 added, 0 merged, 0 unchanged, 0 skipped; 1 new snapshot(s)"),
        "{out}"
    );
    let id = fx.only()["id"].as_str().unwrap().to_owned();
    let mut shown = String::new();
    for args in [
        &["list"][..],
        &["list", "--json"],
        &["view", "promo"],
        &["view", "monthly", "--json"],
        &["view", "linkedin"],
        &[
            "correct",
            &id,
            "--field",
            "role",
            "--value",
            "co-led",
            "--reason",
            "CANARY-REASON",
        ],
        &["retire", &id, "--reason", "CANARY-REASON"],
    ] {
        shown += &fx.ok(args);
    }
    assert!(shown.contains(&id), "{shown}");
    for private in ["CANARY", "parser", PR, "Sam"] {
        assert!(!shown.contains(private), "{private}: {shown}");
    }
    assert!(
        shown.contains("privacy scan: required (0 finding(s))"),
        "{shown}"
    );
    assert!(
        shown.contains("run careerbrew privacy scan --file"),
        "{shown}"
    );
    fx.0.write(
        "plugins.lock.json",
        r#"{"plugins":{"acme":{"name":"acme","origin":"plugin:acme","commands":[]}}}"#,
    );
    fx.0.write(
        "plugins/acme/careerbrew-plugin.yaml",
        "name: acme\nversion: 1.0.0\npolicy:\n  agent_may_read_business: true\n",
    );
    let out = fx.ok(&["list", "--retired"]);
    for text in [
        CLAIM,
        PR,
        "metric: CPU fell 5% (the fixture benchmark)",
        "with Sam",
        "retired",
    ] {
        assert!(out.contains(text), "{text}: {out}");
    }
    assert_eq!(
        fx.json(&["list", "--retired", "--json"])["proofs"][0]["claim"],
        CLAIM
    );
}

#[test]
fn the_cli_refuses_with_exit_2_and_the_story() {
    let fx = open();
    let missing = fx.0.base.join("nope.json");
    let folder = fx.0.base.join("nope");
    let bad = fx.file("bad.json", "{not: [valid");
    for (args, needle) in [
        (
            ["save", "--file", bad.to_str().unwrap()],
            "the file is not JSON or YAML",
        ),
        (
            ["save", "--file", missing.to_str().unwrap()],
            "cannot read the proofs file",
        ),
        (["list", "--month", "2026-13"], "YYYY-MM"),
        (["view", "monthly", "--month=soon"], "YYYY-MM"),
    ] {
        let (code, out, _) = fx.run(&args);
        assert_eq!(code, 2, "{args:?}: {out}");
        assert!(
            out.contains(needle) && out.contains("(breaks US-129)"),
            "{out}"
        );
    }
    let (code, out, _) = fx.run(&["import", folder.to_str().unwrap()]);
    assert_eq!(code, 2);
    assert!(out.contains("does not exist"), "{out}");
    assert!(out.contains("(breaks US-129)"), "{out}");
}

#[test]
fn proof_events_hold_counts_only() {
    let fx = open();
    let file = fx.file("save.json", &json!([proof(json!({}))]).to_string());
    let on = |args: &[&str]| {
        let args = [&["work", "proofs"][..], args].concat();
        let (code, out, err) = fx.0.run_with(NOW, &[("CAREERBREW_EVENTS", "on")], &args);
        assert_eq!(code, 0, "{out}{err}");
    };
    on(&[
        "save",
        "--file",
        file.to_str().unwrap(),
        "--verdict",
        "pass",
    ]);
    let id = fx.only()["id"].as_str().unwrap().to_owned();
    on(&[
        "correct",
        &id,
        "--field",
        "role",
        "--value",
        "co-led",
        "--reason",
        "CANARY-REASON",
    ]);
    on(&["view", "promo"]);
    on(&["retire", &id, "--reason", "CANARY-REASON"]);
    let log = fx.0.read("logs/events.jsonl");
    let actions: Vec<Value> = log
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .filter(|row| row["event"] == "work.proofs")
        .map(|row| row["action"].clone())
        .collect();
    assert_eq!(actions, ["save", "correct", "view", "retire"]);
    for private in ["CANARY", "parser", "example"] {
        assert!(!log.contains(private), "{private}: {log}");
    }
}

#[test]
fn a_raw_row_on_the_same_source_adds_nothing_to_a_judged_proof() {
    let fx = granted();
    fx.save(&[proof(json!({}))], &["--verdict", "pass", "--round", "1"]);
    fx.save(
        &[proof(
            json!({"claim": "a raw row with other text", "status": "open", "role": ""}),
        )],
        &[],
    );
    let judged = |rec: &Value| {
        assert_eq!(
            (&rec["claim"], &rec["status"], &rec["verdict"]),
            (&json!(CLAIM), &json!("merged"), &json!("pass"))
        );
    };
    judged(&fx.only());
    // An older judgment of another claim is its own proof (#672).
    fx.save(
        &[proof(
            json!({"claim": "an older judgment", "status": "draft",
            "judged_at": "2026-12-01T10:00:00+00:00"}),
        )],
        &["--verdict", "fail", "--round", "1"],
    );
    let records = fx.records();
    assert_eq!(records.len(), 2);
    judged(&records[0]);
    assert_eq!(
        (&records[1]["claim"], &records[1]["verdict"]),
        (&json!("an older judgment"), &json!("fail"))
    );
    let shown: Vec<String> = groups(&fx.view(&["promo"]))
        .into_iter()
        .flat_map(|(_, rows)| rows)
        .collect();
    assert_eq!(shown, [CLAIM]);
}

fn latency_and_mentoring() -> [Value; 2] {
    [
        proof(json!({"claim": LATENCY, "co_owners": [],
            "metric": {"value": "30%", "scope": "p95 checkout latency, fixture shop"}})),
        proof(json!({"claim": MENTOR, "role": "co-led", "co_owners": [], "metric": null})),
    ]
}

#[test]
fn two_judged_claims_citing_one_url_stay_two_records() {
    let fx = granted();
    let items = latency_and_mentoring();
    let extra = ["--verdict", "pass", "--round", "1"];
    let got = fx.save(&items, &extra);
    assert_eq!(counts(&got), (2, 0, 0));
    assert_ne!(got["ids"][0], got["ids"][1]);
    let records = fx.records();
    assert_eq!(field(&records, "claim"), [LATENCY, MENTOR]);
    let pick = |rec: &Value| {
        ["metric", "metric_scope", "role", "key"].map(|key| rec[key].as_str().unwrap().to_owned())
    };
    assert_eq!(
        pick(&records[0])[0..3],
        ["30%", "p95 checkout latency, fixture shop", "led"].map(str::to_owned)
    );
    assert_eq!(pick(&records[0])[3], format!("url:{PR}"));
    assert_eq!(
        pick(&records[1])[0..3],
        ["", "", "co-led"].map(str::to_owned)
    );
    assert_eq!(
        pick(&records[1])[3],
        format!("url:{PR} claim:mentored two engineers through the cache migration")
    );
    assert_eq!(
        groups(&fx.view(&["promo"])),
        [
            ("led".to_owned(), vec![LATENCY.to_owned()]),
            ("co-led".to_owned(), vec![MENTOR.to_owned()])
        ]
    );
    // Each claim lands on its own record, and a raw row for the URL merges into one.
    assert_eq!(counts(&fx.save(&items, &extra)), (0, 0, 2));
    let raw = proof(
        json!({"claim": "raw PR title", "status": "open", "role": "",
        "sources": [{"url": PR, "fetched_at": "2026-12-11T09:00:00+00:00",
            "snapshot": format!("{SNAP} v2")}]}),
    );
    assert_eq!(counts(&fx.save(&[raw], &[])).1, 1);
    assert_eq!(field(&fx.records(), "claim"), [LATENCY, MENTOR]);
}

#[test]
fn a_judged_resave_of_a_corrected_claim_is_the_same_record() {
    let fx = open();
    let id = first_id(&fx.save(&[proof(json!({}))], &["--verdict", "pass", "--round", "1"]));
    fx.correct(
        &id,
        "claim",
        "led the parser rewrite with Sam",
        "Sam wrote half",
    );
    let got = fx.save(&[proof(json!({}))], &["--verdict", "pass", "--round", "2"]);
    assert_eq!(got["ids"], json!([id]));
    assert_eq!(fx.only()["claim"], "led the parser rewrite with Sam");
}

#[test]
fn a_save_that_replaces_the_claim_clears_the_fields_it_left_empty() {
    let fx = open();
    fx.save(
        &[proof(
            json!({"claim": "raw PR title", "status": "open", "role": ""}),
        )],
        &[],
    );
    let [_, mentor] = latency_and_mentoring();
    assert_eq!(
        counts(&fx.save(&[mentor], &["--verdict", "pass", "--round", "1"])).1,
        1
    );
    let rec = fx.only();
    assert_eq!(
        (
            &rec["claim"],
            &rec["metric"],
            &rec["metric_scope"],
            &rec["co_owners"]
        ),
        (&json!(MENTOR), &json!(""), &json!(""), &json!([]))
    );
    // Nothing is deleted: the history keeps the old values.
    let old = |key: &str| {
        rec["history"]
            .as_array()
            .unwrap()
            .iter()
            .find(|entry| entry["kind"] == "merge" && entry["field"] == key)
            .unwrap()["old"]
            .clone()
    };
    assert_eq!(old("metric"), "CPU fell 5%");
    assert_eq!(old("co_owners"), json!(["Sam"]));
}

#[test]
fn a_resave_with_one_more_or_one_fewer_source_is_the_same_record() {
    let fx = open();
    fx.save(&[proof(json!({}))], &["--verdict", "pass", "--round", "1"]);
    let extra = ["--verdict", "pass", "--round", "2"];
    let mut wider = proof(json!({}));
    wider["sources"]
        .as_array_mut()
        .unwrap()
        .push(json!({"url": "https://example.com/more", "fetched_at": READ}));
    assert_eq!(counts(&fx.save(&[wider], &extra)).1, 1);
    assert_eq!(counts(&fx.save(&[proof(json!({}))], &extra)).2, 1);
    let rec = fx.only();
    assert_eq!(rec["key"], format!("url:{PR}"));
    assert_eq!(rec["sources"].as_array().unwrap().len(), 2);
    assert_eq!(rec["round"], 2);
    fx.pass(&[two(json!({}))]);
    let mut narrower = two(json!({}));
    narrower["sources"].as_array_mut().unwrap().truncate(1);
    assert_eq!(counts(&fx.pass(&[narrower])).2, 1);
    assert_eq!(fx.records().len(), 2);
    // The same words about another source are another proof.
    let other = proof(json!({"sources": one_source(&pull(99))}));
    assert_eq!(counts(&fx.pass(&[other])).0, 1);
}

fn flaky(month: &str, project: &str, pulls: &[u32]) -> Value {
    let sources: Vec<Value> = pulls
        .iter()
        .map(|number| json!({"url": pull(*number), "fetched_at": READ}))
        .collect();
    json!({"claim": "Fixed flaky CI tests", "window": month, "project": project,
        "status": "merged", "role": "led", "sources": sources})
}

#[test]
fn the_same_words_about_other_sources_are_another_proof() {
    let fx = granted();
    let first = flaky("2026-11", "shop", &[1, 2]);
    let second = flaky("2026-12", "tools", &[9, 10]);
    fx.pass(std::slice::from_ref(&first));
    assert_eq!(counts(&fx.pass(std::slice::from_ref(&second))).0, 1);
    let of = |month: &str| {
        fx.count(&["--month", month])
            .iter()
            .map(|row| {
                (
                    row["project"].clone(),
                    row["sources"].as_array().unwrap().len(),
                )
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(of("2026-11"), [(json!("shop"), 2)]);
    assert_eq!(of("2026-12"), [(json!("tools"), 2)]);
    let both = fx.pass(&[first, second.clone()]);
    assert_eq!(counts(&both), (0, 0, 2));
    let wider = fx.pass(&[flaky("2026-12", "tools", &[9, 10, 11])]);
    assert_eq!((counts(&wider).0, counts(&wider).1), (0, 1));
    assert_eq!(fx.records().len(), 2);
    let id = fx.count(&["--month", "2026-12"])[0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    fx.correct(&id, "claim", "Stabilized the tools pipeline", "clearer");
    assert_eq!(counts(&fx.pass(&[second])).0, 0);
    assert_eq!(fx.records().len(), 2);
}

#[test]
fn a_current_claim_wins_over_a_claim_that_was_corrected_away() {
    for first in [&[1][..], &[1, 2]] {
        let fx = open();
        let old = first_id(&fx.pass(&[flaky("2026-11", "a", first)]));
        fx.correct(&old, "claim", "Stabilized the release job", "clearer");
        let current = first_id(&fx.pass(&[flaky("2026-11", "b", &[9])]));
        let got = fx.pass(&[flaky("2026-11", "b", &[9, 1])]);
        assert_eq!(got["ids"], json!([current]));
        assert_eq!(counts(&got).0, 0);
        let held: Vec<(Value, Value, usize)> = fx
            .records()
            .iter()
            .map(|rec| {
                (
                    rec["id"].clone(),
                    rec["project"].clone(),
                    rec["sources"].as_array().unwrap().len(),
                )
            })
            .collect();
        assert_eq!(
            held,
            [
                (json!(old), json!("a"), first.len()),
                (json!(current), json!("b"), 2)
            ]
        );
    }
}

#[test]
fn when_two_records_still_match_neither_changes() {
    for first in [&[1][..], &[1, 2]] {
        let fx = open();
        fx.pass(&[flaky("2026-11", "a", first)]);
        fx.pass(&[flaky("2026-11", "b", &[9])]);
        let before = fx.records();
        let both = flaky("2026-11", "c", &[9, 1]);
        assert_eq!(counts(&fx.pass(std::slice::from_ref(&both))).0, 1);
        assert_eq!(fx.records()[..2], before[..]);
        assert_eq!(counts(&fx.pass(&[both])).2, 1);
        assert_eq!(fx.records().len(), 3);
    }
}

#[test]
fn the_one_source_shorthand_and_a_zero_metric_are_kept() {
    let fx = open();
    fx.pass(&[
        json!({"claim": "short form", "date": "2026-11-03", "status": "merged",
        "role": "led", "url": PR, "fetched_at": READ, "snapshot": SNAP, "metric": 0,
        "metric_scope": "errors a day"}),
    ]);
    let rec = fx.only();
    assert_eq!(rec["metric"], "0");
    assert_eq!(fx.snapshot(&rec["sources"][0]["snapshot"]), SNAP);
}

#[test]
fn a_snapshot_that_is_not_utf8_stops_the_save_before_any_write() {
    let fx = open();
    let good = two(json!({})).to_string();
    let bad = format!(
        r#"{{"claim":"c","sources":[{{"url":"{PR}","fetched_at":"{READ}","snapshot":"\ud800"}}]}}"#
    );
    let file = fx.file("save.json", &format!("[{good},{bad}]"));
    let (code, out, _) = fx.run(&["save", "--file", file.to_str().unwrap()]);
    assert_eq!(code, 2, "{out}");
    assert!(out.contains("proof 2: a snapshot is UTF-8 text"), "{out}");
    assert!(!fx.0.data.join("work/proofs").exists());
}

#[test]
fn an_impossible_date_is_refused_or_skipped() {
    let fx = open();
    let file = fx.file("save.yaml", "- claim: x\n  date: 2026-02-30\n");
    let (code, out, _) = fx.run(&["save", "--file", file.to_str().unwrap()]);
    assert_eq!(code, 2, "{out}");
    assert!(out.contains("the file is not JSON or YAML"), "{out}");
    assert!(!fx.0.data.join("work/proofs").exists());
    for fetched in ["NaN", "Infinity"] {
        let row = format!(r#"[{{"claim":"c","url":"{PR}","fetched_at":{fetched}}}]"#);
        let file = fx.file("save.json", &row);
        let (code, out, _) = fx.run(&["save", "--file", file.to_str().unwrap()]);
        assert_eq!(code, 2, "{fetched}: {out}");
        assert!(out.contains("a fetch time is"), "{fetched}: {out}");
    }
    fx.file("cache/index.yaml", "- claim: x\n  date: 2026-02-30\n");
    fx.file(
        "cache/rows.jsonl",
        &(format!(r#"{{"claim":"kept","url":"{PR}","fetched_at":NaN}}"#)
            + "\n"
            + &json!({"claim": "kept", "url": PR}).to_string()
            + "\n"),
    );
    let folder = fx.0.base.join("cache");
    let got = fx.json(&["import", folder.to_str().unwrap(), "--json"]);
    assert_eq!((&got["added"], &got["skipped"]), (&json!(1), &json!(2)));
}

#[test]
fn an_import_keeps_a_plain_text_file_under_the_entrys_own_url() {
    let fx = open();
    fx.file("cache/a.txt", SNAP);
    fx.file(
        "cache/index.json",
        &json!([{"claim": "plain file", "url": PR, "files": ["a.txt"]},
            {"claim": "one file", "url": pull(13), "file": "a.txt"}])
        .to_string(),
    );
    let folder = fx.0.base.join("cache");
    let got = fx.json(&["import", folder.to_str().unwrap(), "--json"]);
    assert_eq!(
        (&got["added"], &got["skipped"], &got["snapshots"]),
        (&json!(2), &json!(0), &json!(1))
    );
    for rec in fx.records() {
        assert_eq!(fx.snapshot(&rec["sources"][0]["snapshot"]), SNAP);
    }
}

#[test]
fn tagged_claims_and_nonfinite_metadata_keep_the_real_proof() {
    let fx = open();
    fx.file("cache/index.yaml", "- claim: !!str 123\n");
    fx.file("cache/rows.jsonl", r#"{"claim":"second","extra":[NaN,Infinity,-Infinity,1e400],"metric":Infinity,"metric_scope":"sample","note":"\ud800"}
"#);
    let folder = fx.0.base.join("cache");
    let got = fx.json(&["import", folder.to_str().unwrap(), "--json"]);
    assert_eq!(got["added"], 2, "{got}");
    let records = fx.records();
    assert_eq!(records.len(), 2);
    assert_eq!(records[0]["claim"], "123");
    assert_eq!(records[1]["claim"], "second");
    assert_eq!(records[1]["metric"], "inf");
}

#[test]
fn cache_import_preserves_yaml_literals_and_json_snapshot_bytes() {
    let fx = open();
    fx.file(
        "cache/index.yaml",
        r#"- claim: literal \ud800
  note: "ignored \ud800"
- claim: 'single \ud800'
- claim: "escaped \\ud800"
- claim: |-
    block \ud800
"#,
    );
    fx.file("cache/rows.jsonl", r#"{"claim":"pair","url":"https://example.com/pair","snapshot":"\ud83d\ude00","note":"\ud800"}
{"claim":"invalid","round":NaN}
{"claim":"structured","url":"https://example.com/object","snapshot":{"nested":[Infinity,-Infinity,NaN]}}
"#);
    let folder = fx.0.base.join("cache");
    let got = fx.json(&["import", folder.to_str().unwrap(), "--json"]);
    assert_eq!(got["added"], 6, "{got}");
    assert_eq!(got["skipped"], 1, "{got}");
    let rows = fx.records();
    assert_eq!(rows.len(), 6);
    assert_eq!(rows[0]["claim"], r"literal \ud800");
    assert_eq!(rows[1]["claim"], r"single \ud800");
    assert_eq!(rows[2]["claim"], r"escaped \ud800");
    assert_eq!(rows[3]["claim"], r"block \ud800");
    for (claim, text) in [
        ("pair", "😀"),
        ("structured", r#"{"nested": [Infinity, -Infinity, NaN]}"#),
    ] {
        let row = rows.iter().find(|r| r["claim"] == claim).unwrap();
        assert_eq!(fx.snapshot(&row["sources"][0]["snapshot"]), text);
    }
}

#[test]
fn nested_snapshot_surrogates_keep_the_python_json_bytes() {
    let fx = open();
    fx.file(
        "cache/rows.jsonl",
        r#"{"claim":"nested","url":"https://example.com/nested","snapshot":{"nested":"\ud800"}}
{"claim":"mixed","url":"https://example.com/mixed","snapshot":["\uDFFF","\\ud800","\ud83d\ude00"]}
"#,
    );
    let folder = fx.0.base.join("cache");
    let got = fx.json(&["import", folder.to_str().unwrap(), "--json"]);
    assert_eq!(got["added"], 2, "{got}");
    assert_eq!(got["skipped"], 0, "{got}");
    let rows = fx.records();
    for (claim, expected) in [
        ("nested", r#"{"nested": "\ud800"}"#),
        ("mixed", r#"["\udfff", "\\ud800", "\ud83d\ude00"]"#),
    ] {
        let row = rows.iter().find(|r| r["claim"] == claim).unwrap();
        let saved = fx.snapshot(&row["sources"][0]["snapshot"]);
        assert_eq!(saved.as_bytes(), expected.as_bytes(), "{claim}");
    }
}

/// A store as a version before #673 wrote it: the id and the snapshot name
/// are plain hashes. Invented address.
fn legacy() -> (String, String, String) {
    let id = format!(
        "p{}",
        &careerbrew_sessions::digest(&format!("url:{PR}"))[..10]
    );
    let name = careerbrew_sessions::digest(SNAP);
    let row = json!({
        "id": id, "key": format!("url:{PR}"), "claim": CLAIM, "project": "parser",
        "start": "2026-11-03", "end": "2026-11-03", "role": "led", "status": "merged",
        "metric": "", "metric_scope": "", "co_owners": [],
        "sources": [{"url": PR, "fetched_at": READ, "snapshot": name}],
        "verdict": "pass", "round": 1, "judged_at": NOW, "saved_at": NOW, "updated_at": NOW,
        "history": [{"at": NOW, "kind": "source", "field": "refetched",
            "old": {"fetched_at": READ, "snapshot": name}}],
    });
    (id, name, row.to_string() + "\n")
}

fn write_legacy(fx: &Fx) -> (String, String) {
    let (id, name, row) = legacy();
    fx.0.write("work/proofs/records.jsonl", &row);
    fx.0.write(&format!("work/proofs/snapshots/{name}.txt"), SNAP);
    (id, name)
}

/// Every file of the proof store with its bytes.
fn stored(fx: &Fx) -> Vec<(PathBuf, Vec<u8>)> {
    let folder = fx.0.data.join("work/proofs");
    let mut found: Vec<_> = [folder.clone(), folder.join("snapshots")]
        .iter()
        .flat_map(|dir| std::fs::read_dir(dir).into_iter().flatten())
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.is_file() && path.extension().is_some_and(|e| e != "lock"))
        .map(|path| {
            let bytes = std::fs::read(&path).unwrap();
            (path, bytes)
        })
        .collect();
    found.sort();
    found
}

fn snapshot_files(fx: &Fx) -> Vec<String> {
    stored(fx)
        .into_iter()
        .filter(|(path, _)| path.parent().unwrap().ends_with("snapshots"))
        .map(|(path, _)| path.file_stem().unwrap().to_str().unwrap().to_owned())
        .collect()
}

#[test]
fn a_repeated_save_on_an_old_store_counts_no_new_snapshot() {
    let fx = open();
    write_legacy(&fx);
    let got = fx.pass(&[proof(json!({}))]);
    assert_eq!((&got["added"], &got["snapshots"]), (&json!(0), &json!(0)));
    assert_eq!(snapshot_files(&fx).len(), 1);
}

#[test]
fn a_list_that_is_handed_over_moves_nothing_first() {
    let fx = open();
    // A project that is not text is refused. #3060 intentional difference: a
    // project name in any language is answered.
    let (_, name, row) = legacy();
    let row = row.replace("\"parser\"", "7");
    fx.0.write("work/proofs/records.jsonl", &row);
    fx.0.write(&format!("work/proofs/snapshots/{name}.txt"), SNAP);
    let before = stored(&fx);
    assert_eq!(fx.run(&["list"]).0, 64);
    assert_eq!(stored(&fx), before);
}

#[test]
fn the_proof_id_key_is_sealed_also_when_records_are_plain() {
    let fx = open();
    fx.0.write(".plaintext", "");
    fx.pass(&[proof(json!({}))]);
    let raw = std::fs::read(fx.0.data.join("work/proofs/id.key")).unwrap();
    assert!(raw.starts_with(careerbrew_vault::MAGIC));
    assert_eq!(fx.pass(&[proof(json!({}))])["added"], 0);
}

#[test]
fn an_id_and_a_snapshot_name_say_nothing_about_the_address() {
    let fx = open();
    // The worst case: the snapshot text is the address itself.
    let address = pull(457);
    let item =
        proof(json!({"sources": [{"url": address, "fetched_at": READ, "snapshot": address}]}));
    let id = first_id(&fx.pass(std::slice::from_ref(&item)));
    let names = snapshot_files(&fx);
    assert_eq!((id.len(), names.len()), (17, 1), "{id} {names:?}");
    // An attacker tries 1,000 likely addresses, the right one among them.
    let found = (0..1000)
        .flat_map(|number| [pull(number), format!("url:{}", pull(number))])
        .map(|guess| careerbrew_sessions::digest(&guess))
        .filter(|hash| hash.starts_with(&id[1..11]) || names.iter().any(|name| name.contains(hash)))
        .count();
    assert_eq!(found, 0);
    // The same address again is the same record, and another store differs.
    assert_eq!(counts(&fx.pass(std::slice::from_ref(&item))), (0, 0, 1));
    assert_eq!(fx.only()["id"], id.as_str());
    let other = open();
    assert_ne!(first_id(&other.pass(&[item])), id);
}

#[test]
fn the_proof_id_key_is_private_and_never_printed() {
    use std::os::unix::fs::PermissionsExt;
    let fx = granted();
    let saved = fx.save_args(&[proof(json!({}))], &["--verdict", "pass", "--json"]);
    let path = fx.0.data.join("work/proofs/id.key");
    // The key file is sealed, so a copy of the data folder does not show it.
    let sealed = std::fs::read(&path).unwrap();
    assert!(sealed.starts_with(careerbrew_vault::MAGIC));
    let backup = std::fs::read_to_string(fx.0.base.join("backup.key")).unwrap();
    let opened = careerbrew_vault::open(Some(backup.trim()), &sealed).unwrap();
    let key = String::from_utf8(opened).unwrap().trim().to_owned();
    assert_eq!(key.len(), 64);
    let mode = std::fs::metadata(path).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    let shown = [
        saved.1,
        saved.2,
        fx.ok(&["list"]),
        fx.ok(&["list", "--json"]),
    ]
    .concat();
    assert!(!shown.contains(&key[..16]), "{shown}");
}

#[test]
fn a_lost_or_wrong_key_stops_a_save_and_no_new_key_appears() {
    let fx = open();
    fx.pass(&[proof(json!({}))]);
    let path = fx.0.data.join("work/proofs/id.key");
    std::fs::remove_file(&path).unwrap();
    let before = stored(&fx);
    for (key, needle) in [
        (
            None,
            "work/proofs/id.key is missing; restore that file from a backup",
        ),
        (Some("short"), "cannot read work/proofs/id.key; restore"),
        (
            Some(&"ab".repeat(32)),
            "does not match the saved proofs; restore",
        ),
    ] {
        if let Some(key) = key {
            fx.0.write("work/proofs/id.key", key);
        }
        let (code, out, _) = fx.save_args(&[two(json!({}))], &["--verdict", "pass"]);
        assert_eq!(code, 2, "{out}");
        assert!(out.contains(needle), "{out}");
        match key {
            Some(key) => assert_eq!(fx.0.read("work/proofs/id.key"), key),
            None => assert!(!path.exists()),
        }
        let _ = std::fs::remove_file(&path);
        assert_eq!(stored(&fx), before);
    }
}

#[test]
fn old_ids_move_once_and_still_find_their_proof() {
    let fx = granted();
    let (old, plain) = write_legacy(&fx);
    let listed = fx.ok(&["list"]);
    let rec = fx.only();
    let id = rec["id"].as_str().unwrap().to_owned();
    assert_eq!((rec["old_id"].as_str(), id.len()), (Some(old.as_str()), 17));
    assert!(listed.contains(&format!("old id {old}")), "{listed}");
    let name = rec["sources"][0]["snapshot"].clone();
    assert_eq!(rec["history"][0]["old"]["snapshot"], name);
    assert_eq!(snapshot_files(&fx), [name.as_str().unwrap()]);
    assert_eq!(fx.snapshot(&name), SNAP);
    assert!(!stored(&fx)
        .iter()
        .any(|(path, _)| path.to_string_lossy().contains(&plain)));
    // A second run changes nothing.
    let before = stored(&fx);
    fx.ok(&["list"]);
    assert_eq!(stored(&fx), before);
    assert_eq!(counts(&fx.pass(&[proof(json!({}))])).0, 0);
    assert_eq!(fx.only()["id"], id.as_str());
    let out = fx.retire(&old);
    assert!(out.contains(&id), "{out}");
}

#[test]
fn a_save_moves_an_old_store_and_merges_into_its_record() {
    let fx = open();
    let (old, _) = write_legacy(&fx);
    let got = fx.pass(&[proof(json!({}))]);
    assert_eq!(counts(&got).0, 0, "{got}");
    let rec = fx.only();
    assert_eq!((&rec["old_id"], &rec["id"]), (&json!(old), &got["ids"][0]));
}

#[test]
fn a_pipe_with_no_grant_cannot_test_a_guess_with_an_old_id() {
    let fx = open();
    let (old, _) = write_legacy(&fx);
    let (code, out, _) = fx.run(&["retire", &old, "--reason", "r"]);
    assert_eq!(code, 2, "{out}");
    assert!(out.contains("no proof has this id"), "{out}");
    assert!(fx.only()["retired"].is_null());
    let (code, out) = fx.0.tty(
        NOW,
        &[],
        &["work", "proofs", "retire", &old, "--reason", "r"],
    );
    assert_eq!(code, 0, "{out}");
}

// #3132 intentional differences from Python. Keep the recorded answers intact.
#[test]
fn unreadable_snapshot_directory_stops_legacy_migration() {
    use std::os::unix::fs::PermissionsExt;
    let fx = open();
    // An existing backup key avoids the separate scan before key creation.
    fx.pass(&[proof(json!({"sources": one_source(PR)}))]);
    write_legacy(&fx);
    let before = stored(&fx);
    let dir = fx.0.data.join("work/proofs/snapshots");
    let mode = std::fs::metadata(&dir).unwrap().permissions();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o300)).unwrap();
    let result = fx.run(&["list"]);
    std::fs::set_permissions(&dir, mode).unwrap();
    assert_ne!(result.0, 0);
    assert_eq!(stored(&fx), before);
    fx.ok(&["list"]);
    assert_eq!(fx.snapshot(&fx.only()["sources"][0]["snapshot"]), SNAP);
}

#[test]
fn a_repeated_pass_protects_against_an_older_failure() {
    let fx = open();
    for (day, verdict, status) in [
        ("01", "pass", "draft"),
        ("10", "pass", "merged"),
        ("05", "fail", "draft"),
    ] {
        let item = proof(json!({"role":"executed","status":status,
            "judged_at":format!("2026-12-{day}T10:00:00Z")}));
        fx.save(&[item], &["--verdict", verdict, "--round", "1"]);
    }
    let row = fx.only();
    assert_eq!(row["verdict"], "pass");
    assert_eq!(row["status"], "merged");
    assert_eq!(row["judged_at"], "2026-12-10T10:00:00Z");
}

#[test]
fn calendar_dates_refresh_snapshots_in_order() {
    let fx = open();
    let item = |day: &str, text: &str| json!({"claim":"Importer","url":"https://example.com/pull/1","fetched_at":day,"snapshot":text});
    fx.save(&[item("2026-11-10", "first")], &[]);
    fx.save(&[item("2026-11-11", "second")], &[]);
    fx.save(&[item("2026-11-10", "first")], &[]);
    let row = fx.only();
    assert_eq!(row["sources"][0]["fetched_at"], "2026-11-11");
    assert_eq!(fx.snapshot(&row["sources"][0]["snapshot"]), "second");
}

// #3132 intentional difference from Python: compare every accepted fetch stamp.
#[test]
fn compact_dates_and_offset_free_times_refresh_the_same_snapshot() {
    let fx = open();
    for (stamp, text) in [
        ("20261110", "first"),
        ("2026-12-10T10:00:00", "second"),
        ("2026-12-10T11:00:00+02:00", "older"),
    ] {
        fx.save(
            &[json!({"claim":"Importer","url":PR,"fetched_at":stamp,"snapshot":text})],
            &[],
        );
    }
    let source = &fx.only()["sources"][0];
    assert_eq!(source["fetched_at"], "2026-12-10T10:00:00");
    assert_eq!(fx.snapshot(&source["snapshot"]), "second");
}

#[test]
fn a_midnight_judgment_explains_why_the_later_pass_stays() {
    let fx = open();
    fx.save(
        &[proof(json!({"judged_at":"2026-12-10T10:00:00Z"}))],
        &["--verdict", "pass", "--round", "1"],
    );
    let earlier = proof(json!({"judged_at":"2026-12-10"}));
    let args = ["--verdict", "fail", "--round", "1"];
    let (code, out, err) = fx.save_args(std::slice::from_ref(&earlier), &args);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("1 older judgment ignored"), "{out}");
    let saved = fx.save(&[earlier], &args);
    assert_eq!(saved["older_judgments_ignored"], 1);
    assert_eq!(saved["unchanged"], 1);
    assert_eq!(fx.only()["verdict"], "pass");
}
