//! The team and on-call gate of a work step (#35), on a made-up home. No
//! Python runs.
#[path = "port_home/deadline.rs"]
mod deadline;
mod port_home;

use port_home::Home;
use serde_json::{json, Value};
use std::time::{Duration, Instant};

const NOW: &str = "2026-10-28T09:00:00+00:00";
const STEPS: &str = "work_steps:\n- /synth-plain\n- {step: /synth-a, teams: [team-a]}\n\
                     - {step: /synth-b, teams: [team-b, team-c]}\n";
const ONCALL_STEP: &str = "work_steps:\n- /synth-plain\n- {step: /synth-pager, oncall: true}\n";

const NO_TEAM: &str = "it names teams and no team is selected (setting selected_team)";
const OTHER_TEAM: &str = "it is for other teams than yours";
const OFF_CALL: &str = "you are not on call";
const UNREADABLE: &str = "the on-call schedule could not be read (check oncall.yaml)";

fn home(extra: &str) -> Home {
    let body = format!("timezone: Etc/UTC\nrun_pages: false\n{extra}");
    Home::new(&[("settings.yaml", &body)])
}

fn names(plan: &Value) -> Vec<&str> {
    let steps = plan["steps"].as_array().unwrap();
    steps.iter().map(|s| s["step"].as_str().unwrap()).collect()
}

/// The planned step names and the skipped `(step, why)` pairs.
fn plan(home: &Home) -> (Vec<String>, Vec<(String, String)>) {
    let got = home.json(NOW, &["day", "run", "--json"]);
    let text = |v: &Value| v.as_str().unwrap().to_owned();
    let skipped = got["skipped"].as_array().map_or_else(Vec::new, |rows| {
        rows.iter()
            .map(|row| (text(&row["step"]), text(&row["why"])))
            .collect()
    });
    let planned = names(&got).into_iter().map(str::to_owned).collect();
    (planned, skipped)
}

fn pair(step: &str, why: &str) -> (String, String) {
    (step.to_owned(), why.to_owned())
}

#[test]
fn a_step_of_another_team_is_skipped_with_one_line() {
    let h = home(&format!("selected_team: team-a\n{STEPS}"));
    let (planned, skipped) = plan(&h);
    assert_eq!(planned, ["/careerbrew", "/synth-plain", "/synth-a"]);
    assert_eq!(skipped, [pair("/synth-b", OTHER_TEAM)]);
    let shown = h.ok(NOW, &["day", "run"]);
    let line = format!("skipped /synth-b: {OTHER_TEAM}");
    assert_eq!(shown.matches(&line).count(), 1, "{shown}");
    assert_eq!(shown.matches("/synth-b").count(), 1, "{shown}");
}

#[test]
fn without_a_selected_team_a_team_step_does_not_run() {
    let (planned, skipped) = plan(&home(STEPS));
    assert_eq!(planned, ["/careerbrew", "/synth-plain"]);
    assert_eq!(
        skipped,
        [pair("/synth-a", NO_TEAM), pair("/synth-b", NO_TEAM)]
    );
}

#[test]
fn an_on_call_step_runs_only_when_the_check_says_so() {
    for (file, why) in [
        (Some("check: 'true'\n"), None),
        (Some("check: sh -c 'exit 1'\n"), Some(OFF_CALL)),
        (Some("check: sh -c 'exit 3'\n"), Some(UNREADABLE)),
        (Some("check: /nonexistent/synth-pager\n"), Some(UNREADABLE)),
        (Some("note: no check here\n"), Some(UNREADABLE)),
        (None, Some(UNREADABLE)),
    ] {
        let h = home(ONCALL_STEP);
        if let Some(text) = file {
            h.write("oncall.yaml", text);
        }
        let (planned, skipped) = plan(&h);
        let runs = planned.iter().any(|name| name == "/synth-pager");
        assert_eq!(runs, why.is_none(), "{file:?}");
        let want: Vec<_> = why
            .map(|why| pair("/synth-pager", why))
            .into_iter()
            .collect();
        assert_eq!(skipped, want, "{file:?}");
    }
}

#[test]
fn an_on_call_check_that_hangs_leaves_the_schedule_unread() {
    deadline::in_child(&["day", "run", "--json"], |_| Duration::from_millis(200));
    let h = home(ONCALL_STEP);
    h.write("oncall.yaml", "check: sleep 30\n");
    let started = Instant::now();
    let (code, out, err) = deadline::run(&h, NOW, &[]);
    assert!(started.elapsed() < Duration::from_secs(20), "{out}{err}");
    assert_eq!(code, 0, "{out}{err}");
    let got: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(
        got["skipped"],
        json!([{"step": "/synth-pager", "why": UNREADABLE}])
    );
}

#[test]
fn a_plan_without_the_fields_is_as_before() {
    let h = home("work_steps: [/synth-plain]\n");
    // A check file alone changes nothing: no step asks for it.
    let marker = h.base.join("check-ran");
    h.write(
        "oncall.yaml",
        &format!("check: touch {}\n", marker.display()),
    );
    let got = h.json(NOW, &["day", "run", "--json"]);
    assert_eq!(names(&got), ["/careerbrew", "/synth-plain"]);
    assert_eq!(got.get("skipped"), None);
    let shown = h.ok(NOW, &["day", "run"]);
    assert!(!shown.contains("skipped "), "{shown}");
    assert!(!marker.exists(), "the on-call check ran for no step");
}

#[test]
fn a_watch_pass_refuses_a_watch_path_before_the_on_call_check() {
    let h = home("");
    let source = h.base.join("source");
    std::fs::create_dir_all(&source).unwrap();
    std::fs::write(
        source.join("careerbrew-plugin.yaml"),
        "name: steps-co\nversion: 1.0.0\nwork_steps:\n\
         - {step: pager-sweep, oncall: true, watch: ['file:~synthother/notes']}\n",
    )
    .unwrap();
    h.ok(NOW, &["plugin", "add", source.to_str().unwrap()]);
    let marker = h.base.join("check-ran");
    h.write(
        "oncall.yaml",
        &format!("check: touch {}\n", marker.display()),
    );
    let (code, out, err) = h.run(NOW, &["day", "loop", "pass"]);
    assert_eq!(code, 64, "{out}{err}");
    assert!(!marker.exists(), "{out}{err}");
}

#[test]
fn no_hand_over_follows_an_on_call_check_that_ran() {
    // The two waiting steps fail the stages, which only the gated plan has.
    let h = home(
        "work_steps:\n- {step: /synth-pager, oncall: true}\n\
         - {step: /synth-a, after: [/synth-b]}\n- {step: /synth-b, after: [/synth-a]}\n",
    );
    let marker = h.base.join("check-ran");
    h.write(
        "oncall.yaml",
        &format!("check: touch {}\n", marker.display()),
    );
    let (code, out, err) = h.run(NOW, &["day", "loop", "pass"]);
    assert!(marker.exists(), "{out}{err}");
    assert_eq!(code, 1, "{out}{err}");
    assert!(err.contains("the on-call check ran"), "{out}{err}");
}

#[test]
fn a_plugin_step_can_name_its_team_and_on_call() {
    let h = home("selected_team: team-b\n");
    let source = h.base.join("source");
    std::fs::create_dir_all(&source).unwrap();
    std::fs::write(
        source.join("careerbrew-plugin.yaml"),
        "name: steps-co\nversion: 1.0.0\nwork_steps:\n\
         - {step: team-sync, teams: [team-a]}\n- {step: pager-sweep, oncall: true}\n",
    )
    .unwrap();
    h.ok(NOW, &["plugin", "add", source.to_str().unwrap()]);
    let got = h.json(NOW, &["day", "run", "--json"]);
    assert_eq!(names(&got), ["/careerbrew"]);
    assert_eq!(
        got["skipped"],
        json!([
            {"step": "/team-sync", "why": OTHER_TEAM},
            {"step": "/pager-sweep", "why": UNREADABLE},
        ])
    );
}

#[test]
fn a_watch_pass_runs_no_cycle_of_a_skipped_step() {
    for (team, runs) in [("team-a", true), ("team-b", false)] {
        let h = home(&format!("selected_team: {team}\n"));
        let source = h.base.join("source");
        let marker = h.base.join("cycle-ran");
        std::fs::create_dir_all(&source).unwrap();
        std::fs::write(
            source.join("careerbrew-plugin.yaml"),
            format!(
                "name: steps-co\nversion: 1.0.0\nwork_steps:\n\
                 - {{step: team-sync, teams: [team-a], cycle: 'touch {}'}}\n",
                marker.display()
            ),
        )
        .unwrap();
        h.ok(
            NOW,
            &["plugin", "add", source.to_str().unwrap(), "--allow-exec"],
        );
        // The made-up home has no live feed, so the pass exits with a failure.
        let (_, out, err) = h.run(NOW, &["day", "loop", "pass"]);
        let ran = format!("watch pass: {} step cycle(s)", u8::from(runs));
        assert!(out.contains(&ran), "{team}: {out}{err}");
        assert_eq!(marker.exists(), runs, "{team}: {out}{err}");
        let line = format!("skipped /team-sync: {OTHER_TEAM}");
        assert_eq!(out.contains(&line), !runs, "{team}: {out}{err}");
    }
}

#[test]
fn a_field_of_the_wrong_kind_stops_the_plan() {
    for bad in [
        "{step: /x, teams: []}",
        "{step: /x, teams: [two words]}",
        "{step: /x, oncall: maybe}",
    ] {
        let h = home(&format!("work_steps: [{bad}]\n"));
        let (code, out, err) = h.run(NOW, &["day", "run", "--json"]);
        assert_ne!(code, 0, "{bad}: {out}{err}");
    }
}

/// A local fake of the PagerDuty API: `on_calls` answers `/oncalls`, with the
/// status line, and every request line is kept.
fn fake_pagerduty(
    status: &'static str,
    on_calls: &'static str,
) -> (String, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
    use std::io::{Read, Write};
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", server.local_addr().unwrap());
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let kept = seen.clone();
    std::thread::spawn(move || {
        for stream in server.incoming() {
            let Ok(mut stream) = stream else { return };
            let mut head = Vec::new();
            let mut byte = [0_u8; 1];
            while !head.ends_with(b"\r\n\r\n") && stream.read(&mut byte).unwrap_or(0) == 1 {
                head.push(byte[0]);
            }
            let head = String::from_utf8_lossy(&head);
            let line = head.lines().next().unwrap_or_default().to_owned();
            let (status, body) = if head.contains("token=synth-rotated") {
                ("401 Unauthorized", "{}")
            } else if line.starts_with("GET /users/me ") {
                ("200 OK", r#"{"user": {"id": "PSYNTH1"}}"#)
            } else {
                (status, on_calls)
            };
            kept.lock().unwrap().push(line);
            let length = body.len();
            let _ = write!(
                stream,
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\n\
                 Content-Length: {length}\r\nConnection: close\r\n\r\n{body}"
            );
        }
    });
    (url, seen)
}

fn pagerduty_home(api: &str) -> Home {
    let h = home(ONCALL_STEP);
    h.write("oncall.yaml", "check: pagerduty\n");
    h.write("work/connectors.yaml", &pagerduty_connectors(api));
    h
}

fn pagerduty_connectors(api: &str) -> String {
    format!("connectors:\n- {{kind: pagerduty, token: 'env:SYNTH_PD_TOKEN', api: '{api}'}}\n")
}

/// Whether the on-call step is planned at `now`, and why not.
fn paged(h: &Home, now: &str) -> (bool, Option<String>) {
    let token = [("SYNTH_PD_TOKEN", "synth-not-a-token")];
    let (code, out, err) = h.run_with(now, &token, &["day", "run", "--json"]);
    assert_eq!(code, 0, "{out}{err}");
    let got: Value = serde_json::from_str(&out).unwrap();
    let why = got["skipped"][0]["why"].as_str().map(str::to_owned);
    (names(&got).contains(&"/synth-pager"), why)
}

const SCHEDULED: &str = r#"{"oncalls": [{"schedule": {"id": "SSYNTH1"}}], "more": false}"#;
/// A policy level with no schedule is a standing assignment, not a shift.
const STANDING: &str = r#"{"oncalls": [{"schedule": null}], "more": false}"#;

#[test]
fn pagerduty_reads_the_environment_token_on_each_check() {
    for (body, runs) in [(SCHEDULED, true), (STANDING, false)] {
        let (api, seen) = fake_pagerduty("200 OK", body);
        let h = pagerduty_home(&api);
        let want = (runs, (!runs).then(|| OFF_CALL.to_owned()));
        assert_eq!(paged(&h, NOW), want, "{body}");
        let asked = seen.lock().unwrap().clone();
        assert_eq!(asked.len(), 2, "{asked:?}");
        assert!(
            asked[1].starts_with("GET /oncalls?user_ids%5B%5D=PSYNTH1&"),
            "{asked:?}"
        );
        assert_eq!(paged(&h, "2026-10-28T09:04:00+00:00"), want);
        assert_eq!(seen.lock().unwrap().len(), 4, "fresh schedule");
        let (_, out, _) = h.run_with(
            NOW,
            &[("SYNTH_PD_TOKEN", "synth-rotated")],
            &["day", "run", "--json"],
        );
        let got: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(got["skipped"][0]["why"], UNREADABLE);
        assert_eq!(paged(&h, "2026-10-28T09:05:00+00:00"), want);
        assert_eq!(seen.lock().unwrap().len(), 7, "read again");
    }
}

#[test]
fn an_unread_pagerduty_schedule_skips_with_one_line_and_is_not_kept() {
    for (status, body) in [
        ("500 Internal Server Error", "{}"),
        ("200 OK", r#"{"other": []}"#),
        ("200 OK", r#"{"oncalls": [], "more": true}"#),
    ] {
        let (api, seen) = fake_pagerduty(status, body);
        let h = pagerduty_home(&api);
        let want = (false, Some(UNREADABLE.to_owned()));
        assert_eq!(paged(&h, NOW), want, "{status} {body}");
        assert_eq!(paged(&h, NOW), want, "{status} {body}");
        assert_eq!(seen.lock().unwrap().len(), 4, "{status} {body}");
    }
}

#[test]
fn the_built_in_pagerduty_check_without_a_connector_skips_with_one_line() {
    let h = home(ONCALL_STEP);
    h.write("oncall.yaml", "check: pagerduty\n");
    assert_eq!(paged(&h, NOW), (false, Some(UNREADABLE.to_owned())));
}

#[test]
// Intentional difference from Python: the built-in check follows plugin refreshes.
fn refreshing_a_plugin_rechecks_its_pagerduty_account() {
    let (first, _) = fake_pagerduty("200 OK", SCHEDULED);
    let (second, seen) = fake_pagerduty("200 OK", STANDING);
    let h = home(ONCALL_STEP);
    h.write("oncall.yaml", "check: pagerduty\n");
    let source = h.base.join("source");
    std::fs::create_dir(&source).unwrap();
    std::fs::write(
        source.join("careerbrew-plugin.yaml"),
        "name: synth\nversion: 1.0.0\nprovides: {evidence_sources: evidence.yaml}\n",
    )
    .unwrap();
    let evidence = source.join("evidence.yaml");
    std::fs::write(&evidence, pagerduty_connectors(&first)).unwrap();
    h.ok(NOW, &["plugin", "add", source.to_str().unwrap()]);
    assert_eq!(paged(&h, NOW), (true, None));
    std::fs::write(&evidence, pagerduty_connectors(&second)).unwrap();
    h.ok(NOW, &["plugin", "refresh"]);
    assert_eq!(
        paged(&h, "2026-10-28T09:01:00+00:00"),
        (false, Some(OFF_CALL.to_owned()))
    );
    assert_eq!(seen.lock().unwrap().len(), 2);
}

#[test]
fn pagerduty_keeps_a_non_environment_answer_for_five_minutes() {
    use std::os::unix::fs::PermissionsExt;
    let (api, seen) = fake_pagerduty("200 OK", SCHEDULED);
    let h = pagerduty_home(&api);
    h.write(
        "work/connectors.yaml",
        &pagerduty_connectors(&api).replace("env:SYNTH_PD_TOKEN", "op://Synth/pager/token"),
    );
    let op = h.base.join("op");
    std::fs::write(&op, "#!/bin/sh\necho synthetic\n").unwrap();
    std::fs::set_permissions(&op, std::fs::Permissions::from_mode(0o755)).unwrap();
    for (now, requests) in [
        (NOW, 2),
        ("2026-10-28T09:04:59+00:00", 2),
        ("2026-10-28T09:05:00+00:00", 4),
    ] {
        let (code, out, err) = h.run_with(
            now,
            &[("PATH", h.base.to_str().unwrap())],
            &["day", "run", "--json"],
        );
        assert_eq!(code, 0, "{err}");
        let plan: Value = serde_json::from_str(&out).unwrap();
        assert!(names(&plan).contains(&"/synth-pager"));
        assert_eq!(seen.lock().unwrap().len(), requests, "{now}");
    }
}

#[test]
fn a_cached_pagerduty_answer_belongs_to_one_connector() {
    let (first, _) = fake_pagerduty("200 OK", SCHEDULED);
    let (second, seen) = fake_pagerduty("200 OK", STANDING);
    let h = pagerduty_home(&first);
    assert_eq!(paged(&h, NOW), (true, None));
    // Another connector within the cache time is read again.
    h.write("work/connectors.yaml", &pagerduty_connectors(&second));
    let off = (false, Some(OFF_CALL.to_owned()));
    assert_eq!(paged(&h, "2026-10-28T09:01:00+00:00"), off);
    assert_eq!(seen.lock().unwrap().len(), 2, "read the new connector");
    // No connector: the cache gives no answer.
    h.write("work/connectors.yaml", &pagerduty_connectors(&first));
    assert_eq!(paged(&h, "2026-10-28T09:02:00+00:00"), (true, None));
    h.write("work/connectors.yaml", "connectors: []\n");
    let unread = (false, Some(UNREADABLE.to_owned()));
    assert_eq!(paged(&h, "2026-10-28T09:03:00+00:00"), unread);
}

#[test]
fn a_path_to_a_program_named_pagerduty_runs_that_program() {
    use std::os::unix::fs::PermissionsExt;
    let (api, seen) = fake_pagerduty("200 OK", SCHEDULED);
    let h = pagerduty_home(&api);
    let own = h.base.join("pagerduty");
    std::fs::write(&own, "#!/bin/sh\nexit 1\n").unwrap();
    std::fs::set_permissions(&own, std::fs::Permissions::from_mode(0o755)).unwrap();
    h.write("oncall.yaml", &format!("check: {}\n", own.display()));
    assert_eq!(paged(&h, NOW), (false, Some(OFF_CALL.to_owned())));
    assert_eq!(
        seen.lock().unwrap().len(),
        0,
        "the built-in check did not run"
    );
}

#[test]
fn day_run_puts_the_work_scope_into_the_session_contract() {
    let h = home("work_steps: [/synth-plain]\n");
    let contract = || {
        let got = h.json(NOW, &["day", "run", "--json"]);
        got["sessions"].as_str().unwrap().to_owned()
    };
    // The whole rule, so a weaker one under the same label fails.
    let own = "Work scope (`work_scope: own`): act only on issues and pull requests the user \
               wrote or is assigned to, and draft only the reviews asked of them; show any other \
               item and stop.";
    let all = "Work scope (`work_scope: all`): the owner opted in to work on other people's \
               issues and pull requests too; public posts still wait for the user's yes.";
    let got = contract();
    assert!(got.contains(own) && !got.contains(all), "{got}");
    h.ok(NOW, &["config", "set", "work_scope", "all"]);
    let got = contract();
    assert!(got.contains(all) && !got.contains(own), "{got}");
    let (code, out, err) = h.run(NOW, &["config", "set", "work_scope", "everyone"]);
    assert_ne!(code, 0, "{out}{err}");
    assert!(contract().contains(all));
}
