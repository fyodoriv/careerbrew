//! `career gain add`, `career gain judge` and `career gains` against Python's
//! recorded answers (test_career_gains.py).
mod common;
#[path = "common/oracle.rs"]
mod oracle;

use common::*;
use oracle::{assert_same, prepare_setup};

const ZONE: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\n");
/// The marker that keeps a data folder plaintext (`Store::encryption_enabled`).
const PLAIN: (&str, &str) = (".plaintext", "");

const NOW: &str = "2026-12-01T10:00:00";

const GAINS: (&str, &str) = (
    "career/gains.jsonl",
    "{\"id\": \"g001\", \"stage\": \"reply\", \"tool\": \"careerbrew\", \"how\": \"synthetic\", \"evidence\": \"event:cli.run@2026-11-02T10:00:00Z\", \"evidence_kind\": \"event\", \"day\": \"2026-11-02\", \"spend_usd\": 20.0, \"added_at\": \"2026-11-02T10:00:00+00:00\", \"state\": \"confirmed\", \"rounds\": [{\"at\": \"2026-11-03T10:00:00+00:00\", \"result\": \"confirmed\", \"votes\": {\"caused\": 2, \"helped\": 1, \"no\": 0}, \"cited\": 3}]}\n\
     {\"id\": \"g002\", \"stage\": \"screen\", \"tool\": \"agentbrew\", \"how\": \"synthetic\", \"evidence\": \"https://github.com/example/tool/pull/7\", \"evidence_kind\": \"url\", \"day\": \"2026-11-20\", \"spend_usd\": 120.0, \"added_at\": \"2026-11-20T10:00:00+00:00\", \"state\": \"rejected\", \"rounds\": [{\"at\": \"2026-11-21T10:00:00+00:00\", \"result\": \"rejected\"}]}\n\
     {\"id\": \"g003\", \"stage\": \"staff-evidence\", \"tool\": \"careerbrew\", \"how\": \"synthetic\", \"evidence\": \"https://github.com/example/tool/commit/abcdef0\", \"evidence_kind\": \"url\", \"day\": \"2026-11-28\", \"spend_usd\": 10.0, \"added_at\": \"2026-11-28T10:00:00+00:00\", \"state\": \"unconfirmed\", \"rounds\": [{\"votes\": {\"no\": 3}}, {\"votes\": {\"helped\": 1, \"no\": 2}}], \"task\": \"t9\"}\n",
);

const PENDING: (&str, &str) = (
    "career/gains.jsonl",
    "{\"id\": \"g001\", \"stage\": \"offer\", \"tool\": \"dotfiles\", \"how\": \"synthetic\", \"evidence\": \"https://github.com/example/tool/pull/1\", \"evidence_kind\": \"url\", \"day\": \"2026-11-30\", \"spend_usd\": 1.0, \"added_at\": \"2026-11-30T10:00:00+00:00\", \"state\": \"pending\", \"rounds\": []}\n",
);

const LOG: &str = "{\"event\": \"cli.run\", \"ts\": \"2026-11-02T10:00:00Z\", \"v\": \"0.2.0\", \"command\": \"work\", \"ms\": 12, \"ok\": true, \"other\": \"left out\"}\n";
const ATTEMPTS: (&str, &str) = (
    "tutor/attempts.jsonl",
    "{\"item\": \"graph-1\", \"at\": \"2026-11-02T10:00:00+00:00\", \"round\": 1, \"score\": 3}\n",
);

const CAUSED: &str = "<think>\nVERDICT: no\n</think>\n**x**\nverdict: Caused.\nCITE: `https://github.com/example/tool/pull/1`\nREASON: the pull request shows it\n";

fn home(id: &'static str, files: &'static [(&'static str, &'static str)]) -> Home {
    prepare_setup(&Setup {
        id,
        cli: &[],
        files,
    })
}

fn same(home: &Home, args: &[&str], label: &str) {
    assert_same(home, args, true, label);
}

/// Rust ends the command itself: exit 1, no output, and one sentence.
fn rust_stops(home: &Home, args: &[&str], needle: &str, label: &str) {
    let mut direct = std::process::Command::new(BIN);
    direct.args(args);
    base(&mut direct, home);
    let done = direct.output().unwrap();
    let error = String::from_utf8_lossy(&done.stderr);
    assert_eq!(done.status.code(), Some(1), "{label}: {error}");
    assert!(done.stdout.is_empty(), "{label}");
    assert!(!error.contains("CANARY-GAIN-7Q"), "{label}");
    assert!(error.contains(needle), "{label}: {error}");
}

#[test]
fn career_gains_match_python() {
    strict(NOW);
    let h = home("rust28g-gains", &[ZONE, PLAIN, GAINS]);
    for args in [
        &["career", "gains"][..],
        &["career", "gains", "--json"],
        &["career", "gains", "--confirmed"],
        &["career", "gains", "--tool", "careerbrew"],
        &["career", "gains", "--tool", "careerbrew", "--json"],
        &["career", "gains", "--since", "2026-11-20"],
        &[
            "career",
            "gains",
            "--since",
            "2026-11-20",
            "--confirmed",
            "--json",
        ],
        &["career", "gains", "--since", "2026-11-31"],
        &["career", "gains", "--since", "20261120", "--json"],
    ] {
        same(&h, args, "gains list");
    }
    let edited = home(
        "rust28g-gains-edited",
        &[
            ZONE,
            PLAIN,
            (
                "career/gains.jsonl",
                "{\"id\": \"g001\", \"stage\": \"reply\", \"tool\": \"careerbrew\", \"how\": \"synthetic\", \"evidence\": \"https://github.com/example/tool/pull/1\", \"evidence_kind\": \"url\", \"day\": \"nov\", \"spend_usd\": 1.0, \"added_at\": \"2026-11-02T10:00:00+00:00\", \"state\": \"confirmed\", \"rounds\": []}\n",
            ),
        ],
    );
    same(&edited, &["career", "gains"], "gains with an edited day");
    let empty = home("rust28g-gains-empty", &[ZONE, PLAIN]);
    same(&empty, &["career", "gains"], "gains empty");
    same(&empty, &["career", "gains", "--json"], "gains empty json");
    let damaged = home(
        "rust28g-gains-damaged",
        &[ZONE, PLAIN, ("career/gains.jsonl", "{\"id\": 1}\n")],
    );
    rust_stops(
        &damaged,
        &["career", "gains"],
        "career/gains.jsonl holds a row",
        "gains damaged",
    );
}

/// Building a home empties its event log, so a test that needs a saved row
/// writes it afterwards, into the home and into the copy each run restores.
fn keep_log(home: &Home, log: &str) {
    let live = home.home.parent().unwrap();
    let data = home.data.strip_prefix(live).unwrap();
    for root in [live.to_path_buf(), live.with_file_name("snap")] {
        let logs = root.join(data).join("logs");
        std::fs::create_dir_all(&logs).unwrap();
        std::fs::write(logs.join("events.jsonl"), log).unwrap();
    }
}

/// The model gets exactly Python's text, which holds neither `how` nor the
/// spend, for a URL, an event and a drill gain.
#[test]
fn career_gain_judges_receive_pythons_prompt() {
    strict(NOW);
    let ledger: String = [
        ("g001", "https://github.com/example/tool/pull/1", "url"),
        ("g002", "event:cli.run@2026-11-02T10:00:00Z", "event"),
        ("g003", "drill:graph-1@2026-11-02T10:00:00+00:00", "drill"),
    ]
    .iter()
    .map(|(id, evidence, kind)| {
        format!(
            "{}\n",
            serde_json::json!({
                "id": id, "stage": "offer", "tool": "dotfiles", "how": "SECRET-HOW synthetic",
                "evidence": evidence, "evidence_kind": kind, "day": "2026-11-30",
                "spend_usd": 77.25, "added_at": "2026-11-30T10:00:00+00:00",
                "state": "pending", "rounds": [],
            })
        )
    })
    .collect();
    let ledger_key = ledger.clone();
    let files: &'static [(&'static str, &'static str)] = Box::leak(Box::new([
        ZONE,
        PLAIN,
        ATTEMPTS,
        ("career/gains.jsonl", Box::leak(ledger.into_boxed_str())),
    ]));
    let mut h = home("rust28g-prompt", files);
    let answers = judges(&mut h, "VERDICT: no\n");
    keep_log(&h, LOG);

    let script =
        "import json\nfrom careerbrew import career_gains as cg\nprint(json.dumps([cg.prompt(g, lens) for g in cg.gains() for lens in cg.LENSES[:cg.JUDGES]]))";
    let want = oracle::answer("prompt", serde_json::json!([script, ledger_key]), || {
        let mut reference = std::process::Command::new(repo().join(".venv/bin/python"));
        reference.args(["-P", "-s", "-B", "-c", script]);
        base(&mut reference, &h);
        let reference = reference.output().unwrap();
        assert!(reference.status.success(), "{reference:?}");
        serde_json::from_slice(&reference.stdout).unwrap()
    });
    let want: Vec<String> = serde_json::from_value(want).unwrap();

    let requests = answers.join("requests.jsonl");
    std::fs::write(&requests, "").unwrap();
    let mut direct = std::process::Command::new(BIN);
    direct.args(["career", "gain", "judge"]);
    base(&mut direct, &h);
    let done = direct.output().unwrap();
    assert_eq!(done.status.code(), Some(0), "{done:?}");
    let got: Vec<String> = std::fs::read_to_string(requests)
        .unwrap()
        .lines()
        .map(|line| {
            let sent: serde_json::Value = serde_json::from_str(line).unwrap();
            let messages = sent["messages"].as_array().unwrap();
            messages.last().unwrap()["content"]
                .as_str()
                .unwrap()
                .to_owned()
        })
        .collect();
    assert_eq!(got.len(), 9);
    assert_eq!(got, want);
    for prompt in &got {
        for private in ["SECRET-HOW", "77.25", "spend", "left out"] {
            assert!(!prompt.contains(private), "{private}: {prompt}");
        }
    }
}

/// Records one reply for the local judge route. The folder sits inside the
/// home, so its random path stays out of the recorded inputs.
fn judges(home: &mut Home, reply: &str) -> std::path::PathBuf {
    let answers = home._dir.path().join("answers");
    let folder = answers.join("localhost:11434");
    std::fs::create_dir_all(&folder).unwrap();
    let body = serde_json::json!({"choices": [{"message": {"content": reply}}]});
    std::fs::write(folder.join("v1_chat_completions.json"), body.to_string()).unwrap();
    with_env(home, "CAREERBREW_HTTP_FIXTURES", answers.to_str().unwrap());
    answers
}

#[test]
fn career_gain_judge_matches_python() {
    strict(NOW);
    let h = home("rust28g-judge", &[ZONE, PLAIN, GAINS]);
    same(&h, &["career", "gain", "judge"], "judge none pending");
    same(&h, &["career", "gain", "judge", "--json"], "judge json");
    same(&h, &["career", "gain", "judge", "g404"], "judge unknown id");
    same(
        &h,
        &["career", "gain", "judge", "g001"],
        "judge a confirmed gain",
    );
    same(
        &h,
        &["career", "gain", "judge", "g001", "--json"],
        "judge a confirmed gain json",
    );
    for (id, reply, label) in [
        ("rust28g-judge-caused", CAUSED, "judge confirms"),
        (
            "rust28g-judge-no",
            "VERDICT: no\nCITE: none\n",
            "judge says no",
        ),
        ("rust28g-judge-silent", "  ", "judge without a model"),
    ] {
        for json in [false, true] {
            let mut pending = home(id, &[ZONE, PLAIN, PENDING]);
            judges(&mut pending, reply);
            let mut args = vec!["career", "gain", "judge"];
            if json {
                args.push("--json");
            }
            same(&pending, &args, label);
        }
    }
    let mut second = home(
        "rust28g-judge-second",
        &[
            ZONE,
            PLAIN,
            (
                "career/gains.jsonl",
                "{\"id\": \"g001\", \"stage\": \"offer\", \"tool\": \"dotfiles\", \"how\": \"synthetic\", \"evidence\": \"https://github.com/example/tool/pull/1\", \"evidence_kind\": \"url\", \"day\": \"2026-11-30\", \"spend_usd\": 1.0, \"added_at\": \"2026-11-30T10:00:00+00:00\", \"state\": \"pending\", \"rounds\": [{\"result\": \"pending\"}]}\n",
            ),
        ],
    );
    judges(&mut second, "VERDICT: no\n");
    same(
        &second,
        &["career", "gain", "judge", "g001"],
        "judge files a task",
    );
    let over = home(
        "rust28g-judge-over",
        &[
            ZONE,
            PLAIN,
            PENDING,
            (
                "jobs/search-hours.jsonl",
                "{\"day\": \"2026-11-29\", \"hours\": 9.5}\n",
            ),
        ],
    );
    same(&over, &["career", "gain", "judge"], "judge over the hours");
    same(
        &over,
        &["career", "gain", "judge", "--json"],
        "judge over the hours json",
    );
}

#[test]
fn career_gain_add_matches_python() {
    strict(NOW);
    let files: &'static [(&'static str, &'static str)] = Box::leak(Box::new([
        ZONE,
        PLAIN,
        ATTEMPTS,
        ("profile.yaml", "sensitive: [secretrepo]\n"),
    ]));
    let h = home("rust28g-add", files);
    let add = |how: &'static str, evidence: &'static str| {
        vec![
            "career",
            "gain",
            "add",
            "--stage",
            "reply",
            "--tool",
            "careerbrew",
            "--how",
            how,
            "--evidence",
            evidence,
            "--spend-usd",
            "10",
        ]
    };
    same(&h, &add("   ", "event:x@y"), "add empty how");
    let long: &'static str = Box::leak("w ".repeat(201).into_boxed_str());
    same(&h, &add(long, "event:x@y"), "add long how");
    same(&h, &add("synthetic help", "nothing"), "add bad evidence");
    let url = "https://github.com/example/tool/pull/1";
    same(&h, &add("synthetic\u{a0} help  é", url), "add a URL gain");
    same(
        &h,
        &add("help", "https://github.com/secretrepo/tool/pull/1"),
        "add a private URL",
    );
    keep_log(&h, LOG);
    restore(&h);
    let mut direct = std::process::Command::new(BIN);
    direct.args(add("help", "event:cli.run@2026-11-02T10:00:00Z"));
    base(&mut direct, &h);
    let done = direct.output().unwrap();
    assert_eq!(done.status.code(), Some(0), "{done:?}");
    same(
        &h,
        &add("help", "event:cli.run@2026-11-02T10:00:00Z"),
        "add an event gain",
    );
    same(
        &h,
        &add("help", "drill:graph-1@2026-11-02T10:00:00+00:00"),
        "add a drill gain",
    );
    same(
        &h,
        &add("help", "drill:graph-2@2026-11-02T10:00:00+00:00"),
        "add an unknown drill",
    );
    for extra in [
        &["--day", "2026-11-30", "--json"][..],
        &["--day", "20261130"],
        &["--day", "2026-12-02"],
        &["--day", "yesterday"],
    ] {
        let mut args = add("help", url);
        args.extend_from_slice(extra);
        same(&h, &args, "add on a day");
    }
    let mut spend = add("help", url);
    *spend.last_mut().unwrap() = "200000";
    same(&h, &spend, "add too much spend");
    let second = home("rust28g-add-second", &[ZONE, PLAIN, GAINS]);
    same(&second, &add("help", url), "add to a ledger");
}

#[cfg(target_os = "linux")]
#[test]
fn three_judges_share_one_log_pass() {
    activity_child(&["career", "gain", "judge", "g001"]);
    strict(NOW);
    let mut h = home("gain-event", &[ZONE, PLAIN, PENDING]);
    let mut ledger: serde_json::Value = serde_json::from_str(PENDING.1).unwrap();
    ledger["evidence"] = "event:cli.run@2026-11-02T10:00:00Z".into();
    ledger["evidence_kind"] = "event".into();
    std::fs::write(h.data.join(PENDING.0), format!("{ledger}\n")).unwrap();
    let answers = judges(&mut h, "VERDICT: no\n");
    let requests = answers.join("requests.jsonl");
    std::fs::write(&requests, "").unwrap();
    activity_reads(&h, &(old_polls() + LOG), 1);
    let requests = std::fs::read_to_string(requests).unwrap();
    assert_eq!(requests.lines().count(), 3);
    assert!(requests
        .lines()
        .all(|line| line.contains("cli.run") && !line.contains("left out")));
}

// #3445 intentionally differs from Python, which numbers a gain by the row count.

/// A home whose ledger holds one pending gain for each id.
fn numbered(name: &'static str, ids: &[&str]) -> Home {
    let ledger: String = ids.iter().map(|id| PENDING.1.replace("g001", id)).collect();
    let files: &'static [(&'static str, &'static str)] = Box::leak(Box::new([
        ZONE,
        PLAIN,
        ("career/gains.jsonl", Box::leak(ledger.into_boxed_str())),
    ]));
    home(name, files)
}

const ADD: [&str; 13] = [
    "career",
    "gain",
    "add",
    "--stage",
    "reply",
    "--tool",
    "careerbrew",
    "--how",
    "synthetic",
    "--evidence",
    "https://github.com/example/tool/pull/1",
    "--spend-usd",
    "10",
];

fn ledger(home: &Home) -> String {
    std::fs::read_to_string(home.data.join(PENDING.0)).unwrap()
}

#[test]
fn an_added_gain_never_repeats_an_id() {
    strict(NOW);
    // g001 of three was deleted, so the row count plus one is taken.
    let h = numbered("gain-id-gap", &["g002", "g003"]);
    let before = ledger(&h);
    let adds: Vec<_> = (0..2)
        .map(|_| {
            let mut add = std::process::Command::new(BIN);
            add.args(ADD)
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped());
            base(&mut add, &h);
            add.spawn().unwrap()
        })
        .collect();
    for add in adds {
        let done = add.wait_with_output().unwrap();
        assert_eq!(done.status.code(), Some(0), "{done:?}");
    }
    let after = ledger(&h);
    let ids: Vec<String> = after
        .lines()
        .map(|line| {
            let row: serde_json::Value = serde_json::from_str(line).unwrap();
            row["id"].as_str().unwrap().to_owned()
        })
        .collect();
    let unique: std::collections::BTreeSet<&String> = ids.iter().collect();
    assert_eq!((ids.len(), unique.len()), (4, 4), "{ids:?}");
    for (old, kept) in before.lines().zip(after.lines()) {
        let parsed = |row| serde_json::from_str::<serde_json::Value>(row).unwrap();
        assert_eq!(parsed(old), parsed(kept));
    }
}

#[test]
fn a_repeated_id_stops_add_and_the_list() {
    strict(NOW);
    let h = numbered(
        "gain-id-twice",
        &["a", "CANARY-GAIN-7Q", "b", "c", "CANARY-GAIN-7Q"],
    );
    std::fs::write(h.data.join("sensitive-terms.txt"), "CANARY-GAIN-7Q\n").unwrap();
    let before = ledger(&h);
    let needle = "career/gains.jsonl uses one gain id more than once, in rows 2 and 5, so give each gain a unique id with `careerbrew data edit career/gains.jsonl`.";
    for args in [
        &ADD[..],
        &["career", "gains"],
        &["career", "gains", "--json"],
        &["career", "gains", "--confirmed"],
        &["career", "gains", "--tool", "careerbrew"],
    ] {
        rust_stops(&h, args, needle, &args.join(" "));
        assert_eq!(ledger(&h), before);
    }
}

#[test]
fn duplicate_positions_include_non_text_rows() {
    strict(NOW);
    let h = numbered("gain-non-text", &["first", "g003", "g003"]);
    let before = ledger(&h).replace("\"first\"", "42");
    std::fs::write(h.data.join(PENDING.0), &before).unwrap();
    rust_stops(&h, &ADD, "in rows 2 and 3,", "add");
    rust_stops(
        &h,
        &["career", "gains"],
        "career/gains.jsonl holds a row this command cannot read",
        "list",
    );
    let judge = native_command(&h, &["career", "gain", "judge", "g003"])
        .output()
        .unwrap();
    assert_eq!(judge.status.code(), Some(1));
    let text = String::from_utf8(judge.stdout).unwrap();
    for row in ["row 2", "row 3"] {
        assert!(
            text.lines()
                .any(|line| line.contains(row) && line.contains("duplicate id")),
            "{text}"
        );
    }
    assert_eq!(ledger(&h), before);
}

#[test]
fn gain_ids_match_exactly_and_report_all_repeats() {
    strict(NOW);
    let h = numbered("gain-exact", &["g1", "G003", "g003"]);
    for args in [&["career", "gains"][..], &ADD] {
        let out = native_command(&h, args).output().unwrap();
        assert!(out.status.success(), "{out:?}");
    }
    let after = ledger(&h);
    let added: serde_json::Value =
        serde_json::from_str(after.lines().next_back().unwrap()).unwrap();
    assert_eq!(added["id"], "g004");
    let h = numbered("gain-triple", &["a", "a", "a", "b", "b"]);
    rust_stops(&h, &ADD, "in rows 1, 2 and 3,", "triple");
}
