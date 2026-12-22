//! rust-28g native handlers: parity with the Python CLI in synthetic homes
//! for "telemetry.users", "indie.dashboard", "career.gain.add",
//! "career.gain.judge" and "career.gains".
mod common;

use common::*;

const NOW: &str = "2026-12-01T10:00:00";
const ZONE: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\n");
/// The marker that keeps a data folder plaintext (`Store::encryption_enabled`).
const PLAIN: (&str, &str) = (".plaintext", "");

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

fn refused(home: &Home, args: &[&str], label: &str) {
    assert!(!assert_same(home, args, false, label), "{label}: served");
}

#[test]
fn telemetry_users_matches_python() {
    strict(NOW);
    let h = home("rust28g-users", &[ZONE, PLAIN]);
    std::env::set_var("CAREERBREW_TEST_POSTHOG_PERSONAL_KEY", "");
    same(&h, &["telemetry", "users"], "users no key");
    let plugin = prepare_setup(&Setup {
        id: "rust28g-users-plugin",
        cli: &[&["plugin", "add", "tests/fixtures/plugin-acme"]],
        files: &[ZONE, PLAIN],
    });
    same(
        &plugin,
        &["telemetry", "users"],
        "users no key with a plugin",
    );

    let profiled = home(
        "rust28g-users-profile",
        &[
            ZONE,
            PLAIN,
            ("profile.yaml", "sensitive: [public installs, read key]\n"),
        ],
    );
    let args = ["telemetry", "users"];
    same(&profiled, &args, "telemetry users with matching terms");
    let want = python(&profiled, &args)
        .env("CAREERBREW_NATIVE", "off")
        .output()
        .unwrap();
    let mut direct = std::process::Command::new(BIN);
    direct.args(args);
    base(&mut direct, &profiled);
    let native = direct.output().unwrap();
    assert_eq!(
        native.stderr, want.stderr,
        "telemetry stderr uses plain print"
    );
    same(
        &h,
        &["telemetry", "users", "--days", "7"],
        "users days no key",
    );
    same(
        &h,
        &["telemetry", "users", "--project", "12345"],
        "users project no key",
    );
    same(
        &h,
        &["telemetry", "users", "--project", "abc"],
        "users bad project",
    );
    refused(&h, &["telemetry", "users", "--days", "0"], "users days 0");
    refused(
        &h,
        &["telemetry", "users", "--days", "x"],
        "users days text",
    );
    std::env::set_var("CAREERBREW_TEST_POSTHOG_PERSONAL_KEY", "not-a-key");
    same(&h, &["telemetry", "users"], "users odd key");
    // A made-up value of the key shape, built at run time (no key literal).
    let shaped = ["phx", "fake"].join("_");
    std::env::set_var("CAREERBREW_TEST_POSTHOG_PERSONAL_KEY", shaped);
    // Recorded answers stand for PostHog, so no run here uses the network.
    let answers = tempfile::tempdir().unwrap();
    let recorded = answers
        .path()
        .join("eu.posthog.com/api_projects__current_query.json");
    std::fs::create_dir_all(recorded.parent().unwrap()).unwrap();
    let mut read = home("rust28g-users-read", &[ZONE, PLAIN]);
    read.env.push((
        "CAREERBREW_HTTP_FIXTURES".into(),
        answers.path().to_str().unwrap().into(),
    ));
    same(&read, &["telemetry", "users"], "users no recorded answer");
    for (body, label) in [
        (r#"{"results": [[42]]}"#, "users count"),
        (r#"{"results": []}"#, "users no count"),
        (r#"{"results": [["7"]]}"#, "users count as text"),
        (r#"{"results": [[1.5]]}"#, "users count with a fraction"),
        (r#"{"results": [[true]]}"#, "users count as a flag"),
        (r#"{"__status": 401}"#, "users key refused"),
        (r#"{"__status": 500}"#, "users server error"),
        ("not JSON", "users answer is not JSON"),
    ] {
        std::fs::write(&recorded, body).unwrap();
        same(&read, &["telemetry", "users"], label);
    }
    std::env::remove_var("CAREERBREW_TEST_POSTHOG_PERSONAL_KEY");
    // No variable: both sides ask the Keychain.
    same(&read, &["telemetry", "users"], "users Keychain");
}

#[test]
fn indie_dashboard_matches_python() {
    strict(NOW);
    let h = home("rust28g-indie", &[ZONE, PLAIN]);
    same(&h, &["indie", "dashboard"], "dashboard empty");
    same(
        &h,
        &["indie", "dashboard", "--refresh"],
        "dashboard refresh",
    );
    refused(&h, &["indie", "dashboard", "--json"], "dashboard json");
    let bets = home(
        "rust28g-indie-bets",
        &[ZONE, PLAIN, ("indie/bets.yaml", "bets: {}\n")],
    );
    refused(&bets, &["indie", "dashboard"], "dashboard with a bets file");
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
    ] {
        same(&h, args, "gains list");
    }
    refused(
        &h,
        &["career", "gains", "--since", "2026-11-31"],
        "gains bad since",
    );
    let empty = home("rust28g-gains-empty", &[ZONE, PLAIN]);
    same(&empty, &["career", "gains"], "gains empty");
    same(&empty, &["career", "gains", "--json"], "gains empty json");
}

#[test]
fn career_gain_judge_matches_python() {
    strict(NOW);
    let h = home("rust28g-judge", &[ZONE, PLAIN, GAINS]);
    same(&h, &["career", "gain", "judge"], "judge none pending");
    same(&h, &["career", "gain", "judge", "--json"], "judge json");
    same(&h, &["career", "gain", "judge", "g404"], "judge unknown id");
    refused(
        &h,
        &["career", "gain", "judge", "g001"],
        "judge a known gain",
    );
    let pending = home("rust28g-judge-pending", &[ZONE, PLAIN, PENDING]);
    // A pending gain calls the judge models: check only the refusal.
    assert_refused(&pending, &["career", "gain", "judge"], "judge pending");
}

#[test]
fn career_gain_add_errors_match_python() {
    strict(NOW);
    let h = home("rust28g-add", &[ZONE, PLAIN]);
    let add = |how: &'static str, evidence: &'static str| {
        [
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
    assert_refused(
        &h,
        &add("synthetic help", "https://github.com/example/tool/pull/1"),
        "add a real gain",
    );
}

#[test]
fn corporate_machine_refuses() {
    strict(NOW);
    let corporate = prepare_setup(&Setup {
        id: "rust28g-corporate",
        cli: &[&["machine", "set", "corporate"]],
        files: &[ZONE, PLAIN],
    });
    refused(&corporate, &["career", "gains"], "gains corporate");
    refused(&corporate, &["indie", "dashboard"], "dashboard corporate");
}

#[test]
fn career_gains_and_dashboard_with_terms() {
    strict(NOW);
    let h = home(
        "rust28g-terms",
        &[
            ZONE,
            PLAIN,
            GAINS,
            (
                "profile.yaml",
                "sensitive: [g001, gains, judged, evidence, project, '003']\n",
            ),
        ],
    );
    for args in [
        &["career", "gains"][..],
        &["career", "gains", "--json"],
        &["career", "gain", "judge"],
        &["career", "gain", "judge", "--json"],
        &[
            "career",
            "gain",
            "add",
            "--stage",
            "reply",
            "--tool",
            "careerbrew",
            "--how",
            "Synthetic note",
            "--evidence",
            "unknown",
            "--spend-usd",
            "10",
        ],
        &["indie", "dashboard"],
    ] {
        same(&h, args, "career commands with profile terms");
    }
}

#[test]
fn career_views_with_a_plugin() {
    strict(NOW);
    let h = prepare_setup(&Setup {
        id: "career-views-plugin",
        cli: &[&["plugin", "add", "tests/fixtures/plugin-acme"]],
        files: &[ZONE, PLAIN, GAINS],
    });
    for args in [
        &["career", "gains"][..],
        &["career", "gain", "judge"],
        &[
            "career",
            "gain",
            "add",
            "--stage",
            "reply",
            "--tool",
            "careerbrew",
            "--how",
            "   ",
            "--evidence",
            "event:x@y",
            "--spend-usd",
            "10",
        ],
        &["indie", "dashboard"],
    ] {
        same(&h, args, "career view with a plugin");
    }
}
