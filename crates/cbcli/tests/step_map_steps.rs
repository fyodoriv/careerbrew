//! Recorded scenarios for issue 259: verify, timeouts
//! and the blocked and failed rows of `day update`, `check`, `run`, `render`.
mod common;
#[path = "common/day_home.rs"]
mod day_home;
#[path = "common/oracle.rs"]
mod oracle;
mod port_home;
#[path = "common/seed.rs"]
pub mod seed;
#[path = "common/terminal.rs"]
mod terminal;
use oracle::{assert_same, prepare_setup};

use common::*;

const NOW: &str = "2026-10-28T09:00:00+00:00";
const PLAIN: (&str, &str) = (".plaintext", "");
const ZONE_ONLY: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\n");

fn home(id: &'static str, files: &'static [(&'static str, &'static str)]) -> Home {
    strict(NOW);
    prepare_setup(&Setup {
        id,
        cli: &[],
        files,
    })
}

/// Compares one command and keeps its result as the next command's start.
fn step(h: &Home, args: &[&str]) {
    assert_same(h, args, true, &args.join(" "));
    seed::snapshot(h);
}

fn update(h: &Home, name: &str, status: &str, more: &[&str]) {
    let mut args = vec!["day", "update", name, "--status", status];
    args.extend_from_slice(more);
    step(h, &args);
}

#[test]
fn verify_proves_done() {
    let h = home(
        "map-verify",
        &[
            PLAIN,
            (
                "settings.yaml",
                "timezone: Etc/UTC\nwork_steps:\n- step: /bad\n  verify: \"/bin/sh -c 'echo zq-canary; echo zq-canary >&2; exit 3'\"\n- step: /good\n  verify: /usr/bin/true\n- step: /gone\n  verify: /no/such/verify-tool\n- step: /noshell\n  verify: /bin/echo ok; /usr/bin/false\n- /word\n",
            ),
        ],
    );
    update(&h, "/bad", "done", &["--summary", "stored rows"]);
    update(&h, "/good", "done", &[]);
    update(&h, "/gone", "done", &[]);
    update(&h, "/noshell", "done", &[]);
    update(&h, "/word", "done", &[]);
    update(&h, "/good", "done", &["--error-class", "env"]);
    let marker = h.home.join("no-shell");
    let (passed, detail) = careerbrew_workexec::gate::run_verify(&format!(
        "/bin/echo ok; /usr/bin/touch {}",
        marker.display()
    ));
    assert!(passed, "{detail}");
    assert!(!marker.exists());
}

#[test]
fn blocked_and_failed_rows_need_their_reason_and_show_on_the_page() {
    const STEPS: &str = "timezone: Etc/UTC\nwork_steps: [/standup, /deploy]\n";
    let h = home("map-reasons", &[PLAIN, ("settings.yaml", STEPS)]);
    let ask: &[&str] = &["--needs-you", "approve the zq-canary draft"];
    update(&h, "/standup", "blocked", &[]);
    update(&h, "/standup", "blocked", ask);
    update(&h, "/deploy", "failed", &[]);
    update(&h, "/deploy", "failed", &["--error-class", "network"]);
    step(&h, &["day", "render"]);
    step(&h, &["report", "latest", "--json"]);
    update(&h, "/deploy", "failed", &["--error-class", "cosmic"]);
    update(&h, "/deploy", "done", &[]);
}

/// Python refuses these; native leaves them to the ledger's `refuse` row.
#[test]
fn a_bad_verify_or_timeout_is_named() {
    use serde_json::json;
    for (field, value, said) in [
        ("verify", json!(""), "`verify` must be a command"),
        ("verify", json!("true\nrm -rf x"), "one line"),
        ("verify", json!(3), "`verify` must be a command"),
        ("verify", json!("sh -c 'exit 1"), "unclosed quote"),
        ("timeout", json!(0), "`timeout` is whole minutes"),
        ("timeout", json!("30m"), "`timeout` is whole minutes"),
        ("timeout", json!(true), "`timeout` is whole minutes"),
    ] {
        let steps = json!([{"step": "/a", field: value}]);
        let error = careerbrew_setup::plugins::work_step_error(Some(&steps), "plugin:t");
        assert!(
            error.as_deref().is_some_and(|e| e.contains(said)),
            "{error:?}"
        );
        // The day commands read a step with `entry`.
        let error = careerbrew_workday::steps::entry(&steps[0], "plugin:t").unwrap_err();
        assert!(error.message.contains(said), "{error:?}");
    }
    let long = json!([{"step": "/f", "longRunning": true, "timeout": 5}]);
    let error = careerbrew_setup::plugins::work_step_error(Some(&long), "plugin:t");
    assert!(
        error.as_deref().is_some_and(|e| e.contains("long-running")),
        "{error:?}"
    );
    let error = careerbrew_workday::steps::entry(&long[0], "plugin:t").unwrap_err();
    assert!(error.message.contains("long-running"), "{error:?}");
}

/// A check acts on the start time it read, so a step that restarted since then
/// is left alone.
#[test]
fn a_check_leaves_a_step_that_restarted_since_it_read_the_rows() {
    const STEPS: &str = "timezone: Etc/UTC\nwork_steps:\n- {step: /slow, timeout: 5}\n";
    let h = home("map-restart", &[PLAIN, ("settings.yaml", STEPS)]);
    restore(&h);
    let run = |args: &[&str]| observe_current(&h, args, &Side::Native);
    let start = ["day", "update", "/slow", "--status", "running"];
    assert_eq!(run(&start).code, Some(0));
    strict("2026-10-28T09:03:00+00:00");
    assert_eq!(
        run(&["day", "update", "/slow", "--status", "done"]).code,
        Some(0)
    );
    assert_eq!(run(&start).code, Some(0));
    for (key, value) in [
        ("HOME", h.home.as_os_str()),
        ("CAREERBREW_HOME", h.data.as_os_str()),
        ("CAREERBREW_KEY_FILE", std::ffi::OsStr::new(&h.key)),
    ] {
        std::env::set_var(key, value);
    }
    let day = chrono::NaiveDate::from_ymd_opt(2026, 10, 28).unwrap();
    let names = ["/slow".to_owned()];
    let check = |started| {
        careerbrew_workday::status::timed_out(&h.data, "/slow", &names, started, day).unwrap()
    };
    assert_eq!(check("2026-10-28T09:00:00+00:00"), None);
    use careerbrew_workday::status;
    let saved = || status::stored(&h.data, day).unwrap()["/slow"].clone();
    let before = saved();
    assert_eq!(before["status"], "running");
    for (state, class, reason) in [
        ("failed", "cosmic", "unknown error class"),
        ("done", "env", "only with --status failed"),
    ] {
        let change = status::Update {
            status: Some(state.into()),
            error_class: Some(class.into()),
            ..Default::default()
        };
        let error = status::update(&h.data, "/slow", &names, &change, day).unwrap_err();
        assert!(error.message.contains(reason), "{error:?}");
        assert_eq!(saved(), before);
    }
    let row = check("2026-10-28T09:03:00+00:00").expect("the row of this start");
    assert_eq!(row["retry"], true);
}

#[test]
fn a_timed_out_step_is_retried_once_then_failed() {
    const STEPS: &str = "timezone: Etc/UTC\nwork_steps:\n- {step: /slow, timeout: 5}\n- {step: /quick, timeout: 60}\n- /old\n";
    // A running row without a start time is overdue at once.
    const ROWS: &str =
        r#"{"day":"2026-10-28","rows":[{"step":"/old","status":"running","started":""}]}"#;
    let files = &[
        PLAIN,
        ("settings.yaml", STEPS),
        ("day/work-2026-10-28.json", ROWS),
    ];
    let h = home("map-timeout", files);
    update(&h, "/slow", "running", &[]);
    update(&h, "/quick", "running", &[]);
    strict("2026-10-28T09:06:00+00:00");
    step(&h, &["day", "check"]);
    update(&h, "/slow", "running", &[]);
    strict("2026-10-28T09:12:00+00:00");
    step(&h, &["day", "check", "--json"]);
    // A rerun after `done` is attempt one again.
    update(&h, "/quick", "done", &[]);
    update(&h, "/quick", "running", &[]);
}

#[test]
fn the_default_timeout_and_long_running_steps_show_in_day_run() {
    const STEPS: &str = "timezone: Etc/UTC\nwork_step_timeout: 10\nwork_steps:\n- /plain\n- {step: /feed, long_running: true, uses: [browser:feed]}\n- {step: /hidden, verify: check-internal-host}\n";
    let mut h = home("map-default-timeout", &[PLAIN, ("settings.yaml", STEPS)]);
    day_home::day_tools(&mut h);
    update(&h, "/plain", "running", &[]);
    update(&h, "/feed", "running", &[]);
    for at in ["09:09", "09:11", "17:00"] {
        strict(&format!("2026-10-28T{at}:00+00:00"));
        step(&h, &["day", "run", "--json"]);
    }
    step(&h, &["day", "check", "--json"]);
}

#[test]
fn a_plugin_verify_runs_only_after_allow_exec() {
    for (id, lock, allowed) in [
        (
            "map-plugin-denied",
            r#"{"plugins":{"gate":{"name":"gate","version":"1","origin":"plugin:gate"}}}"#,
            false,
        ),
        (
            "map-plugin-allowed",
            r#"{"plugins":{"gate":{"name":"gate","version":"1","origin":"plugin:gate","exec_allowed":true}}}"#,
            true,
        ),
    ] {
        let h = home(id, &[PLAIN, ZONE_ONLY]);
        let marker = h._dir.path().join("verify-ran");
        let snap = h._dir.path().join("snap/data");
        std::fs::create_dir_all(snap.join("plugins/gate")).unwrap();
        std::fs::write(snap.join("plugins.lock.json"), lock).unwrap();
        std::fs::write(
            snap.join("plugins/gate/careerbrew-plugin.yaml"),
            format!(
                "name: gate\nversion: '1'\nwork_steps:\n- step: /feed-check\n  verify: /usr/bin/touch {}\n",
                marker.display()
            ),
        )
        .unwrap();
        // A refused update must not start the verify program.
        update(&h, "/feed-check", "done", &["--error-class", "env"]);
        assert!(!marker.exists(), "{id}");
        update(&h, "/feed-check", "done", &[]);
        assert_eq!(marker.exists(), allowed, "{id}");
    }
}

#[test]
fn an_agent_sees_the_plugin_verify_flag_without_its_command() {
    let home = port_home::Home::new(&[ZONE_ONLY]);
    home.ok(NOW, &["init"]);
    let source = home.base.join("plug");
    std::fs::create_dir(&source).unwrap();
    std::fs::write(
        source.join("careerbrew-plugin.yaml"),
        "name: gate-co\nversion: 1.0.0\nwork_steps:\n- step: /feed-check\n  scope: feed\n  verify: check-internal-host\n",
    )
    .unwrap();
    home.ok(
        NOW,
        &["plugin", "add", source.to_str().unwrap(), "--allow-exec"],
    );

    let (code, out, err) = home.run(NOW, &["day", "run", "--json"]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(!out.contains("check-internal-host") && !err.contains("check-internal-host"));
    let plan: serde_json::Value = serde_json::from_str(&out).unwrap();
    let matching: Vec<_> = plan["steps"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|step| step["step"] == "/feed-check")
        .collect();
    assert_eq!(matching.len(), 1);
    assert_eq!(matching[0]["from"], "plugin:gate-co");
    assert_eq!(matching[0]["verify"], true);
}

#[test]
fn agents_get_the_unverified_id_without_the_claim() {
    let h = home("unverified-claim", &[PLAIN, ZONE_ONLY]);
    strict_here("2026-10-21T17:00:00+00:00");
    let run = |args: &[&str]| {
        let result = observe_current(&h, args, &Side::Native);
        assert_eq!(result.code, Some(0), "{result:?}");
        result.stdout
    };
    let claim = "Synthetic claim about the deploy";
    run(&[
        "day",
        "handoff",
        "add",
        "unverified",
        claim,
        "--link",
        "https://example.com/x",
    ]);
    let saved: serde_json::Value =
        serde_json::from_slice(&std::fs::read(h.data.join("day/handoff-2026-10-21.json")).unwrap())
            .unwrap();
    let id = saved["items"][0]["id"].as_str().unwrap();
    assert!(!id.is_empty());
    strict_here("2026-10-22T09:00:00+00:00");
    let raw = run(&["day", "handoff", "show", "--json"]);
    let data: serde_json::Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(data["verify_live_before_acting"], true);
    let item = &data["items"][0];
    assert_eq!(item["id"], id);
    assert_eq!(item["section"], "unverified");
    assert!(item.get("text").is_none());
    for shown in [raw, run(&["day", "handoff", "show"])] {
        assert!(!shown.contains("Synthetic claim"), "{shown}");
    }
}

fn handoff_add(h: &Home, section: &str, text: &str) {
    step(h, &["day", "handoff", "add", section, text]);
}

/// handoff: items are kept per day, a repeat is kept once, and the
/// next morning reads the latest earlier day; a pipe shows ids only.
#[test]
fn the_next_morning_reads_the_handoff() {
    let h = home("map-handoff", &[PLAIN, ZONE_ONLY]);
    strict("2026-10-21T17:00:00+00:00");
    let doc = [
        "day",
        "handoff",
        "add",
        "promises",
        "Send the synthetic doc",
    ];
    step(
        &h,
        &[&doc[..], &["--link", "https://example.com/d"]].concat(),
    );
    handoff_add(&h, "gotchas", "Synthetic gotcha");
    handoff_add(&h, "gotchas", "Synthetic  gotcha");
    let file = h.data.join("day/handoff-2026-10-21.json");
    let saved: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
    let items = saved["items"].as_array().unwrap();
    assert_eq!(items.len(), 2, "a repeat is kept once: {saved}");
    let gotcha = items[1]["id"].as_str().unwrap().to_owned();
    step(&h, &["day", "handoff", "done", &gotcha]);
    step(&h, &["day", "handoff", "done", &gotcha]);
    let long = "x".repeat(201);
    handoff_add(&h, "nope", "x");
    handoff_add(&h, "waiting", "   ");
    handoff_add(&h, "waiting", &long);
    strict("2026-10-22T09:00:00+00:00");
    handoff_add(&h, "lessons", "a later item for tomorrow");
    step(&h, &["day", "handoff", "show"]);
    step(&h, &["day", "handoff", "show", "--json"]);
    terminal::assert_same_tty(&h, &["day", "handoff", "show"], "the owner reads the text");
}
