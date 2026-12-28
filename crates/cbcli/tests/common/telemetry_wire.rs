//! Send a synthetic log to a loopback collector. Only the timestamp changes
//! because the sender ignores rows more than 30 days old.
use super::port_home::Home;
use careerbrew_voice::http::{Fixture, Reply};
use serde_json::{json, Value};
use std::path::Path;

pub fn properties(root: &Path, event: &str, forbidden: &str) -> Vec<Value> {
    let log = std::fs::read_to_string(root.join("logs/events.jsonl")).unwrap();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap();
    let stamp = careerbrew_cli::events::stamp(now.as_secs());
    let mut current = String::new();
    for line in log.lines() {
        let mut row: Value = serde_json::from_str(line).unwrap();
        row["ts"] = json!(stamp);
        current.push_str(&row.to_string());
        current.push('\n');
    }
    let h = Home::new(&[
        ("machine.yaml", "role: personal\n"),
        (
            "settings.yaml",
            "timezone: Etc/UTC\ntelemetry_consent: 'yes'\n",
        ),
        (
            "telemetry.json",
            r#"{"install_id":"0123456789abcdef0123456789abcdef","telemetry_consent_time":"2000-01-01T00:00:00Z","offset":0}"#,
        ),
        ("logs/events.jsonl", &current),
    ]);
    let server = Fixture::start(vec![Reply::Json(200, b"{}".to_vec()); 4]).unwrap();
    let url = server.url();
    let key = ["phc", "synthetic0000"].join("_");
    let env = [
        ("CAREERBREW_TELEMETRY_URL", url.strip_suffix("/v1").unwrap()),
        ("CAREERBREW_POSTHOG_KEY", key.as_str()),
        ("DO_NOT_TRACK", "0"),
        ("CAREERBREW_EVENTS", "off"),
    ];
    let (code, out, err) = h.run_with("2026-11-20T09:00:00+00:00", &env, &["telemetry", "send"]);
    assert_eq!(code, 0, "{out}{err}");
    let mut rows = Vec::new();
    for request in server.seen() {
        let body = request.body.unwrap();
        assert!(!body.to_string().contains(forbidden));
        for row in body["batch"].as_array().unwrap() {
            if row["event"] == event {
                rows.push(row["properties"].clone());
            }
        }
    }
    assert!(!rows.is_empty(), "no {event} sent: {out}");
    rows
}
