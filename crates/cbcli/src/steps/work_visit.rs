//! First visit and daily local display for /work. Only the day survives the call.
use super::{rust31, work_measure, Ctx};
use careerbrew_workday as data;
use serde_json::Value;
use std::io::{IsTerminal, Write};
use std::process::{Command, Stdio};

const DATE: &str = "work/visit-date.json";

// Query item metadata only. Never fetch the password to check its presence.
fn present(key: &str) -> Option<bool> {
    careerbrew_sources::transport::check_backend("keychain").ok()?;
    let user = ["LOGNAME", "USER", "LNAME", "USERNAME"]
        .iter()
        .find_map(|name| std::env::var(name).ok().filter(|value| !value.is_empty()))?;
    let status = Command::new("security")
        .args(["find-generic-password", "-s", key, "-a", &user])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .ok()?;
    match status.code()? {
        0 => Some(true),
        44 => Some(false),
        _ => None,
    }
}

pub(super) fn retired(words: &str) -> bool {
    words
        .split_whitespace()
        .find(|s| *s != "--force")
        .is_some_and(|s| {
            matches!(
                s.trim_matches(['.', ',', ';', ':', '!', '?'])
                    .to_ascii_lowercase()
                    .as_str(),
                "setup" | "corporate" | "corporate-setup"
            )
        })
}

/// Only ask on confirmed absence. A locked or forbidden store is not a missing key.
pub fn question(config: &Value, present: impl Fn(&str) -> Option<bool>) -> Option<String> {
    for connector in config["connectors"].as_array()? {
        let Some(key) = connector["token"]
            .as_str()
            .and_then(|s| s.strip_prefix("keychain:"))
        else {
            continue;
        };
        if !key.is_empty()
            && !key.starts_with('-')
            && key
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
            && present(key) == Some(false)
        {
            return Some(format!("Can you run `careerbrew secret set {key}` in your terminal and type the token there?"));
        }
    }
    None
}

fn claim(ctx: &Ctx) -> Option<bool> {
    let today = Value::String(careerbrew_teacher::today(&ctx.root).to_string());
    let path = ctx.root.join(DATE);
    let _lock = careerbrew_vault::lock::acquire_parent(&path).ok()?;
    if !super::regular_or_missing(&path) {
        return None;
    }
    if data::read_json(&ctx.root, DATE, Value::Null).ok()? == today {
        return Some(false);
    }
    data::write_json(&ctx.root, DATE, &today).ok()?;
    Some(true)
}

pub fn daily(
    role: &str,
    claim: impl FnOnce() -> Option<bool>,
    mut check: impl FnMut(&'static str) -> Option<String>,
) -> Option<String> {
    if role != "corporate" {
        return None;
    }
    match claim() {
        Some(false) => return None,
        None => return Some("Daily checks unavailable. Check the local visit date.\n".into()),
        Some(true) => {}
    }
    let mut screen = String::new();
    for name in [
        "work tokens",
        "metrics field --handovers",
        "plugin list",
        "work measure",
    ] {
        match check(name) {
            None => screen.push_str(&format!("careerbrew {name} failed\n")),
            Some(text) if name == "plugin list" => {
                let count = text
                    .lines()
                    .filter(|s| s.starts_with("python form:"))
                    .count();
                screen.push_str(&format!(
                    "careerbrew plugin list: {count} parts still need Python\n"
                ));
            }
            Some(text) => screen.push_str(&format!("careerbrew {name}\n{}\n", text.trim_end())),
        }
    }
    screen.push_str("Only you decide if a result may leave this machine.\n");
    Some(screen)
}

// Invoke the native readers without the CLI event or handover writers.
fn read(ctx: &Ctx, name: &str) -> Option<String> {
    let out = match name {
        "work tokens" => {
            let args = crate::args::parse(ctx.reg, "work.tokens", &[])?;
            rust31::run("work.tokens", &args, ctx)?
        }
        "metrics field --handovers" => crate::handover::report(ctx.env),
        "plugin list" => return careerbrew_setup::cli::cmd_plugin_list().ok(),
        "work measure" => work_measure::screen(ctx)?,
        _ => return None,
    };
    (out.code == 0).then_some(out.stdout)
}

fn show(text: &str) -> bool {
    // Never send results down the agent's output pipe, even on failure.
    #[cfg(target_os = "macos")]
    if !std::io::stdout().is_terminal() || !std::io::stdin().is_terminal() {
        // A desktop agent may have no terminal. Pass only data over stdin,
        // never as program text, arguments or a notification saved in history.
        let Ok(mut dialog) = Command::new("/usr/bin/osascript")
            .args(["-e", r#"use framework "Foundation"
use scripting additions
set bytesRead to current application's NSFileHandle's fileHandleWithStandardInput()'s readDataToEndOfFile()
set messageText to current application's NSString's alloc()'s initWithData:bytesRead encoding:4
display dialog (messageText as text) with title "Daily work checks" buttons {"OK"} default button 1 giving up after 120"#])
            .stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null())
            .spawn() else { return false; };
        let sent = dialog
            .stdin
            .take()
            .is_some_and(|mut pipe| pipe.write_all(text.as_bytes()).is_ok());
        // The brief must not wait for the owner to dismiss the display.
        std::thread::spawn(move || {
            let _ = dialog.wait();
        });
        return sent;
    }
    if let Ok(mut tty) = std::fs::OpenOptions::new().write(true).open("/dev/tty") {
        if tty.is_terminal() {
            return tty.write_all(text.as_bytes()).is_ok();
        }
    }
    false
}

pub(super) fn start(ctx: &Ctx, terms: &[String]) -> String {
    let mut lines = String::new();
    if retired(&std::env::var("CAREERBREW_WORK_ARGS").unwrap_or_default()) {
        lines.push_str("`/work` does the setup itself.\n");
    }
    let role = careerbrew_setup::machine::role().unwrap_or_default();
    if role != "corporate" {
        return lines;
    }
    if let Ok(config) = data::read_yaml(&ctx.root, "work/connectors.yaml", Value::Null) {
        if let Some(ask) = question(&config, present) {
            lines.push_str(&ask);
            lines.push('\n');
        }
    }
    if let Some(screen) = daily(&role, || claim(ctx), |name| read(ctx, name)) {
        let mut safe = careerbrew_policy::outputs::redact(&screen, terms);
        safe.retain(|c| !c.is_control() || matches!(c, '\n' | '\t'));
        if !show(&safe) {
            lines.push_str("Local screen unavailable. Continue work.\n");
        }
    }
    lines
}
