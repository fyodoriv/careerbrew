//! Frozen action-catalog successors: each one changes only its own actions.
//!
//! Every test here carries the assertions of one retired Python file,
//! `tests/unit/test_<name>_reference_successor.py`. The fixtures are the
//! frozen `actions-reference-*` and `http-reference-*` pairs. No test starts
//! Python: the HTTP check counts the bytes `json.dumps` would write.
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::PathBuf,
};

const FIXTURES: &str = "xtask/tests/fixtures/capture";

/// Every fixture a retired Python test pinned: `<SHA-256>  <file>`, as `shasum -a 256` prints it.
const PINS: &str = "\
f0b776bb3d427e8c4314dda7c2b18111a704a1e92dd369282fa08a00f4de7dd1  actions-reference-career-gains-v12.json
9f606d2290812d41e46ce1019af9f2494ba546186b26f1b1d5c2be363ad425d6  actions-reference-career-ops-trim-v14.json
db14b7de284001fec617d47b0421c56ab87b491b7bddffe120438af7131fa2ba  actions-reference-career-ops-v13.json
2f30c375b2cc2fe56d0b8ef22ac00e29e02eac94092594aacf6eec3b55d81d33  actions-reference-income-v8.json
5b321c255bd8495896b4f5e35988728591e6ac7be2da286c09c0fd72a42cb71b  actions-reference-indie-dashboard-v11.json
342e0a4c7445c846781576f67b348317a7f47ab955d596f3f6bf6f417c5f55c3  actions-reference-indie-v5.json
0c3f8f3227ca03d811fd2fc458a1f542ceac8692f88dd4e1dd9cb1c23391d257  actions-reference-jobs-log-date-v18.json
9b3dfe19ad2342f3271a05566d7f285e430cbbc523df8c26a260c9b298747867  actions-reference-ops-install-v16.json
d33ca0a9fd88b0fe0931e502c283349b3bb67500781ce8cc2490185f90fa8512  actions-reference-ops-run-args-v17.json
21fb3bd3c3df07c2ee5b8a24a604af834132530106469473a860b6d683583c44  actions-reference-peer-carry-v20.json
f8f8787727c3cb588692b8737fb2f618461eca7b63917694c32a2c7468468921  actions-reference-promise-v2.json
449dc7a35eea751abd30456f7153be4b4cba1582ea3a80b541caf2c11ffc6737  actions-reference-proof-pack-v10.json
a27dc270b60cd9162bf2ea922be13f4e0672fb277d844eb77f669466fbe42af3  actions-reference-proof-pack-v9.json
2ae9c3ea64a01ee6f6a8b0344acd2b2824c7e3847cbc0e59a49cd0bf4dc7f915  actions-reference-proof-store-v15.json
e5069cb03701d43d14e8ccfe9a66cc42a6d710d51ae86cc76b5ee292a1dae6e9  actions-reference-rules-promise-v3.json
173921bfce50fb42c6f667e3b4c9e51cc9a86b963f8cafc9ced1f67012a065a2  actions-reference-rules-v2.json
0a1e5cb29d3f3c548f53b7fcba159aacb0ed6cf1fc60ef2b31f4da1821c002b7  actions-reference-search-measures-v20.json
8e5b216b6f060850d7fc4f93b3f5225c62269a8eea5930f1e9c3d15f6962fdde  actions-reference-search-v6.json
1e504e6801f1c772a668e05fa6f2493e637b2c4d16e2e5c44978b5c174152dc8  actions-reference-sessions-page-v7.json
3e264f95d7a63d7bf117d1bb1de106496ec058386ef212af82401e76a03dfd8e  actions-reference-signed-releases-v19.json
4deb47d6a9fc7cbc78ffb78765791e98446ddf4fd0adfda4606a5535281aa3ba  actions-reference-team-settings-v18.json
2a559139e6759bdea26a682e10b2fd8107f69d8e96b3e2a76a70b6775adcc1ee  actions-reference-telemetry-users-v8.json
76278be59bd19c32b56cd24923990630eabfd1d5a032796b6f3909c2fe604684  actions-reference-telemetry-users-v9.json
4fc9c3b278eb98d7afbe843d84ac82332eb427a8846b054586a0ebd1dc49c38e  actions-reference-telemetry-v4.json
99cc30068c2264989d166acc38f114494b6252d0a4860a32506af25a53ccbba0  actions-reference-v1.json
ffb8e9c9aa5573fb90563334541833cae705672ec4268df3b4e55291a9591bd4  actions-reference-work-indie-v22.json
5b450b0ba5e325027fc94b6e59ad9b88b50986bbc6a547d51a52f300d8feead7  actions-v1.json
4984292ea48b56e3701fffcd61ab27cf79aa4490c9859dad210c75b94dd0b1fc  http-reference-career-gains-v12.json
4b5047628dd789a322bb7e409d29a1b92a5f684af50e121f9104f95e7056ac23  http-reference-career-ops-trim-v14.json
310ae3b2a2cdc61498536102c6106361c02b9c23f370a5c1e0a187c9068df1af  http-reference-career-ops-v13.json
b1dce73ba91898d5c6dea1897667cfe50349c02b167c4f031dc39f27d02e7791  http-reference-income-v8.json
e97869c2cc31bab7eed12ca96195d3ae39661702f73ef79229fded122716df3d  http-reference-indie-dashboard-v11.json
6f48e7a934d5d9feb008638eb4443d9a9166528e03058fd61e774cdc90e4e4ba  http-reference-indie-v5.json
c6fe5c50f9917e698bce2dc08b48a99486fab12f3d10dbfe82e56ad9ac940404  http-reference-jobs-log-date-v18.json
8941f54f6ce4d91de9dbbacd1d4436105b513ed8ab0ba92fbb450c533d45b0e9  http-reference-ops-install-v16.json
115521670d8ec1ffa09c9fc11f6f78b83baade7f888da55bb85b714ea698e3fd  http-reference-ops-run-args-v17.json
7874fcd7eab316bc7d34c4ac4f7588769285846d89b293b4a72c6b836c321cbe  http-reference-peer-carry-v20.json
c37759bd5a280e3abf21923117b554228ede773823c90e9e584cec302b8331b0  http-reference-promise-v2.json
cc61b830bb4a194bfb72d697350d1bfb61089ed7bc18a53163746d352caf90fb  http-reference-proof-pack-v10.json
8284174ad54a3988d7664ded440eae2ea3d2d61ae4a0087a8de9567ad363cdbc  http-reference-proof-pack-v9.json
ca4b0a9e02dc47530cf0df324956a489e7c784831a624bf18322fe9c26fbd8d1  http-reference-proof-store-v15.json
bddc10911112bb79118ff109e0466426f912121996c4d7027276ee97ccdf8e64  http-reference-rules-promise-v3.json
cea13248b3e4fd0a72aead0d580b11829473c704568aad26d0567fbe385079a6  http-reference-rules-v2.json
96e637bcf30c5455dab28ce79e27d3980db7e249bf5ef1b52e2c5d993e391a87  http-reference-search-measures-v20.json
e4e349a750b8e9549f16f98c30eed9fc0577be288d551df40dd23d072ff5ee72  http-reference-search-v6.json
e96c5005e659689d95456300b044192526ccd82877a29d9543b8daa1203ad699  http-reference-sessions-page-v7.json
65205cf624472ac69ea36b5fa1465b2409c15185d926feea0d0fa1762e333a8a  http-reference-signed-releases-v19.json
260a075d36117e2d34ab6fda966ecd13e7190440950fc3c66a0f4be91cbf1ab6  http-reference-team-settings-v18.json
167c1df9a3390587337cf1d2ad5da8f2e2a073d6e7ca88e1a18b50c434f3b15f  http-reference-telemetry-users-v8.json
f5e9afe1e2165fb24babb665ba78179b7bbf3539e7d795c89b8f6aadd8909d0e  http-reference-telemetry-users-v9.json
52dc5c7914da8fd01a76e6694c26797aac358e6e7cc5a2ff625a28141cfd1419  http-reference-telemetry-v4.json
e58db0db976b3205bc206437141e3877a440a3a8a46f9da713e4a215fdb9eaf3  http-reference-v1.json
c04cbf3da665ceaf594ce220f638bfa2391b28f7f0a0eb11b29b38cc7dcd3b95  http-reference-work-indie-v22.json
f48799c203a561edb696cf3fd177f44052934e292c62cd3c743e2f857f2faf88  http-v1.json
";

/// The two `GET /api/actions` answers that carry the catalog.
const CATALOG_ANSWERS: [usize; 2] = [0, 4];

fn pins() -> Vec<(&'static str, &'static str)> {
    PINS.lines()
        .map(|line| line.split_once("  ").expect("a digest, two spaces, a file"))
        .map(|(digest, file)| (file, digest))
        .collect()
}

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask sits in the repo root")
        .to_path_buf()
}

fn bytes(path: &str) -> Vec<u8> {
    fs::read(root().join(path)).unwrap_or_else(|_| panic!("cannot read {path}"))
}

fn sha256(path: &str) -> String {
    Sha256::digest(bytes(path))
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn rows(path: &str) -> Vec<Value> {
    serde_json::from_slice(&bytes(path)).unwrap_or_else(|_| panic!("{path} is not a JSON list"))
}

fn actions(revision: &str) -> Vec<Value> {
    rows(&format!("{FIXTURES}/actions-reference-{revision}.json"))
}

fn http(revision: &str) -> Vec<Value> {
    rows(&format!("{FIXTURES}/http-reference-{revision}.json"))
}

fn name(row: &Value) -> &str {
    row["name"].as_str().expect("a row has a text name")
}

fn names(rows: &[Value]) -> Vec<&str> {
    rows.iter().map(name).collect()
}

fn by_name(rows: &[Value]) -> BTreeMap<&str, &Value> {
    rows.iter().map(|row| (name(row), row)).collect()
}

fn named<'a>(rows: &'a [Value], wanted: &str) -> &'a Value {
    rows.iter()
        .find(|row| name(row) == wanted)
        .unwrap_or_else(|| panic!("no row named {wanted}"))
}

fn args(action: &Value) -> &[Value] {
    action["args"]
        .as_array()
        .expect("an action has an args list")
}

fn without(rows: &[Value], left_out: &[&str]) -> Vec<Value> {
    rows.iter()
        .filter(|row| !left_out.contains(&name(row)))
        .cloned()
        .collect()
}

fn only(rows: &[Value], kept: &[&str]) -> Vec<String> {
    rows.iter()
        .map(name)
        .filter(|row| kept.contains(row))
        .map(str::to_owned)
        .collect()
}

fn set(items: &[&str]) -> BTreeSet<String> {
    items.iter().map(|item| (*item).to_owned()).collect()
}

/// The keys whose values differ between two objects (a missing key counts).
fn changed_keys(before: &Value, after: &Value) -> BTreeSet<String> {
    let (before, after) = (
        before.as_object().expect("an object"),
        after.as_object().expect("an object"),
    );
    before
        .keys()
        .chain(after.keys())
        .filter(|key| before.get(*key) != after.get(*key))
        .cloned()
        .collect()
}

/// An object without one key.
fn except(row: &Value, key: &str) -> Value {
    let mut row = row.clone();
    row.as_object_mut().expect("an object").remove(key);
    row
}

/// Python's truth value of a JSON value.
fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(flag) => *flag,
        Value::Number(number) => number.as_f64() != Some(0.0),
        Value::String(text) => !text.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(fields) => !fields.is_empty(),
    }
}

/// Bytes of one string as Python's `json.dumps` writes it (ASCII only).
fn text_len(text: &str) -> usize {
    2 + text
        .chars()
        .map(|c| match c {
            '"' | '\\' | '\n' | '\r' | '\t' | '\u{8}' | '\u{c}' => 2,
            ' '..='~' => 1,
            c if (c as u32) < 0x10000 => 6,
            _ => 12,
        })
        .sum::<usize>()
}

/// `len(json.dumps(value).encode())`: the server's `content-length`.
///
/// Python separates items with `, ` and keys with `: `, and escapes every
/// character outside printable ASCII. The length does not depend on key order.
fn python_json_len(value: &Value) -> usize {
    match value {
        Value::Null => 4,
        Value::Bool(flag) => 5 - usize::from(*flag),
        Value::Number(number) if number.is_f64() => {
            let float = number.as_f64().expect("a float");
            // Rust and Python print the same digits in this range only.
            assert!(
                float == 0.0 || (1e-4..1e16).contains(&float.abs()),
                "{float} needs Python's exponent form"
            );
            format!("{float:?}").len()
        }
        Value::Number(number) => number.to_string().len(),
        Value::String(text) => text_len(text),
        Value::Array(items) => {
            2 + items.iter().map(python_json_len).sum::<usize>() + 2 * items.len().saturating_sub(1)
        }
        Value::Object(fields) => {
            2 + fields
                .iter()
                .map(|(key, item)| text_len(key) + 2 + python_json_len(item))
                .sum::<usize>()
                + 2 * fields.len().saturating_sub(1)
        }
    }
}

/// A catalog answer with the new actions and the `content-length` they need.
fn with_catalog(answer: &Value, catalog: &[Value]) -> Value {
    let mut expected = answer.clone();
    expected["body"]["actions"] = Value::Array(catalog.to_vec());
    expected["headers"]["content-length"] =
        Value::String(python_json_len(&expected["body"]).to_string());
    expected
}

/// The HTTP successor differs from its predecessor in the two catalog answers only.
fn assert_http_delta(old_revision: &str, new_revision: &str, catalog: &[Value]) {
    let (old_http, new_http) = (http(old_revision), http(new_revision));
    assert_eq!(old_http.len(), new_http.len(), "{new_revision}");
    for (index, (before, after)) in old_http.iter().zip(&new_http).enumerate() {
        if CATALOG_ANSWERS.contains(&index) {
            assert_eq!(
                after,
                &with_catalog(before, catalog),
                "{new_revision} answer {index}"
            );
        } else {
            assert_eq!(after, before, "{new_revision} answer {index}");
        }
    }
}

/// The successor holds the added actions in this order and every older action unchanged.
fn assert_only_adds(old_revision: &str, new_revision: &str, added: &[&str]) {
    let (old, new) = (actions(old_revision), actions(new_revision));
    assert_eq!(only(&new, added), added, "{new_revision}");
    assert_eq!(without(&new, added), old, "{new_revision}");
}

/// The successor adds and changes exactly these actions; every older one stays, in order.
fn assert_changes_only(old_revision: &str, new_revision: &str, added: &[&str], changed: &[&str]) {
    let (old_rows, new) = (actions(old_revision), actions(new_revision));
    let old = by_name(&old_rows);
    let fresh: Vec<&str> = names(&new)
        .into_iter()
        .filter(|action| !old.contains_key(action))
        .collect();
    assert_eq!(fresh, added, "{new_revision}");
    let differing: Vec<&str> = new
        .iter()
        .filter(|action| old.get(name(action)).is_some_and(|before| before != action))
        .map(name)
        .collect();
    assert_eq!(differing, changed, "{new_revision}");
    assert_eq!(
        names(&without(&new, added)),
        names(&old_rows),
        "every older action stays, in the same order"
    );
}

#[test]
fn lesson_scores_only_adds_a_flag_to_the_two_sync_actions() {
    let new = "lesson-scores-3170";
    let old = include_str!("fixtures/capture/catalog-chain.in")
        .lines()
        .skip_while(|line| !line.contains(new))
        .nth(1)
        .unwrap()
        .split('"')
        .nth(1)
        .unwrap();
    let commands = ["sync.export", "sync.import"];
    assert_changes_only(old, new, &[], &commands);
    let (before, after) = (actions(old), actions(new));
    for command in commands {
        let mut expected = named(&before, command).clone();
        expected["args"].as_array_mut().unwrap().insert(
            0,
            json!({
                "name":"scores", "flag":"--scores", "kind":"flag", "choices":null,
                "required":false, "many":false, "default":null,
                "help":"transfer only public lesson scores in either direction"
            }),
        );
        assert_eq!(named(&after, command), &expected);
    }
    assert_http_delta(old, new, &after);
}

#[test]
fn only_bulk_inbox_actions_gain_a_review_code() {
    let (old, new) = ("work-day-goals-v37", "inbox-review-v38");
    let groups = ["day.accept-all", "day.dismiss-all"];
    assert_changes_only(old, new, &[], &groups);
    let (before, after) = (actions(old), actions(new));
    for group in groups {
        let mut expected = named(&before, group).clone();
        expected["args"].as_array_mut().unwrap().push(json!({
            "name": "review", "flag": "--review", "kind": "text", "choices": null,
            "required": false, "many": false, "default": null,
            "help": "eight-character code from the group preview"
        }));
        let note = expected["agent_note"].as_str().unwrap();
        expected["agent_note"] = note
            .replace("showed> only", "showed> --review <preview code> only")
            .into();
        assert_eq!(named(&after, group), &expected);
    }
    assert_http_delta(old, new, &after);
}

#[test]
fn the_pinned_references_stay_byte_identical() {
    assert_eq!(pins().len(), 54);
    for (file, expected) in pins() {
        assert_eq!(sha256(&format!("{FIXTURES}/{file}")), expected, "{file}");
    }
}

#[test]
fn the_length_matches_the_recorded_content_length() {
    // Python wrote each header from `len(json.dumps(body).encode())`.
    for (file, _) in pins()
        .into_iter()
        .filter(|(file, _)| file.starts_with("http-reference-"))
    {
        let answers = rows(&format!("{FIXTURES}/{file}"));
        for index in CATALOG_ANSWERS {
            assert_eq!(
                answers[index]["headers"]["content-length"],
                json!(python_json_len(&answers[index]["body"]).to_string()),
                "{file} answer {index}"
            );
        }
    }
    assert_eq!(
        python_json_len(&json!({"a": [1, 2.0, "\u{e9}\n"], "b": null})),
        38
    );
}

#[test]
fn career_ops_only_adds_the_ops_actions() {
    let added = [
        "ops.install",
        "ops.status",
        "ops.coverage",
        "ops.run",
        "ops.mode",
    ];
    assert_only_adds("career-gains-v12", "career-ops-v13", &added);
    assert_http_delta(
        "career-gains-v12",
        "career-ops-v13",
        &actions("career-ops-v13"),
    );
}

#[test]
fn career_ops_trim_removes_the_overlap_actions_rewords_four_and_adds_jobs_levels() {
    let removed = set(&[
        "jobs.learn",
        "jobs.linkedin-import",
        "jobs.list",
        "jobs.preset",
        "jobs.rate",
        "jobs.scan",
    ]);
    let added = ["jobs.levels"];
    let reworded = BTreeMap::from([
        ("jobs.choose", set(&["args", "help"])),
        ("jobs.unchoose", set(&["args", "help"])),
        ("jobs.strategy", set(&["help"])),
        ("mail.scan", set(&["help"])),
    ]);
    let old_rows = actions("career-ops-v13");
    let old = by_name(&old_rows);
    let new = actions("career-ops-trim-v14");
    let old_names = set(&names(&old_rows));
    let new_names = set(&names(&new));
    assert_eq!(
        old_names
            .difference(&new_names)
            .cloned()
            .collect::<BTreeSet<_>>(),
        removed
    );
    assert_eq!(
        new_names
            .difference(&old_names)
            .cloned()
            .collect::<BTreeSet<_>>(),
        set(&added)
    );
    let kept: Vec<&str> = names(&old_rows)
        .into_iter()
        .filter(|action| !removed.contains(*action))
        .collect();
    assert_eq!(names(&without(&new, &added)), kept, "same order");
    for action in without(&new, &added) {
        let expected = reworded.get(name(&action)).cloned().unwrap_or_default();
        assert_eq!(
            changed_keys(old[name(&action)], &action),
            expected,
            "{}",
            name(&action)
        );
    }
    assert_http_delta("career-ops-v13", "career-ops-trim-v14", &new);
}

#[test]
fn feed_analysis_changes_only_its_own_actions() {
    let added = ["work.feed.pending", "work.feed.analyze"];
    assert_changes_only("ops-install-v16", "feed-analysis-v17", &added, &[]);
    assert_http_delta(
        "ops-install-v16",
        "feed-analysis-v17",
        &actions("feed-analysis-v17"),
    );
}

#[test]
fn income_only_adds_the_income_choice() {
    let mut expected = actions("sessions-page-v7");
    let metrics: Vec<&mut Value> = expected
        .iter_mut()
        .filter(|action| name(action) == "jobs.metric")
        .collect();
    let [metric]: [&mut Value; 1] = metrics.try_into().expect("one jobs.metric action");
    let choices: Vec<&mut Value> = metric["args"]
        .as_array_mut()
        .expect("an args list")
        .iter_mut()
        .filter(|arg| name(arg) == "name")
        .collect();
    let [choice]: [&mut Value; 1] = choices.try_into().expect("one name argument");
    choice["choices"]
        .as_array_mut()
        .expect("a choices list")
        .push(json!("income-per-hour"));
    let new = actions("income-v8");
    assert_eq!(new, expected);
    assert_http_delta("sessions-page-v7", "income-v8", &new);
}

#[test]
fn indie_dashboard_only_adds_the_dashboard_and_the_bet_flags() {
    let (added, changed) = (["indie.dashboard"], ["indie.bet"]);
    let new_bet_flags: BTreeSet<Option<&str>> = [
        "--deadline",
        "--goal",
        "--users",
        "--users-command",
        "--mrr",
        "--mrr-command",
        "--mrr-stripe",
    ]
    .into_iter()
    .map(Some)
    .collect();
    let (old, new) = (actions("proof-pack-v10"), actions("indie-dashboard-v11"));
    assert_eq!(only(&new, &added), added);
    assert_eq!(
        without(&new, &[added[0], changed[0]]),
        without(&old, &changed)
    );
    let (before, after) = (named(&old, "indie.bet"), named(&new, "indie.bet"));
    let flag = |arg: &Value| arg["flag"].as_str().map(str::to_owned);
    let old_flags: BTreeSet<Option<String>> = args(before).iter().map(flag).collect();
    let (kept, fresh): (Vec<Value>, Vec<Value>) = args(after)
        .iter()
        .cloned()
        .partition(|arg| old_flags.contains(&flag(arg)));
    assert_eq!(
        fresh
            .iter()
            .map(|arg| arg["flag"].as_str())
            .collect::<BTreeSet<_>>(),
        new_bet_flags
    );
    assert_eq!(kept, args(before));
    assert_http_delta("proof-pack-v10", "indie-dashboard-v11", &new);
}

#[test]
fn indie_readback_only_adds_the_two_handoff_flags() {
    let (old, new) = (actions("ops-install-v16"), actions("indie-readback-v17"));
    assert_eq!(names(&new), names(&old), "same actions, same order");
    let changed: BTreeMap<&str, BTreeSet<String>> = old
        .iter()
        .zip(&new)
        .filter(|(before, after)| before != after)
        .map(|(before, after)| (name(after), changed_keys(before, after)))
        .collect();
    assert_eq!(
        changed,
        BTreeMap::from([("work.session.handoff", set(&["args"]))])
    );
    let arg_names = |rows: &[Value]| set(&names(args(named(rows, "work.session.handoff"))));
    let (before, after) = (arg_names(&old), arg_names(&new));
    assert_eq!(
        after.difference(&before).cloned().collect::<BTreeSet<_>>(),
        set(&["actual_model", "actual_effort"])
    );
    assert!(before.is_subset(&after));
    assert_http_delta("ops-install-v16", "indie-readback-v17", &new);
}

#[test]
fn indie_reading_changes_only_its_own_actions() {
    let changed = ["indie.bet", "indie.measure"];
    assert_changes_only("ops-install-v16", "indie-reading-v17", &[], &changed);
    assert_http_delta(
        "ops-install-v16",
        "indie-reading-v17",
        &actions("indie-reading-v17"),
    );
}

#[test]
fn indie_only_adds_the_indie_and_peer_actions() {
    let added = [
        "indie.goal",
        "indie.income",
        "indie.scan",
        "indie.bets",
        "indie.bet",
        "indie.decide",
        "indie.measure",
        "indie.review",
        "indie.run",
        "indie.end",
        "peer.status",
        "peer.experiment",
    ];
    assert_only_adds("telemetry-v4", "indie-v5", &added);
    assert_http_delta("telemetry-v4", "indie-v5", &actions("indie-v5"));
}

#[test]
fn jobs_log_date_only_adds_the_date_option_to_jobs_log() {
    let (old, new) = (actions("ops-run-args-v17"), actions("jobs-log-date-v18"));
    assert_eq!(names(&new), names(&old));
    for (before, after) in old.iter().zip(&new) {
        if name(before) != "jobs.log" {
            assert_eq!(after, before, "{}", name(before));
        }
    }
    let (before, after) = (named(&old, "jobs.log"), named(&new, "jobs.log"));
    let (date, earlier) = args(after).split_last().expect("jobs.log has arguments");
    assert_eq!(earlier, args(before));
    assert_eq!(except(after, "args"), except(before, "args"));
    assert_eq!(
        (
            &date["name"],
            &date["flag"],
            &date["kind"],
            &date["required"],
            date.get("default")
        ),
        (
            &json!("date"),
            &json!("--date"),
            &json!("text"),
            &json!(false),
            Some(&Value::Null)
        )
    );
    assert_http_delta("ops-run-args-v17", "jobs-log-date-v18", &new);
}

#[test]
fn job_plan_only_adds_the_funnel_choice_to_jobs_metric() {
    let (mut old, new) = (actions("ops-install-v16"), actions("job-plan-v17"));
    let metric = old.iter_mut().find(|row| name(row) == "jobs.metric");
    let args = metric.expect("jobs.metric")["args"].as_array_mut().unwrap();
    let arg = args.iter_mut().find(|arg| arg["name"] == "name").unwrap();
    arg["choices"].as_array_mut().unwrap().push(json!("funnel"));
    assert_eq!(new, old);
    assert_http_delta("ops-install-v16", "job-plan-v17", &new);
}

#[test]
fn merge_train_takes_each_change_from_one_sibling_successor() {
    let siblings = [
        "job-plan-v17",
        "project-status-v17",
        "feed-analysis-v17",
        "project-sources-v17",
        "indie-readback-v17",
        "indie-reading-v17",
        "jobs-log-date-v18",
        "session-pr-v20",
    ];
    let expected = BTreeMap::from([
        ("jobs.log", "jobs-log-date-v18"),
        ("jobs.metric", "job-plan-v17"),
        ("work.project.source", "project-sources-v17"),
        ("work.project.list", "project-status-v17"),
        ("work.project.deactivate", "project-status-v17"),
        ("work.project.activate", "project-status-v17"),
        ("work.feed.pending", "feed-analysis-v17"),
        ("work.feed.analyze", "feed-analysis-v17"),
        ("work.session.handoff", "indie-readback-v17"),
        ("indie.bet", "indie-reading-v17"),
        ("indie.measure", "indie-reading-v17"),
        ("work.session.pr-state", "session-pr-v20"),
    ]);
    let (base, new) = (actions("signed-releases-v19"), actions("merge-train-v20"));
    assert_eq!(only(&new, &names(&base)), names(&base));
    let sibling_rows: Vec<(&str, Vec<Value>)> = siblings
        .iter()
        .map(|sibling| (*sibling, actions(sibling)))
        .collect();
    let kept = by_name(&base);
    let mut changed = BTreeMap::new();
    for action in &new {
        if kept.get(name(action)) == Some(&action) {
            continue;
        }
        let sources: Vec<&str> = sibling_rows
            .iter()
            .filter(|(_, rows)| by_name(rows).get(name(action)) == Some(&action))
            .map(|(sibling, _)| *sibling)
            .collect();
        assert_eq!(sources.len(), 1, "{}", name(action));
        changed.insert(name(action), sources[0]);
    }
    assert_eq!(changed, expected);
    assert_http_delta("signed-releases-v19", "merge-train-v20", &new);
}

#[test]
fn prep_time_changes_only_the_event_hints() {
    let (before, after) = (actions("peer-carry-v20"), actions("prep-time-v22"));
    assert_eq!(before.len(), after.len());
    let mut changed = Vec::new();
    for (old, new) in before.iter().zip(&after) {
        if old == new {
            continue;
        }
        changed.push(name(new).to_owned());
        let without_hint = |action: &Value| {
            let mut action = action.clone();
            let hints: Vec<&mut Value> = action["args"]
                .as_array_mut()
                .expect("an args list")
                .iter_mut()
                .filter(|arg| name(arg) == "event_on")
                .collect();
            let hint = hints.into_iter().next().expect("an event_on argument");
            let removed = hint.as_object_mut().expect("an object").remove("help");
            assert!(removed.is_some(), "event_on has a help text");
            action
        };
        assert_eq!(without_hint(old), without_hint(new));
    }
    changed.sort();
    assert_eq!(changed, ["work.project.add", "work.project.set"]);
}

#[test]
fn ops_run_args_only_changes_the_ops_run_args_argument() {
    let (old, new) = (actions("ops-install-v16"), actions("ops-run-args-v17"));
    assert_eq!(names(&new), names(&old));
    let changed: Vec<(&Value, &Value)> = old
        .iter()
        .zip(&new)
        .filter(|(before, after)| before != after)
        .collect();
    let [(before, after)] = changed[..] else {
        panic!("one action changes, not {}", changed.len());
    };
    assert_eq!(name(after), "ops.run");
    assert_eq!(except(after, "args"), except(before, "args"));
    assert_eq!(
        args(after)[0],
        args(before)[0],
        "the script argument stays required"
    );
    let (rest_before, rest_after) = (&args(before)[1], &args(after)[1]);
    assert_eq!(
        (&rest_before["required"], &rest_before["many"]),
        (&json!(true), &json!(false))
    );
    let mut expected = rest_before.clone();
    expected["required"] = json!(false);
    expected["many"] = json!(true);
    assert_eq!(rest_after, &expected);
    assert_http_delta("ops-install-v16", "ops-run-args-v17", &new);
}

#[test]
fn peer_carry_changes_only_the_action_catalog() {
    let added = ["peer.export", "peer.import"];
    let (old, new) = (actions("search-measures-v20"), actions("peer-carry-v20"));
    assert_eq!(without(&new, &added), old);
    assert_eq!(
        only(&new, &added).into_iter().collect::<BTreeSet<_>>(),
        set(&added)
    );
    for action in new.iter().filter(|action| added.contains(&name(action))) {
        assert_eq!(action["ui"], json!(false), "{}", name(action));
        assert!(truthy(&action["terminal_only"]), "{}", name(action));
    }
    assert_http_delta("search-measures-v20", "peer-carry-v20", &new);
}

#[test]
fn project_sources_changes_only_its_own_actions() {
    let changed = ["work.project.source"];
    assert_changes_only("ops-install-v16", "project-sources-v17", &[], &changed);
    assert_http_delta(
        "ops-install-v16",
        "project-sources-v17",
        &actions("project-sources-v17"),
    );
}

#[test]
fn project_status_adds_status_actions_and_the_list_filter_only() {
    let added = ["work.project.activate", "work.project.deactivate"];
    let old_rows = actions("ops-install-v16");
    let old = by_name(&old_rows);
    let new = actions("project-status-v17");
    let (old_names, new_names) = (set(&names(&old_rows)), set(&names(&new)));
    assert_eq!(
        new_names
            .difference(&old_names)
            .cloned()
            .collect::<BTreeSet<_>>(),
        set(&added)
    );
    assert!(old_names.is_subset(&new_names));
    for action in without(&new, &added) {
        let expected = if name(&action) == "work.project.list" {
            set(&["args"])
        } else {
            BTreeSet::new()
        };
        assert_eq!(
            changed_keys(old[name(&action)], &action),
            expected,
            "{}",
            name(&action)
        );
    }
    let old_args = by_name(args(old["work.project.list"]));
    let listing = named(&new, "work.project.list");
    let new_args = by_name(args(listing));
    let fresh: Vec<&str> = new_args
        .keys()
        .filter(|arg| !old_args.contains_key(*arg))
        .copied()
        .collect();
    assert_eq!(fresh, ["status"]);
    assert_eq!(
        new_args["status"]["choices"],
        json!(["active", "inactive", "all"])
    );
    for (arg, before) in &old_args {
        assert_eq!(new_args[arg], *before, "{arg}");
    }
    assert_http_delta("ops-install-v16", "project-status-v17", &new);
}

/// A v2 successor is frozen v1 with one pre-registered delta after its anchor action.
fn assert_preregistered_delta(
    delta_file: &str,
    delta_sha256: &str,
    (before_anchor, after_anchor): (&str, &str),
    successor: &str,
    content_length: usize,
) {
    assert_eq!(sha256(delta_file), delta_sha256);
    let delta = rows(delta_file);
    let (old, new) = (actions("v1"), actions(successor));
    let old_names = names(&old);
    for anchor in [before_anchor, after_anchor] {
        let count = old_names.iter().filter(|action| **action == anchor).count();
        assert_eq!(count, 1, "{anchor}");
    }
    let anchor = old_names
        .iter()
        .position(|action| *action == before_anchor)
        .expect("the anchor action")
        + 1;
    assert_eq!(old_names[anchor], after_anchor);
    assert!(!delta.iter().any(|item| old_names.contains(&name(item))));
    let expected = [&old[..anchor], &delta[..], &old[anchor..]].concat();
    assert_eq!(new, expected);
    let (original_http, successor_http) = (http("v1"), http(successor));
    assert_eq!(original_http.len(), successor_http.len());
    for (index, (before, after)) in original_http.iter().zip(&successor_http).enumerate() {
        if CATALOG_ANSWERS.contains(&index) {
            assert_eq!(
                (&before["method"], &before["path"], &before["status"]),
                (&json!("GET"), &json!("/api/actions"), &json!(200))
            );
            assert_eq!(before["body"], json!({ "actions": old }));
            assert_eq!(before["headers"]["content-length"], json!("142809"));
            let expected = with_catalog(before, &new);
            assert_eq!(
                expected["headers"]["content-length"],
                json!(content_length.to_string())
            );
            assert_eq!(after, &expected);
        } else {
            assert_eq!(after, before);
        }
    }
}

#[test]
fn promise_successor_is_only_the_preregistered_delta() {
    assert_preregistered_delta(
        "docs/plans/2026-11-08-promise-action-delta.json",
        "320f56dc37908b55b21a01d119cb676844018c140652e1d93c8811f908e6671f",
        ("work.promise.add", "work.promise.done"),
        "promise-v2",
        144_202,
    );
}

#[test]
fn rules_successor_is_only_the_preregistered_delta() {
    assert_preregistered_delta(
        "docs/plans/2026-11-08-rules-action-delta.json",
        "e776df411b7f03ec602d8bbf57289d17280e24aeab1f118b3f352bd2e83f65db",
        ("work.project.memory", "work.project.sync"),
        "rules-v2",
        144_198,
    );
}

#[test]
fn combined_successor_adds_only_rules_to_the_promise_reference() {
    let delta = rows("docs/plans/2026-11-08-rules-action-delta.json");
    let (old, new) = (actions("promise-v2"), actions("rules-promise-v3"));
    let anchor = names(&old)
        .iter()
        .position(|action| *action == "work.project.memory")
        .expect("the anchor action")
        + 1;
    assert_eq!(new, [&old[..anchor], &delta[..], &old[anchor..]].concat());
    let (old_http, new_http) = (http("promise-v2"), http("rules-promise-v3"));
    assert_eq!(old_http.len(), new_http.len());
    for (index, (before, after)) in old_http.iter().zip(&new_http).enumerate() {
        if CATALOG_ANSWERS.contains(&index) {
            assert_eq!(before["body"]["actions"], Value::Array(old.clone()));
            let expected = with_catalog(before, &new);
            assert_eq!(expected["headers"]["content-length"], json!("145591"));
            assert_eq!(after, &expected);
        } else {
            assert_eq!(after, before);
        }
    }
}

#[test]
fn proof_pack_successors_only_add_the_pack_flag() {
    let pack = json!({
        "name": "pack",
        "flag": "--pack",
        "kind": "flag",
        "choices": null,
        "required": false,
        "many": false,
        "help": "write a private proof pack page: accomplishments, public proof links, and a suggested LinkedIn headline, about text and bullets (public facts only)",
        "default": null,
    });
    for (old_revision, new_revision) in [
        ("income-v8", "proof-pack-v9"),
        ("telemetry-users-v9", "proof-pack-v10"),
    ] {
        let (old, new) = (actions(old_revision), actions(new_revision));
        assert_eq!(old.len(), new.len());
        for (before, after) in old.iter().zip(&new) {
            if name(before) != "work.linkedin" {
                assert_eq!(after, before);
                continue;
            }
            let added: Vec<&Value> = args(after)
                .iter()
                .filter(|arg| !args(before).contains(arg))
                .collect();
            let [added] = added[..] else {
                panic!("one argument is added, not {}", added.len());
            };
            for (key, expected) in pack.as_object().expect("an object") {
                assert_eq!(added.get(key).unwrap_or(&Value::Null), expected, "{key}");
            }
            let others: Vec<Value> = args(after)
                .iter()
                .filter(|arg| name(arg) != "pack")
                .cloned()
                .collect();
            assert_eq!(others, args(before));
            assert_eq!(except(after, "args"), except(before, "args"));
        }
        assert_http_delta(old_revision, new_revision, &new);
    }
}

#[test]
fn proof_store_only_adds_the_six_proof_store_actions() {
    let added = [
        "work.proofs.save",
        "work.proofs.import",
        "work.proofs.list",
        "work.proofs.view",
        "work.proofs.correct",
        "work.proofs.retire",
    ];
    let (old, new) = (actions("career-ops-trim-v14"), actions("proof-store-v15"));
    let old_names = names(&old);
    let fresh: Vec<&str> = names(&new)
        .into_iter()
        .filter(|action| !old_names.contains(action))
        .collect();
    assert_eq!(fresh, added);
    assert_eq!(
        without(&new, &added),
        old,
        "every other action is unchanged, in the same order"
    );
    for action in new.iter().filter(|action| added.contains(&name(action))) {
        assert!(truthy(&action["ui"]), "{}", name(action));
        assert_eq!(action.get("terminal_only"), Some(&Value::Null));
        assert_eq!(action.get("confirm"), Some(&Value::Null));
    }
    let note = named(&new, "work.proofs.save")["agent_note"]
        .as_str()
        .expect("a text note");
    assert!(note.starts_with("agents: run it after every judge pass"));
    assert_http_delta("career-ops-trim-v14", "proof-store-v15", &new);
}

#[test]
fn search_measures_changes_only_the_search_actions() {
    let (previous, current) = (actions("work-indie-v22"), actions("search-measures-v20"));
    assert_eq!(names(&current), names(&previous));
    let mut changed: Vec<&str> = previous
        .iter()
        .zip(&current)
        .filter(|(before, after)| before != after)
        .map(|(_, after)| name(after))
        .collect();
    changed.sort_unstable();
    assert_eq!(changed, ["drill.next", "jobs.search-start"]);
    assert_http_delta("work-indie-v22", "search-measures-v20", &current);
}

#[test]
fn search_only_adds_the_job_search_actions() {
    let added = [
        "jobs.search-start",
        "jobs.hours",
        "jobs.metric",
        "jobs.week",
        "jobs.plan",
    ];
    assert_only_adds("indie-v5", "search-v6", &added);
    assert_http_delta("indie-v5", "search-v6", &actions("search-v6"));
}

#[test]
fn sessions_page_only_adds_the_sessions_page_action() {
    assert_only_adds("search-v6", "sessions-page-v7", &["day.sessions-page"]);
    assert_http_delta(
        "search-v6",
        "sessions-page-v7",
        &actions("sessions-page-v7"),
    );
}

#[test]
fn team_settings_changes_only_the_action_catalog() {
    let (old, new) = (actions("ops-run-args-v17"), actions("team-settings-v18"));
    assert_eq!(without(&new, &["settings.team"]), old);
    assert_eq!(only(&new, &["settings.team"]).len(), 1);
    assert_http_delta("ops-run-args-v17", "team-settings-v18", &new);
}

#[test]
fn telemetry_changes_only_the_telemetry_actions() {
    let changed = [
        "telemetry.status",
        "telemetry.on",
        "telemetry.off",
        "telemetry.send",
    ];
    let added = "telemetry.record-install";
    let (old, new) = (actions("rules-promise-v3"), actions("telemetry-v4"));
    let new_names = names(&new);
    let places: Vec<usize> = (0..new_names.len())
        .filter(|index| new_names[*index] == added)
        .collect();
    let [place] = places[..] else {
        panic!("{added} appears {} times", places.len());
    };
    assert!(place > 0 && new_names[place - 1] == "telemetry.send");
    let kept = without(&new, &[added]);
    assert_eq!(names(&kept), names(&old));
    for (before, after) in old.iter().zip(&kept) {
        if changed.contains(&name(before)) {
            assert_ne!(before, after, "{}", name(before));
        } else {
            assert_eq!(before, after, "{}", name(before));
        }
    }
    assert_http_delta("rules-promise-v3", "telemetry-v4", &new);
}

#[test]
fn telemetry_users_successors_only_add_the_telemetry_users_action() {
    for (old_revision, new_revision) in [
        ("sessions-page-v7", "telemetry-users-v8"),
        ("income-v8", "telemetry-users-v9"),
    ] {
        assert_only_adds(old_revision, new_revision, &["telemetry.users"]);
        assert_http_delta(old_revision, new_revision, &actions(new_revision));
    }
}

fn check_indie_confirm(old: &[Value], new: &[Value]) {
    assert_eq!(old.len(), 281);
    assert_eq!(names(new), names(old));
    let mut changed = Vec::new();
    for (before, after) in old.iter().zip(new) {
        if before == after {
            continue;
        }
        let action = name(before);
        changed.push(action);
        assert!(
            truthy(&after["confirm"]),
            "missing confirmation for {action}"
        );
        assert_ne!(after["confirm"], before["confirm"], "{action}");
        let flags = |row: &Value| {
            args(row)
                .iter()
                .map(|arg| arg["flag"].clone())
                .collect::<Vec<_>>()
        };
        let mut expected = flags(before);
        if action != "indie.measure" {
            expected.insert(expected.len() - 1, json!("--yes"));
        }
        assert_eq!(flags(after), expected, "flag order for {action}");
        if action == "indie.measure" {
            continue;
        }
        let yes = &args(after)[expected.len() - 2];
        assert_eq!(yes["name"], "yes");
        assert_eq!(yes["kind"], "flag");
        assert_eq!(yes["required"], false);
        assert_eq!(yes.get("default"), Some(&Value::Null));
    }
    changed.sort_unstable();
    assert_eq!(changed, ["indie.goal", "indie.income", "indie.measure"]);
}

#[test]
fn indie_confirm_only_gates_the_three_owner_writes() {
    let new = actions("indie-confirm-v24");
    check_indie_confirm(&actions("study-hours"), &new);
    assert_http_delta("study-hours", "indie-confirm-v24", &new);
}

#[test]
#[should_panic(expected = "missing confirmation for indie.measure")]
fn indie_confirm_rejects_missing_confirmation() {
    let mut new = actions("indie-confirm-v24");
    new.iter_mut().find(|a| name(a) == "indie.measure").unwrap()["confirm"] = Value::Null;
    check_indie_confirm(&actions("study-hours"), &new);
}

#[test]
#[should_panic(expected = "flag order for indie.goal")]
fn indie_confirm_rejects_misplaced_yes() {
    let mut new = actions("indie-confirm-v24");
    let goal = new.iter_mut().find(|a| name(a) == "indie.goal").unwrap();
    let args = goal["args"].as_array_mut().unwrap();
    let last = args.len() - 1;
    args.swap(last, last - 1);
    check_indie_confirm(&actions("study-hours"), &new);
}

#[test]
fn work_indie_only_changes_two_command_pointers() {
    let mut expected = actions("refresh-v21");
    for (name, field, old, new) in [
        (
            "day.sessions-page",
            "terminal_only",
            "/work or /indie",
            "/work",
        ),
        ("indie.decide", "agent_note", "/indie", "/work indie"),
    ] {
        let row = expected.iter_mut().find(|row| row["name"] == name).unwrap();
        let text = row[field].as_str().unwrap();
        assert!(text.contains(old));
        row[field] = Value::String(text.replace(old, new));
    }
    assert_eq!(actions("work-indie-v22"), expected);
    assert_http_delta("refresh-v21", "work-indie-v22", &expected);
}

#[test]
fn refresh_successor_adds_only_force() {
    for (file, expected) in [
        (
            "actions-reference-merge-train-v20.json",
            "c4a34a9d6ec043ca2703446453ed325ee2f42df48e93114cbae4a08cb5afffac",
        ),
        (
            "http-reference-merge-train-v20.json",
            "623aa33ccd5347e19708efcd173627ec8e440cd2b9ef48014bc9040d894dd598",
        ),
    ] {
        assert_eq!(sha256(&format!("{FIXTURES}/{file}")), expected, "{file}");
    }
    assert_changes_only("merge-train-v20", "refresh-v21", &[], &["day.start"]);
    let current = actions("refresh-v21");
    let mut without_force = current.clone();
    let start = without_force
        .iter_mut()
        .find(|row| name(row) == "day.start")
        .expect("day.start is in the catalog");
    let flags = start["args"].as_array_mut().expect("an args list");
    let before = flags.len();
    flags.retain(|arg| arg["flag"] != "--force");
    assert_eq!(before - flags.len(), 1);
    assert_eq!(without_force, actions("merge-train-v20"));
    assert_http_delta("merge-train-v20", "refresh-v21", &current);
}

#[test]
fn signed_releases_add_plugin_update_and_the_signer_flag() {
    for (file, expected) in [
        (
            "actions-reference-signed-releases-v15.json",
            "d9b2a89b0b78e7acd1ac66ff3da6786195fc295a63eba87833e478b7c3fc7b35",
        ),
        (
            "http-reference-signed-releases-v15.json",
            "1da406ba808dd211db6596e42550cb6426a13abf05d3a300edcd61169a052914",
        ),
    ] {
        assert_eq!(sha256(&format!("{FIXTURES}/{file}")), expected, "{file}");
    }
    assert_changes_only(
        "team-settings-v18",
        "signed-releases-v19",
        &["plugin.update"],
        &["plugin.add"],
    );
    let current = actions("signed-releases-v19");
    let signers = args(named(&current, "plugin.add"))
        .iter()
        .filter(|arg| arg["flag"] == "--signer")
        .count();
    assert_eq!(signers, 1);
    assert_http_delta("team-settings-v18", "signed-releases-v19", &current);
}

/// `--base` belongs to `--rebase` and takes a ref (#1801).
#[test]
fn the_base_ref_option_is_read_only_with_rebase() {
    let repo = tempfile::tempdir().unwrap();
    let code = |args: &[&str]| {
        std::process::Command::new(env!("CARGO_BIN_EXE_careerbrew-xtask"))
            .args(["catalog-successor", "--repo"])
            .arg(repo.path())
            .args(args)
            .output()
            .unwrap()
            .status
            .code()
    };
    for usage in [
        &["--base", "train", "name"][..],
        &["--rebase", "--base"],
        &["--rebase", "--base", "-x"],
    ] {
        assert_eq!(code(usage), Some(2), "{usage:?}");
    }
    // Accepted, then refused: the folder is not a checkout.
    assert_eq!(code(&["--rebase", "--base", "train"]), Some(1));
}
