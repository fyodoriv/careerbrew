//! Native CLI handlers owned by `rust-28b` (see `steps/mod.rs`): commands
//! whose common path runs git, gh or pytest. Each handler serves only the
//! error lines Python prints before any subprocess output reaches the user;
//! every case that reads git, a plugin or the network stays Python.
use super::Ctx;
use crate::args::Parsed;
use crate::Outcome;

/// The route keys this module serves. Each one must be routed `native` in
/// `config/native-routes.txt` and have a parity case in
/// `crates/cbcli/tests/step_rust28b.rs`.
pub const COMMANDS: &[&str] = &["day.start", "machine.new-user"];

/// Runs one of `COMMANDS`; None refuses (exit 64) and Python runs it.
pub fn run(name: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    match name {
        "day.start" => day_start(args),
        "machine.new-user" => machine_new_user(args, ctx),
        _ => None,
    }
}

/// `day start --fix --update-only`: Python's `_workday_fail` refuses the pair
/// before any refresh or repair, with exit 2 and a failed `cli.run` row.
fn day_start(args: &Parsed) -> Option<Outcome> {
    if !(args.flag("fix") && args.flag("update_only")) {
        return None;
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
fn machine_new_user(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    if args.text("plugin").is_some() || !super::rust14::event_version_ok() {
        return None;
    }
    match std::fs::symlink_metadata(ctx.root.join("plugins.lock.json")) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        _ => return None,
    }
    Some(super::rust14::cli_error(
        ctx,
        "machine.new-user",
        "valueerror",
        "install the company plugin first: careerbrew plugin add <its git URL or folder>",
    ))
}
