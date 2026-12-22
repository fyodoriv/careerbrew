//! Native CLI handlers owned by `rust-02` (see `steps/mod.rs`).
use super::Ctx;
use crate::args::Parsed;
use crate::Outcome;

/// The route keys this module serves. Each one must be routed `native` in
/// `config/native-routes.txt` and have a parity case in
/// `crates/cbcli/tests/step_rust02.rs`.
pub const COMMANDS: &[&str] = &["telemetry.send", "telemetry.record-install"];

/// This module's entry in `super::STEPS`, collected by `build.rs`.
pub const STEP: super::Step = super::Step {
    id: "rust-02",
    commands: COMMANDS,
    run,
};

/// Runs one of `COMMANDS`; None refuses (exit 64) and Python runs it.
/// Off switches and the PostHog role check can stop a send locally.
/// The Python transport handles every request that may leave the machine.
pub fn run(name: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    // Each command prints one `say` text. The terms are read first.
    let terms = ctx.say_terms()?;
    let why = env_off()?;
    let line = match name {
        // `telemetry.send()` returns `off` on `env_off()` first, before any
        // lock, file or network. `--dry-run` reads the queue: refuse.
        "telemetry.send" => {
            if args.flag("dry_run") || args.flag("json") {
                return None;
            }
            let reason = match why {
                Some(off) => off,
                None if super::rust24::posthog_destination("CAREERBREW_TELEMETRY_URL") => {
                    super::rust24::posthog_refusal(ctx)??
                }
                None => return None,
            };
            format!("nothing sent: {reason}\n")
        }
        // `record_install` returns None at once when a switch is set or
        // `CAREERBREW_EVENTS=off`.
        "telemetry.record-install" => {
            args.int("started")?;
            if !matches!(args.text("ok"), Some("true" | "false")) {
                return None;
            }
            if why.is_none() && ctx.env.caps.events_on {
                return None;
            }
            "install numbers not recorded (an off switch is set)\n".to_owned()
        }
        _ => return None,
    };
    let out = Outcome {
        stdout: line,
        stderr: String::new(),
        code: 0,
        emit_event: true,
    };
    super::said(out, &terms, super::Said::One)
}

/// `telemetry.env_off()`: Some(Some(why)) when a switch is set, Some(None)
/// when none is, and None (refuse) when a value is not plain ASCII, where
/// Python's `str.strip` may differ.
fn env_off() -> Option<Option<&'static str>> {
    let var = |key: &str| -> Option<Option<String>> {
        match std::env::var_os(key) {
            None => Some(None),
            Some(raw) => {
                let text = raw.into_string().ok()?;
                text.is_ascii().then_some(Some(text))
            }
        }
    };
    // ASCII whitespace as `str.strip` sees it, \x1c to \x1f included.
    let strip = |value: &String| -> String {
        value
            .trim_matches(|c: char| {
                c.is_ascii_whitespace() || c == '\x0b' || ('\x1c'..='\x1f').contains(&c)
            })
            .to_owned()
    };
    let dnt = var("DO_NOT_TRACK")?.map(|v| strip(&v));
    let tel = var("CAREERBREW_TELEMETRY")?.map(|v| strip(&v));
    if dnt.is_some_and(|v| !v.is_empty() && v != "0") {
        return Some(Some("DO_NOT_TRACK is set"));
    }
    if tel.as_deref() == Some("0") {
        return Some(Some("CAREERBREW_TELEMETRY=0 is set"));
    }
    if std::env::var_os("CI").is_some() {
        return Some(Some("CI is set"));
    }
    Some(None)
}
