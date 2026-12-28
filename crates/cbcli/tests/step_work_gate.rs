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
