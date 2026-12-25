//! A quiet project can share a thread with an unrelated ask. The fake
//! notification program records each launch without showing a real pop-up.
mod port_home;

use port_home::Home;
use serde_json::{json, Value};
use std::{fs, os::unix::fs::PermissionsExt};

const TODAY: &str = "2026-10-21T10:00:00+00:00";
const RETURN: &str = "2026-10-23T09:00:00+00:00";

#[test]
fn a_held_project_ask_returns_once_without_hiding_its_shared_thread() {
    let home = Home::new(&[
        ("settings.yaml", "timezone: Etc/UTC\nnotify_events: true\nnotify_backend: alerter\nnotify_quiet_hours: ''\nnotify_batch_minutes: 0\nnotify_min_priority: 1\nproject_priority: ['billing=*invoice*']\n"),
    ]);
    let tool = home.base.join("alerter");
    fs::write(&tool, "#!/bin/sh\necho alert >> \"$HOME/alerts\"\n").unwrap();
    fs::set_permissions(&tool, fs::Permissions::from_mode(0o700)).unwrap();
    let path = format!("{}:/usr/bin:/bin", home.base.display());
    let env = [("PATH", path.as_str()), ("CAREERBREW_NOTIFY", "on")];
    home.ok(TODAY, &["work", "project", "add", "billing"]);
    home.ok(
        TODAY,
        &[
            "work",
            "project",
            "set",
            "billing",
            "--quiet-until",
            "2026-10-23",
        ],
    );
    let events = ["invoice export", "unrelated"].iter().enumerate().map(|(i, title)| {
        json!({"id":format!("slack:C1:{}.0", i+1), "at":format!("2026-10-21T09:3{i}:00Z"),
            "title":title,"source":"slack","kind":"dm","actor":"other","to_me":true,"thread":"shared"}).to_string()
    }).collect::<Vec<_>>().join("\n");
    home.write("work/feed/events.jsonl", &format!("{events}\n"));
    let alert = |now| {
        let (code, out, err) = home.run_with(now, &env, &["notify", "check", "--wait"]);
        assert_eq!(code, 0, "{out}{err}");
        fs::read_to_string(home.base.join("alerts"))
            .unwrap()
            .lines()
            .count()
    };
    assert_eq!(alert(TODAY), 1);
    let saved: Value = serde_json::from_str(&home.read("day/notifications.json")).unwrap();
    let popups = saved["popups"].as_array().unwrap();
    assert_eq!(popups.len(), 1);
    let refs = popups[0]["refs"]
        .as_object()
        .unwrap()
        .values()
        .flat_map(|refs| refs.as_array().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(refs, [&json!("slack:C1:2.0")]);
    assert_eq!(alert(RETURN), 2);
    assert_eq!(alert(RETURN), 2);
    let returned: Value = serde_json::from_str(&home.read("day/notifications.json")).unwrap();
    let last = returned["popups"].as_array().unwrap().last().unwrap();
    let refs = last["refs"]
        .as_object()
        .unwrap()
        .values()
        .flat_map(|refs| refs.as_array().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(refs, [&json!("slack:C1:1.0")]);
}
