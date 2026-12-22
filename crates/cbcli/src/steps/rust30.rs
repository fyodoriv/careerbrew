//! Native CLI handlers owned by `rust-30`: `work growth [--json]`, the growth
//! report of a `grow` goal (US-133).
//!
//! The report is read-only. A terminal shows task titles; an agent sees ids,
//! areas and counts. With a plugin that grants business data, the handler
//! refuses and Python prints the report.
use super::{said, Ctx, Said};
use crate::args::Parsed;
use crate::render::py_string;
use crate::Outcome;
use careerbrew_projects::{growth, python_float};
use careerbrew_vault::canon::Canon;

/// The route keys this module serves. Each one must be routed `native` in
/// `config/native-routes.txt` and have a parity case in
/// `crates/cbcli/tests/step_rust30.rs`.
pub const COMMANDS: &[&str] = &["work.growth"];

/// This module's entry in `super::STEPS`, collected by `build.rs`.
pub const STEP: super::Step = super::Step {
    id: "rust-30",
    commands: COMMANDS,
    run,
};

/// Python's `json.dumps(value)` for the report.
pub(super) fn dumps(value: &Canon, out: &mut String) -> Option<()> {
    match value {
        Canon::Null => out.push_str("null"),
        Canon::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Canon::Int(n) => out.push_str(&n.to_string()),
        Canon::Float(f) => out.push_str(&python_float(*f)),
        Canon::Str(text) => py_string(text, out),
        Canon::List(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                dumps(item, out)?;
            }
            out.push(']');
        }
        Canon::Map(pairs) => {
            out.push('{');
            for (i, (key, item)) in pairs.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                dumps(key, out)?;
                out.push_str(": ");
                dumps(item, out)?;
            }
            out.push('}');
        }
        _ => return None,
    }
    Some(())
}

/// The growth report as it stands now.
pub(super) fn report(ctx: &Ctx, repo: &std::path::Path, show: bool) -> Option<Canon> {
    let now = careerbrew_teacher::now_local(&ctx.root);
    let ranked = || careerbrew_career::ranking::open_ids(&ctx.root, now);
    growth::report(&ctx.root, repo, now, show, &ranked).ok()?
}

/// Runs one of `COMMANDS`; None refuses (exit 64) and Python runs it.
pub fn run(name: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    if name != "work.growth" || ctx.plugins_grant_business() {
        return None;
    }
    // `--propose` writes a task and an inbox item: Python does that.
    if args.flag("propose") {
        return None;
    }
    let terms = ctx.say_terms()?;
    let repo = super::unowned::repo_root()?;
    let report = report(ctx, &repo, ctx.terminal())?;
    let json = args.flag("json");
    let mut stdout = String::new();
    if json {
        dumps(&report, &mut stdout)?;
    } else {
        stdout = growth::screen(&report);
    }
    stdout.push('\n');
    let outcome = Outcome {
        stdout,
        stderr: String::new(),
        code: 0,
        emit_event: true,
    };
    if json {
        Some(outcome)
    } else {
        said(outcome, &terms, Said::One)
    }
}
