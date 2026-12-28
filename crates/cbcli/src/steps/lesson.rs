//! `day handoff add lessons <text> --skill <name>`: save a run lesson (#1205).
//! New in Rust, with no Python twin. A checkout that can push gets the line in
//! the skill's tracked `LESSONS.md`. A pull-only or corporate checkout gets it
//! in the private store, so it stays clean.

use super::rust16::{fail, out};
use super::{Ctx, Said};
use crate::Outcome;
use std::path::Path;

fn refuse(message: &str) -> (Outcome, Said) {
    (fail(message, "US-85"), Said::One)
}

/// Whether `git push` has somewhere to go. It looks at the address, not at your
/// rights there. Any doubt answers no.
fn can_push(repo: &Path) -> bool {
    let out = std::process::Command::new("git")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .arg("-C")
        .arg(repo)
        .args(["remote", "get-url", "--push", "origin"])
        .output();
    let Ok(out) = out else { return false };
    let url = String::from_utf8_lossy(&out.stdout);
    let url = url.trim();
    if !out.status.success() || url.is_empty() {
        return false;
    }
    // git reads a relative path from the checkout, not from the caller's folder.
    let relative = !url.contains("://")
        && !url.contains('@')
        && !url.starts_with('~')
        && Path::new(url).is_relative();
    if relative {
        repo.join(url).exists()
    } else {
        super::rust28a::pushable(url).unwrap_or(false)
    }
}

/// `text` with `line` as its last dated line: before the first `## ` section,
/// so a lesson never lands among the peer rules.
fn with_line(text: &str, line: &str) -> String {
    let at = text.find("\n## ").map_or(text.len(), |at| at + 1);
    let (head, tail) = text.split_at(at);
    let mut new = head.trim_end().to_owned();
    if !new.is_empty() {
        new.push('\n');
        if !new.lines().last().is_some_and(|l| l.starts_with("- ")) {
            new.push('\n');
        }
    }
    new.push_str(line);
    new.push('\n');
    if !tail.is_empty() {
        new.push('\n');
        new.push_str(tail);
    }
    new
}

pub(super) fn add(
    ctx: &Ctx,
    section: &str,
    text: &str,
    link: &str,
    skill: &str,
) -> Option<(Outcome, Said)> {
    if section != "lessons" {
        return Some(refuse("--skill goes with: day handoff add lessons <text>"));
    }
    let mut words = careerbrew_day::words(text).join(" ");
    if words.is_empty() {
        return Some(refuse("the lesson text is empty"));
    }
    if !link.is_empty() {
        words = format!("{words} ({link})");
    }
    let name = skill.strip_prefix("careerbrew-").unwrap_or(skill);
    let tracked = format!("skills/careerbrew-{name}/LESSONS.md");
    let repo = super::unowned::repo_root()?;
    let plain = !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    if !plain || !repo.join(&tracked).is_file() {
        return Some(refuse(
            "unknown skill; name one with a LESSONS.md, like work-day",
        ));
    }
    super::rust16::pin_clock(ctx.root.as_path())?;
    let line = format!("- {}: {words}", careerbrew_workday::today());
    let shared = careerbrew_setup::machine::role().is_ok_and(|role| role == "personal");
    if shared && can_push(&repo) {
        let path = repo.join(&tracked);
        let saved = careerbrew_vault::lock::acquire_parent(&path).and_then(|_lock| {
            let old = std::fs::read_to_string(&path)?;
            if old.lines().any(|l| l == line) {
                return Ok(());
            }
            // A temp file and a rename: a failed write keeps the old lessons.
            careerbrew_vault::atomic::write_bytes(&path, with_line(&old, &line).as_bytes())
        });
        if saved.is_err() {
            return Some(refuse("could not write the skill's lessons file"));
        }
        let said = format!("lesson added to {tracked}; submit it by pull request\n");
        return Some((out(said, 0), Said::One));
    }
    let context = careerbrew_vault::transfer::Context::from_env().ok()?;
    let store = context.store();
    let path = ctx.root.join("lessons").join(format!("{name}.md"));
    let saved = careerbrew_vault::lock::acquire_parent(&path)
        .ok()
        .and_then(|_lock| {
            let old = store
                .read_text(&path, Some(""), true)
                .ok()?
                .unwrap_or_default();
            if old.lines().any(|l| l == line) {
                return Some(());
            }
            store.write_text(&path, &with_line(&old, &line)).ok()?;
            Some(())
        });
    if saved.is_none() {
        return Some(refuse("could not save the lesson in the private store"));
    }
    let said = format!(
        "this checkout is pull-only or corporate, so the lesson is in your private store: {}\nread or edit it with: careerbrew data edit lessons/{name}.md\n",
        path.display()
    );
    Some((out(said, 0), Said::One))
}
