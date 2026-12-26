mod common;
#[allow(dead_code)]
#[path = "common/web.rs"]
mod web;

use common::{repo, with_env};
use serde_json::json;
use web::*;

#[test]
fn day_plan_from_the_web_app_while_the_views_warm() {
    let threads: Vec<_> = (0..8)
        .map(|_| {
            std::thread::spawn(|| {
                let mut failed = Vec::new();
                for _ in 0..40 {
                    let mut home = home("web_token_max_days: 36500\n");
                    let repo = repo();
                    with_env(&mut home, "CAREERBREW_NATIVE_REPO", repo.to_str().unwrap());
                    store(&home, TOKEN, &chrono::Utc::now().to_rfc3339());
                    let envs = [("CAREERBREW_NOTIFY", "off")];
                    let server = serve_with(&home, NOW.trim_end_matches("+00:00"), &envs);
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
    assert!(failed.is_empty(), "{} of 320: {:#?}", failed.len(), &failed[..failed.len().min(8)]);
}
