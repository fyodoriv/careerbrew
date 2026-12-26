//! Declared direct source health (#406). Check direct
//! coverage and visible source health. The expected values are the ones the
//! Python tests assert. Synthetic data only.
mod port_home;
use careerbrew_day::results;
use careerbrew_feed::{feed, ComponentProvider, Declaration};
use careerbrew_live::live::Provider;
use careerbrew_live::{health, live};
use port_home::Home;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime};

/// The clock and the data root are process environment, so one test runs at a
/// time.
static ENV: Mutex<()> = Mutex::new(());
const NOON: &str = "2026-11-05T12:00:00+00:00";
const DECLARED: &[&str] = &["mcp__tickets__*=tickets", "mcp__chat__*=chat"];
const PAGES: &[&str] = &["mcp__pages__*=pagerduty"];

struct Fx {
    home: Home,
    _env: MutexGuard<'static, ()>,
}

fn at(time: &str) {
    std::env::set_var("CAREERBREW_NOW", time);
}

fn setup(tools: &[&str]) -> Fx {
    let _env = ENV.lock().unwrap_or_else(PoisonError::into_inner);
    let fx = Fx {
        home: Home::new(&[]),
        _env,
    };
    fx.tools(tools);
    // Sets the process environment the library calls read.
    drop(fx.home.front(NOON));
    std::env::set_var("CAREERBREW_EVENTS", "off");
    std::env::set_var("CAREERBREW_NOTIFY", "off");
    std::env::set_var("CB_TEST_TOKEN", "synthetic");
    fx
}

fn now() -> String {
    std::env::var("CAREERBREW_NOW").unwrap()
}

fn page(id: &str, title: &str) -> Value {
    json!({"id": id, "source": "pagerduty", "kind": "pagerduty", "at": "2026-11-05T11:55:00Z",
        "title": title, "actor": "me", "status": "resolved"})
}

impl Fx {
    fn root(&self) -> &Path {
        &self.home.data
    }
    fn tools(&self, tools: &[&str]) {
        let settings =
            json!({"timezone": "Etc/UTC", "work_checkouts": [], "feed_tool_sources": tools});
        self.home.write("settings.yaml", &settings.to_string());
    }
    fn ingest(&self, items: &[Value]) {
        feed::ingest(self.root(), items, "user", "", &[], &Provider).unwrap();
    }
    fn quiet(&self, sources: &[&str]) {
        for source in sources {
            feed::ingest(
                self.root(),
                &[],
                "user",
                "",
                &[(*source).to_owned()],
                &Provider,
            )
            .unwrap();
        }
    }
    fn mark(&self) -> Value {
        feed::mark_cycle(self.root(), None, &Provider).unwrap()
    }
    fn mark_only(&self, wanted: &str) -> Value {
        feed::mark_cycle(self.root(), Some(&[wanted.to_owned()]), &Provider).unwrap()
    }
    /// The command that completes a pass; it also saves the results.
    fn cycle(&self) {
        let (code, out, err) = self.run(&["work", "feed", "cycle"]);
        assert_eq!(code, 0, "{out}{err}");
    }
    /// The two declared sources answer quietly and the cycle completes.
    fn cover(&self) {
        self.quiet(&["tickets", "chat"]);
        self.mark();
    }
    fn health(&self) -> Value {
        health::snapshot(self.root()).unwrap()
    }
    fn status(&self) -> Value {
        self.health()["status"].clone()
    }
    fn get(&self, path: &str) -> Value {
        let (status, body) = self.home.get(&now(), path).expect("native route");
        assert_eq!(status, 200, "{path}: {body}");
        body
    }
    fn run(&self, args: &[&str]) -> (i32, String, String) {
        self.home
            .run_with(&now(), &[("CAREERBREW_NOTIFY", "off")], args)
    }
    fn results(&self, day: &str) -> Vec<Value> {
        results::load(self.root(), day.parse().unwrap()).unwrap()
    }
    fn today(&self) -> Vec<Value> {
        self.results("2026-11-05")
    }
    fn direct(&self) -> Value {
        serde_json::from_str(&self.home.read("work/feed/direct-cycle.json")).unwrap()
    }
    fn inbox(&self, text: &str) -> PathBuf {
        let path = self.home.base.join("reply.json");
        std::fs::write(&path, text).unwrap();
        let stamp = careerbrew_live::parse_time(NOON).unwrap().timestamp();
        let file = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
        file.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(stamp as u64))
            .unwrap();
        path
    }
    fn start(&self, sources: Value) {
        live::start(self.root(), &json!({ "sources": sources }).to_string()).unwrap();
    }
    fn files(&self) -> BTreeMap<PathBuf, (SystemTime, Vec<u8>)> {
        let mut found = BTreeMap::new();
        let mut dirs = vec![self.root().to_path_buf()];
        while let Some(dir) = dirs.pop() {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    dirs.push(path);
                } else {
                    let modified = path.metadata().unwrap().modified().unwrap();
                    found.insert(path.clone(), (modified, std::fs::read(&path).unwrap()));
                }
            }
        }
        found
    }
}

#[test]
fn a_pass_without_declared_sources_never_reports_success() {
    for json_out in [false, true] {
        let fx = setup(&[]);
        let mut args = vec!["day", "loop", "pass"];
        if json_out {
            args.push("--json");
        }
        let (code, out, err) = fx.run(&args);
        assert_eq!(code, 1, "{out}{err}");
        if json_out {
            let got: Value = serde_json::from_str(&out).unwrap();
            assert_eq!(got["status"], "failed", "{out}");
        }
    }
}

#[test]
fn today_and_standup_show_the_missing_source_notice() {
    let fx = setup(&[]);
    for path in ["/api/today", "/api/standup"] {
        let body = fx.get(path);
        let notice = &body["feed_health"];
        assert_eq!(notice["status"], "missing", "{path}: {body}");
        assert!(!notice["commands"].as_array().unwrap().is_empty(), "{path}");
    }
}

#[test]
fn a_direct_action_reaches_the_results_and_the_today_view() {
    let fx = setup(PAGES);
    fx.ingest(&[page("pagerduty:resolved-1", "Resolved synthetic outage")]);
    let feed = feed::load(fx.root()).unwrap();
    let evidence: Vec<_> = feed
        .iter()
        .filter(|r| r["evidence"] == true && r["personal"] != true)
        .map(|r| &r["id"])
        .collect();
    assert_eq!(evidence, [&json!("pagerduty:resolved-1")]);
    fx.cycle();
    let ids: Vec<Value> = fx.today().iter().map(|r| r["id"].clone()).collect();
    assert_eq!(ids, [json!("pagerduty:resolved-1")]);
    let today = fx.get("/api/today");
    let rows = today["results"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["id"], "pagerduty:resolved-1");
    assert_eq!(rows[0]["title"], "Resolved synthetic outage");
    let (code, out, err) = fx.run(&["day", "log"]);
    assert_eq!(code, 0, "{out}{err}");
    let log = std::fs::read_to_string(fx.root().join("day/log-2026-11-05.md")).unwrap();
    let done = log.split("## Plan").next().unwrap();
    assert!(done.contains("Resolved synthetic outage"), "{log}");
}

/// A feed cycle writes `work/live/state.json`. The day log rebuild still lists
/// the finished action under done.
#[test]
fn a_direct_action_reaches_the_done_list_of_the_day_log() {
    let fx = setup(PAGES);
    fx.ingest(&[page("pagerduty:resolved-1", "Resolved synthetic outage")]);
    fx.cycle();
    assert!(fx.root().join("work/live/state.json").is_file());
    let (code, out, err) = fx.run(&["__web-daylog"]);
    assert_eq!(code, 0, "{out}{err}");
    let body: Value = serde_json::from_str(&out).unwrap();
    let done = body["log"]["done"].to_string();
    assert!(done.contains("Resolved synthetic outage"), "{out}");
}

#[test]
fn an_unknown_batch_certifies_no_setup() {
    let fx = setup(&[]);
    fx.quiet(&["unknown"]);
    fx.mark_only("unknown");
    let got = fx.health();
    assert_eq!(
        (&got["status"], &got["mode"]),
        (&json!("missing"), &json!("none"))
    );

    drop(fx);
    let fx = setup(&[]);
    assert!(feed::add_lines(fx.root(), "malformed", "", "", &Provider).is_err());
    fx.quiet(&["chat"]);
    assert_eq!(fx.mark_only("chat")["not_stored"], json!([]));
    assert_eq!(fx.status(), "missing", "old storage is no declared setup");
}

#[test]
fn stopped_adapters_ask_for_a_start() {
    let fx = setup(&[]);
    let sources = json!({"sources": [{"name": "tickets", "kind": "tickets", "required": true,
        "inbox": fx.home.base.join("inbox")}]});
    live::save_sources(fx.root(), &sources.to_string()).unwrap();
    let got = fx.health();
    assert_eq!(
        (&got["status"], &got["running"]),
        (&json!("stopped"), &json!(false))
    );
    assert_eq!(got["commands"], json!(["careerbrew work live start"]));
}

#[test]
fn complete_direct_coverage_is_healthy_without_adapters() {
    let fx = setup(DECLARED);
    fx.cover();
    let got = fx.health();
    assert_eq!(
        (&got["status"], &got["mode"]),
        (&json!("healthy"), &json!("direct"))
    );
    assert_eq!((&got["required"], &got["healthy"]), (&json!(2), &json!(2)));
    assert_eq!(got["running"], false);
    let (code, out, err) = fx.run(&["work", "live", "status"]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(!out.contains("no live sources"), "{out}");
}

#[test]
fn a_direct_pass_records_no_running_adapter() {
    let fx = setup(DECLARED);
    fx.cover();
    let (code, out, err) = fx.run(&["day", "loop", "pass", "--json"]);
    assert_eq!(code, 0, "{out}{err}");
    let got: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(got["status"], "ok", "{out}");
    assert_eq!(live::state(fx.root()).unwrap()["running"], json!(false));
    let (code, out, err) = fx.run(&["day", "loop", "status", "--json"]);
    assert_eq!(code, 0, "{out}{err}");
    let status: Value = serde_json::from_str(&out).unwrap();
    let running = status["running"].as_array().unwrap();
    assert!(
        running.iter().all(|row| row["kind"] != "live-feed"),
        "{out}"
    );
}

#[test]
fn a_batch_cannot_shrink_or_skip_the_required_coverage() {
    for name in ["tickets", "unknown"] {
        let fx = setup(DECLARED);
        fx.quiet(&[name]);
        fx.mark_only(name);
        assert_ne!(fx.status(), "healthy", "{name}");
    }
    let fx = setup(DECLARED);
    fx.quiet(&["tickets", "chat"]);
    assert_eq!(fx.mark_only("extra")["not_stored"], json!(["extra"]));
    assert_eq!(fx.status(), "error");

    drop(fx);
    let fx = setup(DECLARED);
    let sources = json!({"sources": [{"name": "calendar", "kind": "calendar", "required": true,
        "inbox": fx.home.base.join("inbox")}]});
    live::save_sources(fx.root(), &sources.to_string()).unwrap();
    fx.quiet(&["tickets", "chat"]);
    assert_eq!(fx.mark_only("tickets")["not_stored"], json!(["calendar"]));
    assert_ne!(fx.status(), "healthy");
}

#[test]
fn a_failed_or_malformed_latest_batch_overrides_earlier_success() {
    let fx = setup(DECLARED);
    fx.cover();
    assert_eq!(fx.status(), "healthy");
    fx.quiet(&["tickets"]);
    fx.mark();
    assert_eq!(fx.status(), "error");

    drop(fx);
    let fx = setup(DECLARED);
    fx.quiet(&["tickets", "chat"]);
    assert!(feed::add_lines(fx.root(), "malformed", "", "chat", &Provider).is_err());
    let done = fx.mark();
    assert!(!done["not_stored"].as_array().unwrap().is_empty(), "{done}");
    assert_eq!(fx.status(), "error");
}

#[test]
fn reading_health_writes_nothing_and_renews_no_expiry() {
    let fx = setup(DECLARED);
    fx.cover();
    let before = fx.files();
    at("2026-11-05T12:15:00+00:00");
    assert_eq!(fx.status(), "healthy");
    at("2026-11-05T12:15:01+00:00");
    assert_eq!(fx.status(), "stale");
    assert_eq!(fx.status(), "stale");
    assert_eq!(fx.files(), before);
}

#[test]
fn a_quiet_duplicate_completion_is_one_more_cycle_with_no_events() {
    let fx = setup(DECLARED);
    fx.cover();
    let first = fx.direct();
    fx.health();
    assert_eq!(fx.direct(), first);
    fx.cover();
    assert_eq!(fx.direct()["cycles"], 2);
    assert!(feed::load(fx.root()).unwrap().is_empty());
}

#[test]
fn a_quiet_completion_publishes_no_standup_again() {
    let fx = setup(PAGES);
    let rows = fx.home.base.join("rows.json");
    let saved = r#"{"rows":[{"title":"Synthetic outage","aliases":["outage"]}]}"#;
    std::fs::write(&rows, saved).unwrap();
    let (code, out, err) = fx.run(&["work", "standup", "--rows", rows.to_str().unwrap()]);
    assert_eq!(code, 0, "{out}{err}");
    // Each publication stamps its time here.
    let published = || {
        let state: Value = serde_json::from_str(&fx.home.read("work/live/state.json")).unwrap();
        state["standup_at"].as_str().map(str::to_owned)
    };
    fx.ingest(&[page("page-1", "Resolved synthetic outage")]);
    fx.cycle();
    let first = published();
    assert!(first.is_some(), "the first completion publishes");
    let results = fx.today();
    at("2026-11-05T12:05:00+00:00");
    fx.quiet(&["pagerduty"]);
    fx.cycle();
    assert_eq!(published(), first);
    assert_eq!(fx.today(), results);
    at("2026-11-05T12:10:00+00:00");
    fx.ingest(&[page("page-2", "Resolved synthetic outage again")]);
    fx.cycle();
    assert_ne!(published(), first, "new matching activity publishes");
}

#[test]
fn a_private_or_foreign_direct_item_is_no_result() {
    for extra in [
        json!({"personal": true}),
        json!({"actor": "other"}),
        json!({"kind": "dm", "source": "chat"}),
    ] {
        let fx = setup(DECLARED);
        let mut event = json!({"id": "event-1", "source": "chat", "kind": "dm",
            "at": "2026-11-05T11:55:00Z", "title": "Ordinary conversation", "actor": "me"});
        for (key, value) in extra.as_object().unwrap() {
            event[key] = value.clone();
        }
        fx.ingest(&[event]);
        fx.cover();
        assert!(fx.today().is_empty(), "{extra}");
    }
}

#[test]
fn a_corrected_event_keeps_its_local_day_and_source() {
    let fx = setup(PAGES);
    fx.ingest(&[page("stable-page", "Original")]);
    fx.cycle();
    at("2026-11-06T12:00:00+00:00");
    fx.ingest(&[page("stable-page", "Corrected")]);
    fx.cycle();
    let got: Vec<(Value, Value)> = fx
        .today()
        .iter()
        .map(|r| (r["id"].clone(), r["title"].clone()))
        .collect();
    assert_eq!(got, [(json!("stable-page"), json!("Corrected"))]);
    assert_eq!(fx.today()[0]["feed_source"], "pagerduty");
    assert!(fx.results("2026-11-06").is_empty());
}

#[test]
fn direct_intake_gives_an_existing_result_its_source_and_a_pass_keeps_it() {
    let fx = setup(PAGES);
    let row = json!({"id": "page-1", "at": "2026-11-05T11:55:00Z", "kind": "pagerduty",
        "title": "Resolved", "source": "evidence", "origin": "user"});
    results::append(fx.root(), &[row], "2026-11-05".parse().unwrap()).unwrap();
    fx.ingest(&[page("page-1", "Resolved")]);
    fx.cycle();
    assert_eq!(fx.today().len(), 1);
    assert_eq!(fx.today()[0]["feed_source"], "pagerduty");
    let (code, out, err) = fx.run(&["day", "loop", "pass", "--json"]);
    assert_eq!(code, 0, "{out}{err}");
    assert_eq!(fx.today()[0]["feed_source"], "pagerduty", "{out}{err}");
}

#[test]
fn a_direct_receipt_changes_the_view_version() {
    let fx = setup(DECLARED);
    let before = fx.get("/api/changes")["version"].clone();
    fx.cover();
    assert_ne!(fx.get("/api/changes")["version"], before);
}

#[test]
fn fresh_activity_does_not_review_old_row_facts() {
    let fx = setup(DECLARED);
    let rows = json!({"saved_at": NOON,
        "rows": [{"title": "Stable definition", "status": "In progress", "owner": "me"}]});
    fx.home.write("work/standup.json", &rows.to_string());
    at("2026-11-05T13:01:00+00:00");
    fx.cover();
    let got = fx.health();
    assert_eq!(got["status"], "healthy");
    assert_eq!(got["row_review"]["status"], "due");
    assert_eq!(fx.home.read("work/standup.json"), rows.to_string());
    assert_eq!(fx.health()["row_review"], got["row_review"]);
}

#[test]
fn an_invalid_or_future_row_review_is_unknown_and_not_copied() {
    for saved_at in [
        "",
        "bad",
        "2026-11-05T13:00:00+00:00",
        "PRIVATE-TIME-CANARY",
    ] {
        let fx = setup(&[]);
        let rows = json!({"saved_at": saved_at, "rows": [{"title": "Stable definition"}]});
        fx.home.write("work/standup.json", &rows.to_string());
        let got = fx.health();
        assert_eq!(got["row_review"]["status"], "unknown", "{saved_at}");
        assert!(!got.to_string().contains("PRIVATE-TIME-CANARY"), "{got}");
    }
}

#[test]
fn a_future_or_reversed_clock_is_unknown_and_keeps_the_latest_check() {
    let fx = setup(DECLARED);
    fx.cover();
    at("2026-11-05T11:59:59+00:00");
    assert_eq!(fx.status(), "unknown");
    at("2026-11-05T12:01:00+00:00");
    fx.cover();
    at("2026-11-05T12:00:30+00:00");
    assert_eq!(fx.status(), "unknown");

    drop(fx);
    let fx = setup(DECLARED);
    fx.cover();
    at("2026-11-05T11:59:00+00:00");
    fx.cover();
    assert_eq!(fx.status(), "unknown");
    assert_eq!(fx.direct()["checked_at"], NOON);
}

#[test]
fn a_reversed_completion_fails_the_cycle_command_and_keeps_the_counts() {
    for json_out in [false, true] {
        let fx = setup(DECLARED);
        fx.cover();
        at("2026-11-05T11:59:00+00:00");
        fx.quiet(&["tickets", "chat"]);
        let mut args = vec!["work", "feed", "cycle"];
        if json_out {
            args.push("--json");
        }
        let (code, out, err) = fx.run(&args);
        assert_eq!(code, 1, "{out}{err}");
        if json_out {
            let got: Value = serde_json::from_str(&out).unwrap();
            assert_eq!(got["stored"], json!(["chat", "tickets"]), "{out}");
            assert_eq!(got["not_stored"], json!(["chat", "tickets"]), "{out}");
        } else {
            assert!(out.contains("stored 2 of 2"), "{out}");
            assert!(out.contains("coverage 0 of 2"), "{out}");
        }
    }
}

#[test]
fn a_changed_mapping_needs_a_new_validation() {
    let other = ["mcp__other__*=tickets", "mcp__chat__*=chat"];
    let fx = setup(DECLARED);
    fx.cover();
    fx.tools(&other);
    assert_ne!(fx.status(), "healthy");

    drop(fx);
    let fx = setup(DECLARED);
    fx.quiet(&["tickets", "chat"]);
    fx.tools(&other);
    assert_eq!(fx.mark()["not_stored"], json!(["chat", "tickets"]));
    assert_eq!(fx.status(), "unknown");
}

#[test]
fn today_names_an_unbound_result_unknown_by_exact_source() {
    let fx = setup(DECLARED);
    fx.cover();
    let row = json!({"id": "chat:ambiguous", "at": "2026-11-05T11:55:00Z",
        "title": "Old unbound record", "kind": "note", "source": "evidence"});
    results::append(fx.root(), &[row], "2026-11-05".parse().unwrap()).unwrap();
    let today = fx.get("/api/today");
    let found = today["results"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == "chat:ambiguous")
        .unwrap_or_else(|| panic!("{today}"));
    assert_eq!(found["source_health"]["health"], "unknown");
}

#[test]
fn an_invalid_source_file_has_a_safe_reason_and_keeps_the_running_truth() {
    let fx = setup(&[]);
    fx.home.write(
        "work/live-sources.yaml",
        "sources:\n- {name: invalid-canary, inbox: /synthetic/private/input}\n",
    );
    let got = fx.health();
    assert_eq!(
        (&got["status"], &got["reason"]),
        (&json!("error"), &json!("invalid-config"))
    );
    assert!(
        !got.to_string().contains("/synthetic/private/input"),
        "{got}"
    );
    fx.home
        .write("work/live/state.json", r#"{"running": true}"#);
    assert_eq!(fx.health()["running"], true);
}

#[test]
fn the_first_adapter_error_shows_and_a_mapping_makes_it_required() {
    let fx = setup(&[]);
    let inbox = fx.inbox("malformed");
    fx.start(json!([{"name": "tickets", "kind": "tickets", "required": true, "inbox": inbox}]));
    assert_eq!(live::cycle(fx.root(), true).unwrap()["status"], "failed");
    assert_eq!(fx.status(), "error");

    drop(fx);
    let fx = setup(&["mcp__tickets__*=tickets"]);
    let inbox = fx.inbox("malformed");
    fx.start(json!([{"name": "tickets", "kind": "tickets", "required": false, "inbox": inbox}]));
    live::cycle(fx.root(), true).unwrap();
    let got = fx.health();
    assert_eq!(got["status"], "error", "{got}");
    assert_eq!(got["sources"][0]["required"], true);
    let (code, out, err) = fx.run(&["day", "loop", "pass", "--json"]);
    assert_eq!(code, 1, "{out}{err}");
}

#[test]
fn the_newer_of_the_adapter_and_direct_paths_wins() {
    for (case, want) in [
        ("later-error", "error"),
        ("later-direct", "healthy"),
        ("equal-time", "error"),
    ] {
        let fx = setup(&[]);
        let inbox = fx.inbox(r#"{"tickets":[]}"#);
        fx.start(json!([{"name": "tickets", "kind": "tickets", "required": true, "inbox": inbox}]));
        live::cycle(fx.root(), true).unwrap();
        at("2026-11-05T12:01:00+00:00");
        fx.quiet(&["tickets"]);
        fx.mark();
        at("2026-11-05T12:02:00+00:00");
        std::fs::write(&inbox, "malformed").unwrap();
        live::cycle(fx.root(), true).unwrap();
        if case != "later-error" {
            if case == "later-direct" {
                at("2026-11-05T12:03:00+00:00");
            }
            fx.quiet(&["tickets"]);
            fx.mark();
        }
        let got = fx.health();
        assert_eq!(got["status"], want, "{case}: {got}");
        assert_eq!(got["running"], true);
    }
}

#[test]
fn health_creates_no_missing_folder() {
    let fx = setup(&[]);
    let _ = std::fs::remove_dir_all(fx.root().join("work"));
    assert_eq!(fx.status(), "missing");
    assert!(!fx.root().join("work").exists());
}

/// Stops the live feed while the direct completion publishes.
struct StopWhilePublishing;

impl ComponentProvider for StopWhilePublishing {
    fn declaration(&self, root: &Path) -> careerbrew_feed::Result<Declaration> {
        Provider.declaration(root)
    }
    fn complete(
        &self,
        root: &Path,
        required: &[String],
        batch: &Value,
    ) -> careerbrew_feed::Result<()> {
        health::complete_with(root, required, batch, |_| {
            live::stop(root)?;
            Ok(())
        })
    }
    fn required_gaps(&self, root: &Path) -> careerbrew_feed::Result<Vec<String>> {
        Provider.required_gaps(root)
    }
    fn track_fresh(&self, rows: &[(Value, String)]) -> careerbrew_feed::Result<()> {
        Provider.track_fresh(rows)
    }
}

#[test]
fn an_owner_stop_during_publication_wins() {
    let fx = setup(&[]);
    fx.start(
        json!([{"name": "pagerduty", "kind": "paging", "required": true,
        "inbox": fx.home.base.join("reply.json")}]),
    );
    fx.ingest(&[page("page-1", "Resolved incident")]);
    feed::mark_cycle(fx.root(), None, &StopWhilePublishing).unwrap();
    assert_eq!(live::state(fx.root()).unwrap()["running"], json!(false));
    let got = fx.health();
    assert_eq!(
        (&got["status"], &got["mode"]),
        (&json!("healthy"), &json!("direct"))
    );
}

#[test]
fn declared_tools_without_a_batch_offer_the_direct_repair() {
    let fx = setup(DECLARED);
    let got = fx.health();
    assert_eq!(got["status"], "unknown");
    let commands = got["commands"].to_string();
    assert!(
        commands.contains("careerbrew work feed cycle"),
        "{commands}"
    );
    assert!(!commands.contains("work live start"), "{commands}");
}

#[test]
fn a_missing_adapter_clock_cannot_certify_an_old_success() {
    let fx = setup(&[]);
    let inbox = fx.inbox("[]");
    fx.start(json!([{"name": "tickets", "kind": "tickets", "required": true, "inbox": inbox}]));
    live::cycle(fx.root(), true).unwrap();
    fx.quiet(&["tickets"]);
    fx.mark();
    let mut state = live::state(fx.root()).unwrap();
    state.as_object_mut().unwrap().remove("checked_at");
    live::save_state(fx.root(), &state).unwrap();
    assert_eq!(fx.status(), "unknown");
}

#[test]
fn a_failed_connector_or_reply_overrides_only_its_pending_source() {
    let fx = setup(&["mcp__pages__*=pagerduty", "mcp__chat__*=slack"]);
    fx.quiet(&["pagerduty", "slack"]);
    fx.home.write(
        "work/connectors.yaml",
        r#"{"connectors":[{"kind":"pagerduty","token":"env:CB_TEST_ABSENT"}]}"#,
    );
    let pull = careerbrew_feed::sources::pull(fx.root(), &Provider).unwrap();
    assert_eq!(pull["errors"], 1);
    assert_eq!(fx.mark()["not_stored"], json!(["pagerduty"]));
    fx.quiet(&["pagerduty", "slack"]);
    let (_, out, err) = fx.run(&["work", "feed", "pull"]);
    assert_eq!(fx.mark()["not_stored"], json!(["pagerduty"]), "{out}{err}");

    drop(fx);
    let fx = setup(DECLARED);
    fx.quiet(&["tickets", "chat"]);
    let rows = [
        json!({"type": "response_item", "payload": {"type": "function_call",
            "name": "mcp__chat__search", "call_id": "broken", "arguments": "{}"}}),
        json!({"type": "response_item", "payload": {"type": "function_call_output",
            "call_id": "broken", "output": "unusable synthetic reply"}}),
    ];
    let session = fx.home.base.join("session.jsonl");
    let text = rows.map(|row| row.to_string()).join("\n");
    std::fs::write(&session, text).unwrap();
    let reply = careerbrew_feed::transcript::store(fx.root(), &session, "", &Provider).unwrap();
    // Neither source has usable transcript data, but only chat had a failed reply.
    assert!(reply["gaps"].as_array().unwrap().contains(&json!("chat")));
    assert_eq!(fx.mark()["not_stored"], json!(["chat"]));
    fx.quiet(&["tickets", "chat"]);
    let (_, out, err) = fx.run(&["work", "feed", "transcript", session.to_str().unwrap()]);
    assert!(out.contains("chat"), "{out}{err}");
    assert_eq!(fx.mark()["not_stored"], json!(["chat"]));
}

/// `tests/unit/test_issue_267.py`: the live cycle's evidence verdict and the
/// feed rows that `work collect` gives the PM draft are the same set.
#[test]
fn the_cycle_verdict_and_the_collected_evidence_agree() {
    let fx = setup(&[]);
    at("2026-10-25T16:00:00+00:00");
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/live");
    let inbox = fx.home.base.join("inbox");
    std::fs::create_dir_all(&inbox).unwrap();
    let stamp = careerbrew_live::parse_time(&now()).unwrap().timestamp();
    for name in ["chat.json", "tickets.json"] {
        std::fs::copy(fixtures.join(name), inbox.join(name)).unwrap();
        std::fs::OpenOptions::new()
            .write(true)
            .open(inbox.join(name))
            .unwrap()
            .set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(stamp as u64))
            .unwrap();
    }
    fx.home.write(
        "work/feed-rules.yaml",
        "rules:\n- {name: shipped, when: {source: tickets, actor: me}, evidence: true}\n- {name: all, when: {source: chat}, evidence: true}\n",
    );
    let sources = std::fs::read_to_string(fixtures.join("sources.yaml")).unwrap();
    live::start(
        fx.root(),
        &sources.replace("@DIR@", inbox.to_str().unwrap()),
    )
    .unwrap();
    let (code, out, err) = fx.run(&["work", "live", "cycle"]);
    assert_eq!(code, 0, "{out}{err}");
    let cycles = fx.home.read("work/live/cycles.jsonl");
    let record: Value = serde_json::from_str(cycles.lines().last().unwrap()).unwrap();
    let judged: Vec<&String> = record["verdicts"]
        .as_object()
        .unwrap()
        .iter()
        .filter(|(_, verdict)| *verdict == "evidence")
        .map(|(id, _)| id)
        .collect();
    assert_eq!(judged, ["tickets:PROJ-7"], "{record}");
    let (code, out, err) = fx.run(&["work", "collect"]);
    assert_eq!(code, 0, "{out}{err}");
    let collected: Vec<Value> = fx
        .home
        .read("work/evidence.jsonl")
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap()["id"].clone())
        .collect();
    assert_eq!(collected, [json!("tickets:PROJ-7")]);
}

/// `tests/unit/test_issue_267.py`: the program itself decides that a pipe
/// sees the class of a failed connector read and not its text.
#[test]
fn a_piped_live_cycle_hides_the_text_of_a_failed_connector_read() {
    let fx = setup(&[]);
    fx.home.write(
        "work/connectors.yaml",
        "connectors:\n- {kind: slack, token: 'env:CB_TEST_TOKEN'}\n",
    );
    let replies = fx.home.base.join("http/slack.com");
    std::fs::create_dir_all(&replies).unwrap();
    std::fs::write(replies.join("api_auth.test.json"), r#"{"__status": 503}"#).unwrap();
    live::start(
        fx.root(),
        "sources: [{name: chat, kind: chat, required: true, adapter: connector, connector: slack}]",
    )
    .unwrap();
    let fixtures = fx.home.base.join("http");
    let (code, out, err) = fx.home.run_with(
        &now(),
        &[
            ("CAREERBREW_NOTIFY", "off"),
            ("CB_TEST_TOKEN", "synthetic"),
            ("CAREERBREW_HTTP_FIXTURES", fixtures.to_str().unwrap()),
        ],
        &["work", "live", "cycle"],
    );
    assert_eq!(code, 1, "{out}{err}");
    assert!(out.contains("HTTPError (details hidden"), "{out}{err}");
    assert!(!out.contains("HTTP status 503"), "{out}");
    assert!(!err.contains("HTTP status 503"), "{err}");
}

/// `tests/unit/test_issue_408.py`, the running-loop case: a watcher pass on an
/// unchanged reply reports no failure and moves no cursor.
#[test]
fn a_watcher_pass_on_an_unchanged_reply_keeps_the_cursors() {
    let fx = setup(&[]);
    let inbox = fx.inbox(r#"{"tickets":[]}"#);
    fx.start(json!([{"name": "tickets", "kind": "tickets", "required": true, "inbox": inbox}]));
    assert_eq!(live::cycle(fx.root(), true).unwrap()["status"], "ok");
    let before = live::state(fx.root()).unwrap();
    let (code, out, err) = fx.run(&["day", "loop", "pass", "--json"]);
    assert_eq!(code, 0, "{out}{err}");
    let got: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(got["live"]["status"], "ok", "{out}");
    let after = live::state(fx.root()).unwrap();
    for key in ["seen", "cursors", "followed"] {
        assert_eq!(after[key], before[key], "{key}");
    }
}
