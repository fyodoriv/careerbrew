//! A skipped file must affect neither the version nor a fresh view build.
mod port_home;

use careerbrew_web::http::Request;
use careerbrew_web::server::{Outcome, State};
use port_home::{Home, BIN};
use serde_json::Value;

const CASE: &str = "cached_and_live_views_ignore_skipped_files";
const NOW: &str = "2026-10-19T09:00:00";

fn get(state: &State, path: &str) -> (Value, Option<String>) {
    let req = Request {
        method: "GET".into(),
        target: path.into(),
        headers: vec![
            ("Host".into(), "127.0.0.1:4173".into()),
            ("X-Careerbrew-Token".into(), "synthetic-token".into()),
        ],
        http09: false,
    };
    let Outcome::Answer(answer) = state.handle(&req, b"") else {
        panic!("{path} forwarded");
    };
    assert_eq!(answer.status, 200, "{path}");
    (
        serde_json::from_slice(&answer.body).unwrap(),
        answer.header("X-Careerbrew-Cache").map(str::to_owned),
    )
}

#[test]
fn cached_and_live_views_ignore_skipped_files() {
    const CHILD: &str = "CAREERBREW_TEST_VERSION_SIBLING";
    if std::env::var_os(CHILD).is_none() {
        let dir = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
        let front = dir.path().join("front");
        std::fs::hard_link(std::env::current_exe().unwrap(), &front).unwrap();
        std::fs::hard_link(BIN, dir.path().join("careerbrew-native")).unwrap();
        let out = std::process::Command::new(front)
            .args(["--exact", CASE, "--nocapture"])
            .env(CHILD, "1")
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(
            out.status.success() && stdout.contains("1 passed"),
            "{stdout}{}",
            String::from_utf8_lossy(&out.stderr)
        );
        return;
    }
    let home = Home::new(&[("settings.yaml", "timezone: Etc/UTC\n")]);
    let state = home.front(NOW);
    let paths = [
        "/api/today",
        "/api/week",
        "/api/focus",
        "/api/feed/asks",
        "/api/daylog",
        "/api/inbox",
        "/api/notifications",
        "/api/standup",
        "/api/work",
        "/api/work/projects",
        "/api/jobs/search",
        "/api/priority",
        "/api/agents",
        "/api/jobs",
        "/api/actions",
    ]
    .map(str::to_owned)
    .into_iter()
    .chain(
        careerbrew_web::plan_views::BLOCKS
            .into_iter()
            .chain(careerbrew_web::focus_views::BLOCKS)
            .map(|block| format!("/api/focus/{block}")),
    )
    .collect::<Vec<_>>();
    get(&state, "/api/daylog");
    let before: Vec<_> = paths.iter().map(|path| get(&state, path).0).collect();
    let version = get(&state, "/api/changes").0;
    get(&state, "/api/work");
    assert_eq!(get(&state, "/api/work").1.as_deref(), Some("hit"));
    for name in careerbrew_web::version::CHANGE_SKIP {
        home.write(&format!("day/{name}"), "{broken");
        home.write(&format!("work/{name}"), "{broken");
    }
    home.write("day/pm-shown-2026-10-19.json", "{broken");
    assert_eq!(get(&state, "/api/changes").0, version);
    assert_eq!(get(&state, "/api/work").1.as_deref(), Some("hit"));

    // A new server has no cached entry that could hide an accidental read.
    let fresh = home.front(NOW);
    for (path, expected) in paths.iter().zip(before) {
        assert_eq!(get(&fresh, path).0, expected, "{path}");
    }
}
