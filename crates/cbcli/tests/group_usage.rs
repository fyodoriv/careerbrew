//! A group is a parent of another help page, even when its usage wraps.
mod common;

use careerbrew_cli::registry::Registry;
use std::process::Command;

#[test]
fn group_usage() {
    let registry = Registry::load().unwrap();
    let mut failures = Vec::new();
    for (name, _) in &registry.help {
        let prefix = format!("{name} ");
        if !name.is_empty()
            && !registry
                .help
                .iter()
                .any(|(child, _)| child.starts_with(&prefix))
        {
            continue;
        }
        for tail in [None, Some("bogus"), Some("--bogus")] {
            let args: Vec<_> = name.split_whitespace().chain(tail).collect();
            // No arguments at all starts the app.
            if args.is_empty() {
                continue;
            }
            let home = tempfile::tempdir().unwrap();
            let out = Command::new(common::BIN)
                .env_clear()
                .env("HOME", home.path())
                .env("CAREERBREW_HOME", home.path())
                .env("CAREERBREW_EVENTS", "off")
                .env("COLUMNS", "80")
                .args(&args)
                .output()
                .unwrap();
            if out.status.code() == Some(64) || (tail.is_some() && out.status.code() != Some(2)) {
                failures.push((args, out.status.code()));
            }
        }
    }
    assert!(failures.is_empty(), "{failures:?}");
}
