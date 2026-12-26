mod common;
#[allow(dead_code)]
#[path = "common/web.rs"]
mod web;

use common::{repo, with_env};
use serde_json::json;
use web::*;

#[test]
fn day_plan_from_the_web_app_while_the_views_warm() {
    let threads: Vec<_> = (0..16u64)
        .map(|t| {
            std::thread::spawn(move || {
                let mut failed = Vec::new();
                for i in 0..120u64 {
                    let mut home = home("");
                    let dist = home.home.join("checkout/web/dist");
                    with_env(&mut home, "CAREERBREW_WEB_DIST", dist.to_str().unwrap());
                    let repo = repo();
                    with_env(&mut home, "CAREERBREW_NATIVE_REPO", repo.to_str().unwrap());
                    store(&home, TOKEN, &chrono::Utc::now().to_rfc3339());
                    std::fs::write(home.data.join("settings.yaml"), "timezone: Etc/UTC\n").unwrap();
                    let fixtures = repo.join("tests/fixtures/http");
                    let commands = home.home.join("commands");
                    let envs = [
                        ("CAREERBREW_HTTP_FIXTURES", fixtures.to_str().unwrap()),
                        ("CAREERBREW_NOTIFY", "off"),
                        ("CAREERBREW_COMMANDS_DIR", commands.to_str().unwrap()),
                        ("BROWSER", "/bin/false"),
                    ];
                    let server = serve_with(&home, NOW.trim_end_matches("+00:00"), &envs);
                    std::thread::sleep(std::time::Duration::from_millis((i * 16 + t) % 400));
                    let body = json!({"values": {}}).to_string();
                    let reply = ask_within(&server, 60, "POST", "/api/actions/day.plan", &[token(TOKEN)], &body);
                    if reply.status != 200 {
                        let data = home.data.display().to_string();
                        let trace = std::fs::read_to_string("/tmp/cb-trace.log").unwrap_or_default();
                        let lines: Vec<&str> = trace
                            .lines()
                            .filter_map(|line| line.strip_prefix(&data))
                            .collect();
                        let mut files = Vec::new();
                        common::walk(&home.data, &home.data, &mut files);
                        failed.push(format!("{} trace={lines:?} files={files:?}", reply.status));
                    }
                }
                failed
            })
        })
        .collect();
    let failed: Vec<String> = threads.into_iter().flat_map(|t| t.join().unwrap()).collect();
    assert!(failed.is_empty(), "{} of 1920: {:#?}", failed.len(), &failed[..failed.len().min(8)]);
}
