//! Native work.label contract (US-3163).
mod common;
#[path = "common/model.rs"]
mod model;
use careerbrew_voice::http::Fixture;
use common::{native_command, Home, Setup};
use serde_json::{json, Value};
use std::io::Write;
use std::process::Stdio;

fn setup() -> Home {
    common::strict("2026-12-30T12:00:00");
    common::prepare_setup(&Setup {
        id: "work-label",
        cli: &[],
        files: &[
            ("settings.yaml", "project_priority: [sample]\n"),
            (
                "work/ranking.yaml",
                "projects:\n  sample: {kind: goal, goal: PRIVATE_CANARY}\n",
            ),
        ],
    })
}

fn run(h: &Home, args: &[&str], input: Value) -> String {
    let mut child = native_command(h, args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.to_string().as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "{out:?}");
    String::from_utf8(out.stdout).unwrap()
}

fn batch(title: &str) -> Value {
    json!([{"project":"sample","tasks":[{"number":7,"title":title,"body":"public details","public":true,"labels":["SECRET_LABEL"],"goal_link":"stale"}]}])
}

fn rank(h: &Home) -> Value {
    serde_json::from_str(&run(h, &["work", "rank", "--json"], batch("changed"))).unwrap()
}

fn reply(answer: &str) -> (u16, Vec<u8>) {
    (
        200,
        serde_json::to_vec(&json!({"choices":[{"message":{"content":answer}}]})).unwrap(),
    )
}

const SCREEN: &[&str] = &["work", "label", "--screen"];

#[test]
fn fallback_messages_are_distinct_and_do_not_repeat() {
    let mut h = setup();
    let server = Fixture::start(vec![reply("true"); 4]).unwrap();
    model::model_repo(&mut h, server.port, false);
    let input = json!([{"project":"sample","tasks":[{"number":7,"public":true},{"number":8},{"number":9}]}]);
    let notice = run(&h, SCREEN, input);
    assert_eq!(notice.lines().count(), 2, "{notice}");
    assert!(notice.contains("not public") && notice.contains("No stronger model"));
    hosted(&h, &server);
    let config = h._dir.path().join("repo/config/models.yaml");
    writeln!(
        std::fs::OpenOptions::new()
            .append(true)
            .open(config)
            .unwrap(),
        "    api_key_env: SYNTHETIC_UNSET_KEY"
    )
    .unwrap();
    let notice = run(&h, SCREEN, batch("public"));
    assert!(notice.contains("Missing hosted token"), "{notice}");
    assert_eq!(server.seen().len(), 4);
}

const CORRECT: &[&str] = &[
    "work",
    "label",
    "--project",
    "sample",
    "--number",
    "7",
    "--kind",
    "goal",
    "--worker",
    "strong",
];

#[test]
fn skips_failed_batch_and_bad_number_but_saves_good_task() {
    let mut h = setup();
    let server = Fixture::start(vec![reply("false")]).unwrap();
    model::model_repo(&mut h, server.port, false);
    let notice = run(
        &h,
        SCREEN,
        json!([{"project":"sample","error":true},{"project":"sample","tasks":[{},{"number":7}]}]),
    );
    assert!(
        notice.contains("batch 1") && notice.contains("batch 2 task 1"),
        "{notice}"
    );
    assert_eq!(rank(&h)["tasks"][0]["worker"], "cheap");
}

#[test]
fn damaged_labels_do_not_hide_urgent_tasks_or_valid_rows() {
    let h = setup();
    let file = h.data.join("work/labels.yaml");
    let input = json!([{"project":"sample","tasks":[{"number":7},{"number":8,"urgent":true}]}]);
    let partial = "sample:\n  '7': {kind: goal, goal_link: PRIVATE_CANARY, worker: strong, owner: true}\n  '8': broken\n";
    for yaml in ["sample: [", partial] {
        std::fs::write(&file, yaml).unwrap();
        let result: Value =
            serde_json::from_str(&run(&h, &["work", "rank", "--json"], input.clone())).unwrap();
        assert_eq!(result["tasks"][0]["number"], 8, "{result}");
        let warning = result["warnings"].to_string();
        assert!(warning.contains("work/labels.yaml") && warning.contains("data show"));
        if yaml.contains("strong") {
            assert_eq!(result["tasks"][1]["worker"], "strong");
        }
        assert!(!native_command(&h, CORRECT)
            .output()
            .unwrap()
            .status
            .success());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), yaml);
    }
}

#[test]
fn unreadable_priority_preserves_unlabelled_and_labelled_tasks_in_order() {
    let h = setup();
    assert!(native_command(&h, CORRECT)
        .output()
        .unwrap()
        .status
        .success());
    std::fs::write(h.data.join("settings.yaml"), "project_priority: [").unwrap();
    let result: Value = serde_json::from_str(&run(
        &h,
        &["work", "rank", "--json"],
        json!([{"project":"sample","tasks":[{"number":7},{"number":8,"urgent":true}]}]),
    ))
    .unwrap();
    assert_eq!(result["tasks"][0]["number"], 7);
    assert!(result["tasks"][0]["worker"].is_null());
    assert_eq!(result["tasks"][1]["number"], 8);
    let out = native_command(&h, CORRECT).output().unwrap();
    let msg = String::from_utf8(out.stderr).unwrap();
    assert!(
        msg.contains("No labels saved") && !msg.contains("caller order"),
        "{msg}"
    );
}

#[test]
fn damaged_stronger_reply_is_retried_on_identical_input() {
    let mut h = setup();
    let server = Fixture::start(vec![
        reply("true"),
        reply("{}"),
        reply("true"),
        reply(r#"{"kind":"goal","worker":"cheap"}"#),
    ])
    .unwrap();
    model::model_repo(&mut h, server.port, false);
    hosted(&h, &server);
    assert!(run(&h, SCREEN, batch("same")).contains("stronger"));
    assert_eq!(rank(&h)["tasks"][0]["kind"], "upkeep");
    run(&h, SCREEN, batch("same"));
    assert_eq!(server.seen().len(), 4);
    assert_eq!(preview(&h, &batch("same"))["tasks"][0]["kind"], "goal");
}

#[test]
fn owner_can_correct_while_screen_request_is_in_flight() {
    let mut h = setup();
    let correction = std::sync::Mutex::new(native_command(&h, CORRECT));
    // Fixture::respond retains no requests. Signal completion before replying.
    let (completed, corrections) = std::sync::mpsc::channel();
    let server = Fixture::respond(move |_| {
        assert!(correction
            .lock()
            .unwrap()
            .output()
            .unwrap()
            .status
            .success());
        completed.send(()).unwrap();
        reply("false").into()
    })
    .unwrap();
    model::model_repo(&mut h, server.port, false);
    assert!(!run(&h, SCREEN, batch("same")).contains("upkeep"));
    assert_eq!(corrections.try_iter().count(), 1);
    assert_eq!(rank(&h)["tasks"][0]["worker"], "strong");
}

#[test]
fn corporate_machine_never_uses_hosted_route() {
    let mut h = setup();
    std::fs::write(h.data.join("machine.yaml"), "role: corporate\n").unwrap();
    let server = Fixture::start(vec![reply("true")]).unwrap();
    model::model_repo(&mut h, server.port, false);
    let remote = Fixture::start(vec![reply("{}")]).unwrap();
    hosted(&h, &remote);
    common::with_env(
        &mut h,
        common::MODEL_SERVERS,
        &format!("127.0.0.1:{},127.0.0.1:{}", server.port, remote.port),
    );
    assert!(run(&h, SCREEN, batch("public")).contains("corporate"));
    assert!(remote.seen().is_empty());
    assert_eq!(server.seen().len(), 1);
    assert_eq!(
        server.seen()[0].body.as_ref().unwrap()["model"],
        "synthetic:1b"
    );
}

#[test]
fn web_corrections_require_confirmation() {
    let name = "work.label";
    let body = json!({"values":{
        "project":"sample", "number":7, "kind":"upkeep", "worker":"cheap"
    }});
    let (status, message) =
        careerbrew_web::actions_run::post(&format!("/api/actions/{name}"), &body)
            .expect("the native web action handles corrections")
            .expect_err("an unconfirmed correction must not write a label");
    assert_eq!(status, 400);
    assert!(message.contains("confirm to run it"));
}

fn hosted(h: &Home, server: &Fixture) {
    let config = h._dir.path().join("repo/config/models.yaml");
    writeln!(std::fs::OpenOptions::new().append(true).open(config).unwrap(),
        "  - name: free-hosted\n    provider: cloudflare-workers-ai\n    base_url: {}\n    model: synthetic-strong\n    private_data: false",server.url()).unwrap();
}

#[test]
fn only_public_text_reaches_the_second_route_once() {
    let mut h = setup();
    std::fs::write(h.data.join("work/ranking.yaml"), "projects:\n  sample: {kind: goal, goal: PRIVATE_CANARY}\n  spare: {kind: upkeep, goal: ''}\n").unwrap();
    let server = Fixture::start(vec![
        reply("true"),
        reply(r#"{"kind":"goal","worker":"cheap"}"#),
        reply("false"),
        reply("true"),
        reply("true"),
    ])
    .unwrap();
    model::model_repo(&mut h, server.port, false);
    hosted(&h, &server);
    for _ in 0..2 {
        run(&h, SCREEN, batch("public title"));
    }
    let calls = server.seen();
    assert_eq!(calls.len(), 2);
    assert!(calls[0]
        .body
        .as_ref()
        .unwrap()
        .to_string()
        .contains("PRIVATE_CANARY"));
    let hosted = calls[1].body.as_ref().unwrap();
    assert_eq!(hosted["model"], "synthetic-strong");
    let message = &hosted["messages"][1]["content"];
    assert_eq!(
        serde_json::from_str::<Value>(message.as_str().unwrap()).unwrap(),
        json!({"title":"public title","body":"public details"})
    );
    for secret in ["PRIVATE_CANARY", "SECRET_LABEL", "stale", "sample"] {
        assert!(!hosted.to_string().contains(secret));
    }
    let result = preview(&h, &batch("public title"));
    assert_eq!(result["tasks"][0]["kind"], "goal");
    assert_eq!(result["tasks"][0]["worker"], "cheap");
    run(&h, SCREEN, batch("new title"));
    assert_eq!(server.seen().len(), 3);
    let mut private = batch("private");
    private[0]["tasks"][0]["public"] = json!(false);
    assert!(run(&h, SCREEN, private).contains("not public"));
    let blocked = run(&h, SCREEN, batch("PRIVATE_CANARY"));
    assert!(blocked.contains("private term") && !blocked.contains("PRIVATE_CANARY"));
    assert_eq!(server.seen().len(), 5);
    for call in &server.seen()[2..] {
        assert_eq!(call.body.as_ref().unwrap()["model"], "synthetic:1b");
    }
    assert_eq!(rank(&h)["tasks"][0]["kind"], "upkeep");
}

#[test]
fn damaged_screen_and_owner_override() {
    let mut h = setup();
    let server = Fixture::start(vec![reply("true some junk")]).unwrap();
    model::model_repo(&mut h, server.port, false);
    let notice = run(&h, SCREEN, batch("first"));
    assert!(notice.contains("upkeep") && notice.lines().count() == 1);
    assert_eq!(rank(&h)["tasks"][0]["kind"], "upkeep");
    let output = native_command(&h, CORRECT).output().unwrap();
    assert!(output.status.success(), "{output:?}");
    run(&h, SCREEN, batch("changed"));
    assert_eq!(server.seen().len(), 1);
    let result = rank(&h);
    assert_eq!(result["tasks"][0]["kind"], "goal");
    assert_eq!(result["tasks"][0]["worker"], "strong");
    std::fs::write(h.data.join("settings.yaml"), "project_priority: [other]\n").unwrap();
    assert_eq!(rank(&h)["tasks"], json!([]));
}

#[test]
fn missing_model_and_missing_link_are_upkeep() {
    let h = setup();
    let mut input = batch("unlinked");
    input[0]["tasks"][0]
        .as_object_mut()
        .unwrap()
        .remove("goal_link");
    let result: Value = serde_json::from_str(&run(&h, &["work", "rank"], input.clone())).unwrap();
    assert_eq!(result["tasks"][0]["kind"], "upkeep");
    assert!(run(&h, SCREEN, input).contains("upkeep"));
    assert_eq!(rank(&h)["tasks"][0]["kind"], "upkeep");
}

#[test]
fn agent_text_budgets() {
    assert!(include_bytes!("../../../commands/work.md").len() <= 7000);
    assert!(include_bytes!("../../../docs/agent-hosts.md").len() <= 7000);
}

#[test]
fn new_work_precedes_retries_even_across_batches() {
    let mut h = setup();
    let server = Fixture::start(vec![
        reply("{}"),
        reply("false"),
        reply("false"),
        reply("false"),
    ])
    .unwrap();
    model::model_repo(&mut h, server.port, false);
    run(&h, SCREEN, batch("retry"));
    let mut input = batch("retry");
    input[0]["tasks"]
        .as_array_mut()
        .unwrap()
        .push(json!({"number":8,"title":"first new"}));
    input
        .as_array_mut()
        .unwrap()
        .push(json!({"project":"sample","tasks":[{"number":9,"title":"last new"}]}));
    run(&h, SCREEN, input);
    let calls = server.seen();
    assert_eq!(calls.len(), 4);
    for (call, title) in calls[1..].iter().zip(["first new", "last new", "retry"]) {
        assert!(call.body.as_ref().unwrap()["messages"][1]["content"]
            .as_str()
            .unwrap()
            .contains(title));
    }
}

#[test]
fn next_batch_can_see_the_previous_save() {
    let mut h = setup();
    let file = h.data.join("work/labels.yaml");
    let (send, seen) = std::sync::mpsc::channel();
    let server = Fixture::respond(move |_| {
        send.send(file.exists()).unwrap();
        reply("false").into()
    })
    .unwrap();
    model::model_repo(&mut h, server.port, false);
    run(
        &h,
        SCREEN,
        json!([{"project":"sample","tasks":[{"number":7}]},{"project":"sample","tasks":[{"number":8}]}]),
    );
    assert_eq!(seen.try_iter().collect::<Vec<_>>(), [false, true]);
}

#[test]
fn fallback_cannot_replace_a_concurrent_model_answer() {
    let mut h = setup();
    let file = h.data.join("work/labels.yaml");
    let server=Fixture::respond(move |_| {
        std::fs::write(&file,"sample:\n  '7': {kind: goal, worker: strong, goal_link: PRIVATE_CANARY, digest: synthetic}\n").unwrap();
        reply("{}").into()
    }).unwrap();
    model::model_repo(&mut h, server.port, false);
    assert!(run(&h, SCREEN, batch("same")).contains("Invalid local"));
    assert_eq!(rank(&h)["tasks"][0]["worker"], "strong");
}

#[test]
fn distinguishes_disabled_models_from_no_allowed_route() {
    let mut h = setup();
    let server = Fixture::start(vec![reply("false")]).unwrap();
    model::model_repo(&mut h, server.port, false);
    let path = h._dir.path().join("repo/config/models.yaml");
    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::write(
        path,
        text.replace("private_data: true", "private_data: false"),
    )
    .unwrap();
    let notice = run(&h, SCREEN, batch("PRIVATE_CANARY"));
    assert!(
        notice.contains("No eligible local route")
            && !notice.contains("Start Ollama")
            && !notice.contains("PRIVATE_CANARY"),
        "{notice}"
    );
    common::with_env(&mut h, "CAREERBREW_LLM", "off");
    assert!(run(&h, SCREEN, batch("same")).contains("CAREERBREW_LLM=off"));
    assert!(server.seen().is_empty());
}

#[test]
fn screen_reserves_two_minutes_for_tool_completion() {
    use careerbrew_cli::steps::work_label::screen_deadline;
    use std::time::{Duration, Instant};
    let start = Instant::now();
    let deadline = screen_deadline(start);
    assert_eq!(deadline.duration_since(start), Duration::from_secs(480));
    assert!(deadline
        .saturating_duration_since(start + Duration::from_secs(481))
        .is_zero());
}

#[test]
fn private_screen_matches_start_without_copying_the_goal_into_the_snapshot() {
    let mut h = setup();
    let server = Fixture::start(vec![reply("true"); 2]).unwrap();
    model::model_repo(&mut h, server.port, false);
    let input = json!([{"project":"sample","tasks":[
        {"number":7,"title":"first","body":"details"},
        {"number":8,"title":"second","body":"details"}
    ]}]);
    let notice = run(&h, SCREEN, input.clone());
    assert_eq!(server.seen().len(), 2);
    assert!(!notice.contains("PRIVATE_CANARY"));
    let check = |args: &[&str], tasks: &Value| -> Value {
        let output = run(&h, args, tasks.clone());
        assert!(!output.contains("PRIVATE_CANARY"));
        serde_json::from_str(&output).unwrap()
    };
    let preview = ["work", "rank", "--json"];
    let mut edited = input.clone();
    edited[0]["tasks"][0]["title"] = json!("unrelated");
    let changed = check(&preview, &edited);
    let first = changed["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|task| task["number"] == 7)
        .unwrap();
    assert_eq!(first["kind"], "upkeep");
    let mut visible = input.clone();
    visible[0]["tasks"][0]["public"] = json!(true);
    let public = check(&preview, &visible);
    assert!(public["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .any(|t| t["number"] == 7 && t["kind"] == "upkeep"));
    let config = h.data.join("work/ranking.yaml");
    let saved = std::fs::read(&config).unwrap();
    std::fs::write(
        &config,
        "projects:\n  sample: {kind: goal, goal: changed}\n",
    )
    .unwrap();
    assert_eq!(check(&preview, &input)["tasks"][0]["kind"], "upkeep");
    std::fs::write(config, saved).unwrap();
    for key in ["sample#7", "sample#8"] {
        let held = check(&["work", "rank", "--json", "--reserve", key], &input);
        assert_eq!(held["kind"], "goal");
        let handle = held["handle"].as_str().unwrap();
        assert_eq!(
            check(
                &[
                    "work",
                    "rank",
                    "--json",
                    "--started",
                    key,
                    "--handle",
                    handle
                ],
                &input
            )["recorded"],
            true
        );
    }
}

fn preview(h: &Home, input: &Value) -> Value {
    serde_json::from_str(&run(h, &["work", "rank", "--json"], input.clone())).unwrap()
}

fn deadline_fixture(h: &mut Home, server: &Fixture) {
    model::model_repo(h, server.port, false);
    let config = h._dir.path().join("repo/config/models.yaml");
    writeln!(
        std::fs::OpenOptions::new().append(true).open(config).unwrap(),
        "  - name: work-strong\n    provider: ollama\n    base_url: {}\n    model: synthetic-strong\n    private_data: true",
        server.url()
    ).unwrap();
    common::with_env(h, "CAREERBREW_TEST_OWNER", "1");
    common::with_env(h, "CAREERBREW_TEST_SCREEN_DEADLINE", "short");
}

#[test]
fn a_stronger_deadline_preserves_the_local_match_and_allows_retry() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let mut h = setup();
    let requests = std::sync::Arc::new(AtomicUsize::new(0));
    let count = requests.clone();
    let server = Fixture::respond(move |request| {
        let attempt = count.fetch_add(1, Ordering::SeqCst);
        if request.body.as_ref().unwrap()["model"] == "synthetic-strong" {
            if attempt == 1 {
                std::thread::sleep(std::time::Duration::from_secs(3));
            }
            reply(r#"{"kind":"goal","worker":"strong"}"#).into()
        } else {
            reply("true").into()
        }
    })
    .unwrap();
    deadline_fixture(&mut h, &server);
    let input = json!([{"project":"sample","tasks":[
        {"number":7,"title":"sample task","body":"details"}
    ]}]);
    let notice = run(&h, SCREEN, input.clone());
    assert_eq!(requests.load(Ordering::SeqCst), 2);
    assert!(
        notice.contains("Screen time limit reached. 1 tasks left"),
        "{notice}"
    );
    let held: Value = serde_json::from_str(&run(
        &h,
        &["work", "rank", "--json", "--reserve", "sample#7"],
        input.clone(),
    ))
    .unwrap();
    assert_eq!(held["kind"], "goal");
    run(
        &h,
        &[
            "work",
            "rank",
            "--release",
            "sample#7",
            "--handle",
            held["handle"].as_str().unwrap(),
        ],
        input.clone(),
    );
    run(&h, SCREEN, input.clone());
    assert_eq!(requests.load(Ordering::SeqCst), 4);
    assert_eq!(preview(&h, &input)["tasks"][0]["worker"], "strong");
}

#[test]
fn an_edited_issue_cannot_reserve_with_its_old_model_label() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let mut h = setup();
    let stall = std::sync::Arc::new(AtomicBool::new(false));
    let delay = stall.clone();
    let server = Fixture::respond(move |request| {
        if delay.swap(false, Ordering::SeqCst) {
            std::thread::sleep(std::time::Duration::from_secs(3));
        }
        if request.body.as_ref().unwrap()["model"] == "synthetic-strong" {
            reply(r#"{"kind":"goal","worker":"strong"}"#).into()
        } else {
            reply("true").into()
        }
    })
    .unwrap();
    deadline_fixture(&mut h, &server);
    let mut input = json!([{"project":"sample","tasks":[
        {"number":7,"title":"edited model task","body":"original details"},
        {"number":8,"title":"unchanged model task","body":"original details"},
        {"number":9,"title":"owner task","body":"original details"}
    ]}]);
    run(&h, SCREEN, input.clone());
    run(
        &h,
        &[
            "work",
            "label",
            "--project",
            "sample",
            "--number",
            "9",
            "--kind",
            "goal",
            "--worker",
            "cheap",
        ],
        input.clone(),
    );
    input[0]["tasks"][0]["body"] = json!("updated details");
    input[0]["tasks"][2]["body"] = json!("updated details");
    stall.store(true, Ordering::SeqCst);
    let notice = run(&h, SCREEN, input.clone());
    assert!(
        notice.contains("Screen time limit reached. 1 tasks left"),
        "{notice}"
    );
    for (key, kind) in [
        ("sample#8", "goal"),
        ("sample#9", "goal"),
        ("sample#7", "upkeep"),
    ] {
        let held: Value = serde_json::from_str(&run(
            &h,
            &["work", "rank", "--json", "--reserve", key],
            input.clone(),
        ))
        .unwrap();
        assert_eq!(held["kind"], kind, "{key}");
    }
}

#[test]
fn a_failed_retry_keeps_the_saved_match_for_identical_input() {
    let mut h = setup();
    let mut replies = vec![reply("true"), reply("{}")];
    replies.extend(vec![(500, Vec::new()); 4]);
    let server = Fixture::start(replies).unwrap();
    model::model_repo(&mut h, server.port, false);
    run(&h, SCREEN, batch("same"));
    assert_eq!(preview(&h, &batch("same"))["tasks"][0]["kind"], "goal");
    for failure in ["Invalid local", "Local model unavailable"] {
        let notice = run(&h, SCREEN, batch("same"));
        assert!(notice.contains(failure), "{notice}");
        let result = preview(&h, &batch("same"));
        assert_eq!(result["tasks"][0]["kind"], "goal", "{failure}: {result}");
    }
}

#[test]
fn a_saved_match_gives_no_goal_link_warning() {
    let mut h = setup();
    let server = Fixture::start(vec![reply("true")]).unwrap();
    model::model_repo(&mut h, server.port, false);
    run(&h, SCREEN, batch("same"));
    let matched = preview(&h, &batch("same"));
    assert_eq!(matched["tasks"][0]["kind"], "goal", "{matched}");
    assert!(
        !matched["warnings"].to_string().contains("goal link"),
        "{matched}"
    );
    let unmatched = preview(&h, &batch("other"));
    assert!(
        unmatched["warnings"].to_string().contains("goal link"),
        "{unmatched}"
    );
}

#[test]
fn a_negative_answer_removes_the_saved_match() {
    let mut h = setup();
    let server = Fixture::start(vec![reply("true"), reply("false"), reply("{}")]).unwrap();
    model::model_repo(&mut h, server.port, false);
    for _ in 0..2 {
        run(&h, SCREEN, batch("same"));
    }
    assert_eq!(preview(&h, &batch("same"))["tasks"][0]["kind"], "upkeep");
    run(&h, SCREEN, batch("same"));
    assert_eq!(preview(&h, &batch("same"))["tasks"][0]["kind"], "upkeep");
}

#[test]
fn a_failed_screen_of_changed_input_does_not_inherit_the_match() {
    let mut visible = batch("same");
    visible[0]["tasks"][0]["public"] = json!(false);
    let mut body = batch("same");
    body[0]["tasks"][0]["body"] = json!("other details");
    for (name, changed) in [
        ("title", batch("other")),
        ("body", body),
        ("visibility", visible),
    ] {
        let mut h = setup();
        let server = Fixture::start(vec![reply("true"), reply("{}")]).unwrap();
        model::model_repo(&mut h, server.port, false);
        run(&h, SCREEN, batch("same"));
        run(&h, SCREEN, changed.clone());
        let result = preview(&h, &changed);
        assert_eq!(result["tasks"][0]["kind"], "upkeep", "{name}: {result}");
    }
    let mut h = setup();
    let server = Fixture::start(vec![reply("true"), reply("{}")]).unwrap();
    model::model_repo(&mut h, server.port, false);
    run(&h, SCREEN, batch("same"));
    std::fs::write(
        h.data.join("work/ranking.yaml"),
        "projects:\n  sample: {kind: goal, goal: changed}\n",
    )
    .unwrap();
    run(&h, SCREEN, batch("same"));
    let result = preview(&h, &batch("same"));
    assert_eq!(result["tasks"][0]["kind"], "upkeep", "goal: {result}");
}

#[test]
fn a_failed_screen_keeps_a_match_saved_while_it_was_in_flight() {
    for (name, earlier_failure, screened) in [
        ("first screen", false, "same"),
        ("retry", true, "same"),
        ("changed text", false, "other"),
    ] {
        let mut h = setup();
        let file = h.data.join("work/labels.yaml");
        // What the next request answers, and a row another screen saves meanwhile.
        let next = std::sync::Arc::new(std::sync::Mutex::new(("true", None::<Vec<u8>>)));
        let (held, target) = (next.clone(), file.clone());
        let server = Fixture::respond(move |_| {
            let (answer, saved) = held.lock().unwrap().clone();
            if let Some(saved) = saved {
                std::fs::write(&target, saved).unwrap();
            }
            reply(answer).into()
        })
        .unwrap();
        model::model_repo(&mut h, server.port, false);

        // Record a real match for the text, then take it back out.
        run(&h, SCREEN, batch("same"));
        assert_eq!(preview(&h, &batch("same"))["tasks"][0]["kind"], "goal");
        let matched = std::fs::read(&file).unwrap();
        std::fs::remove_file(&file).unwrap();
        if earlier_failure {
            *next.lock().unwrap() = ("{}", None);
            run(&h, SCREEN, batch(screened));
            assert_eq!(preview(&h, &batch(screened))["tasks"][0]["kind"], "upkeep");
        }

        *next.lock().unwrap() = ("{}", Some(matched));
        let notice = run(&h, SCREEN, batch(screened));
        assert!(notice.contains("Invalid local"), "{name}: {notice}");
        let expected = if screened == "same" { "goal" } else { "upkeep" };
        let result = preview(&h, &batch(screened));
        assert_eq!(result["tasks"][0]["kind"], expected, "{name}: {result}");
        let changed = preview(&h, &batch("edited later"));
        assert_eq!(changed["tasks"][0]["kind"], "upkeep", "{name}: {changed}");
    }
}
