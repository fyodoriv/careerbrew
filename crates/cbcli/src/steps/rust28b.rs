//! Native CLI handlers owned by `rust-28b` (see `steps/mod.rs`): commands
//! whose common path runs git, gh or pytest. Each handler serves only the
//! error lines Python prints before any subprocess output reaches the user,
//! and `day start --update-only` (`rust28b_start.rs`) for a home with no
//! plugin; every other case that reads git, a plugin or the network stays
//! Python.
use super::Ctx;
use crate::args::Parsed;

#[path = "rust28b_day.rs"]
pub(crate) mod day;
#[path = "rust28b_fix.rs"]
mod fix;
pub use fix::github_headers;
#[path = "rust28b_newuser.rs"]
mod newuser;
#[path = "rust28b_start.rs"]
pub(crate) mod start;
use crate::Outcome;

/// The route keys this module serves. Each one must be routed `native` in
/// `config/native-routes.txt` and have a parity case in
/// `crates/cbcli/tests/step_rust28b.rs`.
pub const COMMANDS: &[&str] = &["day.start", "machine.new-user"];

/// This module's entry in `super::STEPS`, collected by `build.rs`.
pub const STEP: super::Step = super::Step {
    id: "rust-28b",
    commands: COMMANDS,
    run,
};

/// Runs one of `COMMANDS`; None refuses (exit 64) and Python runs it.
pub fn run(name: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    match name {
        "day.start" => day_start(args, ctx),
        "machine.new-user" => machine_new_user(args, ctx),
        _ => None,
    }
}

/// `day start --fix --update-only`: Python's `_workday_fail` refuses the pair
/// before any refresh or repair, with exit 2 and a failed `cli.run` row.
/// `day start --update-only` alone runs natively (`rust28b_start.rs`), and so
/// does `--fix` when it changes nothing (`rust28b_fix.rs`) and the plain
/// day start in a plan home (`rust28b_day.rs`).
fn day_start(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let back = args.flag("go_back");
    let next = args.flag("take_next_version");
    if back || next {
        args.accept(&[
            "yes",
            "force",
            "go_on",
            "gate",
            "fix",
            "update_only",
            "json",
            "loaded_stamp",
        ]);
        if back == next
            || args.flag("fix")
            || args.flag("gate")
            || args.flag("force")
            || args.flag("go_on")
            || args.flag("update_only")
            || args.text("loaded_stamp").is_some()
        {
            return Some(start::work_hold::failure(
                args.flag("json"),
                "Use --go-back or --take-next-version alone.",
            ));
        }
        return start::update_only(args, ctx);
    }
    let stamped = args.text("loaded_stamp").is_some_and(|s| !s.is_empty());
    if (args.text("loaded_stamp").is_some() || args.flag("go_on"))
        && (!stamped
            || !args.flag("update_only")
            || !args.flag("json")
            || args.flag("fix")
            || args.flag("gate"))
    {
        args.accept(&[
            "yes",
            "force",
            "go_on",
            "gate",
            "fix",
            "update_only",
            "json",
        ]);
        return Some(crate::steps::rust16::fail(
            "Use --loaded-stamp with --update-only --json before --go-on.",
            "US-124",
        ));
    }
    if args.flag("gate") {
        args.accept(&["yes"]);
        if args.flag("fix") || args.flag("update_only") || args.flag("force") {
            return Some(Outcome {
                stdout: "error: run --gate alone (breaks US-102)\n".to_string(),
                stderr: String::new(),
                code: 2,
                emit_event: true,
            });
        }
        return ctx
            .refused_plugin("day.start")
            .or_else(|| day::gate(args, ctx));
    }
    if args.flag("force") && !args.flag("update_only") {
        args.accept(&["fix"]); // The command stops here.
        return Some(Outcome {
            stdout: "error: --force requires --update-only (breaks US-102)\n".to_string(),
            stderr: String::new(),
            code: 2,
            emit_event: true,
        });
    }
    if args.flag("update_only") && !args.flag("fix") {
        return start::update_only(args, ctx);
    }
    if args.flag("fix") && !args.flag("update_only") {
        return fix::fix(args, ctx);
    }
    if !args.flag("fix") && !args.flag("update_only") {
        // `--yes` confirms the repair of `--fix`. The web app sends it with every
        // confirmed action, so the plain run takes it and does nothing with it.
        args.accept(&["yes"]);
        return ctx
            .refused_plugin("day.start")
            .or_else(|| day::day_start(args, ctx));
    }
    Some(Outcome {
        stdout: "error: run source updates and connector repair separately (breaks US-102)\n"
            .to_string(),
        stderr: String::new(),
        code: 2,
        emit_event: true,
    })
}

/// `machine new-user` with no `--plugin` and no plugin lock file: Python's
/// `machine.new_user` raises `ValueError` before it writes anything. The
/// `git config` reads it makes first only fill values it never prints here.
/// With one company plugin, the usual run is native (`rust28b_newuser.rs`).
fn machine_new_user(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    // Check before any plugin work or hand-over. A refusal writes no event.
    let plan = if careerbrew_setup::machine::role().is_ok_and(|role| role == "corporate") {
        None
    } else {
        match super::rust07::corporate_transition(ctx)? {
            Ok(plan) => Some(plan),
            Err(message) => {
                let reason = ctx.say_terms().map_or_else(
                    || "cannot check personal files before switching roles".to_owned(),
                    |terms| careerbrew_policy::outputs::redact(&message, &terms),
                );
                return Some(super::recovery(&reason));
            }
        }
    };
    if !super::rust14::event_version_ok() {
        return None;
    }
    match std::fs::symlink_metadata(ctx.root.join("plugins.lock.json")) {
        Err(error)
            if error.kind() == std::io::ErrorKind::NotFound && args.text("plugin").is_none() => {}
        _ => return newuser::run(args, ctx, plan),
    }
    Some(super::rust14::cli_error(
        ctx,
        "machine.new-user",
        "valueerror",
        "install the company plugin first: careerbrew plugin add <its git URL or folder>",
    ))
}
