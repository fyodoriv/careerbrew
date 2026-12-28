//! `careerbrew-sponsors-count` (#2245): the number a sponsors bet's measure
//! command prints, as `careerbrew.indie.sponsors_count_command` does it.
use careerbrew_cli::events;
use std::io::Read;
use std::process::{Command, Stdio};
use std::time::Duration;
use wait_timeout::ChildExt;

const QUERY: &str = "{ viewer { sponsorshipsAsMaintainer(first: 1, activeOnly: true, includePrivate: true) { totalCount } } }";

/// GitHub's reply: the saved `gh` login, or the recorded fixture.
fn reply() -> Option<serde_json::Value> {
    if let Some(fixtures) =
        std::env::var_os("CAREERBREW_HTTP_FIXTURES").filter(|value| !value.is_empty())
    {
        let file = std::path::Path::new(&fixtures).join("api.github.com/graphql.json");
        return serde_json::from_slice(&std::fs::read(file).ok()?).ok();
    }
    let mut child = Command::new("gh")
        .args(["api", "--hostname", "github.com", "graphql", "-f"])
        .arg(format!("query={QUERY}"))
        // The saved github.com account, also when a job supplies its own token.
        .env_remove("GH_TOKEN")
        .env_remove("GITHUB_TOKEN")
        .env("GH_PROMPT_DISABLED", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut pipe = child.stdout.take()?;
    let (send, receive) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut out = Vec::new();
        let _ = pipe.read_to_end(&mut out);
        let _ = send.send(out);
    });
    let Ok(Some(status)) = child.wait_timeout(Duration::from_secs(30)) else {
        let _ = child.kill();
        let _ = child.wait();
        return None;
    };
    let out = receive.recv_timeout(Duration::from_secs(5)).ok()?;
    status
        .success()
        .then(|| serde_json::from_slice(&out).ok())?
}

fn count() -> Option<u64> {
    let allowed = careerbrew_sources::allowed_hosts().ok()?;
    if !careerbrew_sources::http::host_allowed("api.github.com", allowed.as_deref()) {
        return None;
    }
    let reply = reply()?;
    let errors = &reply["errors"];
    if !(errors.is_null() || errors.as_array().is_some_and(Vec::is_empty)) {
        return None;
    }
    reply["data"]["viewer"]["sponsorshipsAsMaintainer"]["totalCount"].as_u64()
}

fn main() {
    careerbrew_cli::routed::drop_unmarked_switches();
    let caps = events::Caps::from_env(|key| std::env::var(key).ok());
    careerbrew_cli::routed::export_entry_home(&caps);
    let role = careerbrew_setup::machine::role();
    if role
        .as_deref()
        .is_ok_and(|role| careerbrew_setup::machine::guard_decision("indie", role).is_some())
    {
        eprintln!("Sponsors measurement requires a personal machine.");
        std::process::exit(1);
    }
    // An unreadable machine file asks GitHub nothing.
    match role.ok().and_then(|_| count()) {
        Some(count) => println!("{count}"),
        None => {
            eprintln!("Sponsors count unavailable. Check gh auth status for github.com.");
            std::process::exit(1);
        }
    }
}
