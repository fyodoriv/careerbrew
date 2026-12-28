//! rust-26: registry commands whose domain crate is merged and whose
//! end-to-end parity test passes (`crates/cbcli/tests/parity.rs`). Each one
//! calls the domain crate's own handler; this module only parses argv and
//! decides when to refuse.
//!
//! A run refuses with exit 64 (Python then runs the command) when:
//! - the argv is not the exact bare form of the command (any flag or extra
//!   argument),
//! - the data root cannot be resolved the way Python resolves it,
//! - a source of Python's `privacy.redact` terms could read differently
//!   here, or a printed text could redact differently (`say_terms`, `say`),
//!   or
//! - the domain handler returns an error (Python prints its own `error:`
//!   line and exit 2).
//!
//! Backup commands return a final status and never hand over after running.
use crate::{args, events, handover::refuse, registry::Registry, say, say_terms, Env, Outcome};
use careerbrew_vault::{
    restic,
    snapshots::{self, Backups},
    transfer::Context,
};
use std::path::Path;

/// The routed commands, as route-table keys. The parity test fails when a
/// `native` route in `config/native-routes.txt` is not listed here.
pub const COMMANDS: &[&str] = &[
    "machine.show",
    "plugin.list",
    "plugin.verify",
    "connectors.list",
    "data.status",
    "backup.verify",
];

/// `path` without its `.` steps, as `pathlib.Path` reads it.
fn without_dot_steps(path: &str) -> String {
    let kept: Vec<&str> = path.split('/').filter(|step| *step != ".").collect();
    match kept.join("/") {
        empty if empty.is_empty() && path.starts_with('/') => "/".to_owned(),
        empty if empty.is_empty() => ".".to_owned(),
        folded => folded,
    }
}

/// Python reads these variables through `pathlib`, so `/./` and a leading
/// `./` name the same folder there. Rewrite them in this process before
/// anything reads them. Call it in `main`, before a thread starts.
pub fn fold_dot_steps() {
    for key in ["HOME", "CAREERBREW_HOME", "CAREERBREW_KEY_FILE"] {
        if let Ok(value) = std::env::var(key) {
            if value.split('/').any(|step| step == ".") {
                std::env::set_var(key, without_dot_steps(&value));
            }
        }
    }
}

/// True when `pathlib.Path` prints `path` unchanged.
fn plain_path(path: &str) -> bool {
    !(path.contains("//")
        || path.contains("/./")
        || path.starts_with("./")
        || path.ends_with("/.")
        || (path.len() > 1 && path.ends_with('/'))
        || path == ".")
}

/// The route-table key an argv names, when it is one of `COMMANDS` in its
/// bare form (exactly two words, no flag).
pub fn command_of(args: &[String]) -> Option<&'static str> {
    if let Some(name) = backup_command(args) {
        return Some(name);
    }
    let [group, sub] = args else {
        return None;
    };
    let key = format!("{group}.{sub}");
    COMMANDS.iter().copied().find(|name| *name == key)
}

/// Runs a routed command, or returns None when `args` names none.
pub const BACKUP_WRITERS: &[&str] = &["backup.create", "backup.restore"];

const NO_BACKUP: &str = "no backup found (run `careerbrew backup create`)";

pub(crate) fn run(
    name: &'static str,
    rest: &[String],
    env: &Env,
    reg: &Registry,
) -> Option<Outcome> {
    if name.starts_with("backup.") {
        if rest.is_empty() && env.columns.as_deref() == Some("80") {
            let row = reg
                .rows
                .iter()
                .find(|row| row.get("name").and_then(|value| value.as_str()) == Some(name))?;
            if let Some(stderr) = args::missing_required(reg, row, name) {
                return Some(Outcome {
                    stdout: String::new(),
                    stderr,
                    code: 2,
                    emit_event: false,
                });
            }
        }
        let Some(files) = backup_files(name, rest) else {
            return Some(refuse(name, "arguments"));
        };
        return Some(run_backup(name, files, env));
    }
    let Some(root) = env.caps.data_root() else {
        return Some(refuse(name, "home"));
    };
    // The domain crates read the data root from `CAREERBREW_HOME`, as the
    // synthetic components do. `main` sets it from `Caps` before `run`.
    if std::env::var_os("CAREERBREW_HOME").as_deref() != Some(root.as_os_str()) {
        return Some(refuse(name, "home"));
    }
    let result = match name {
        "machine.show" => careerbrew_setup::cli::cmd_machine_show().map(|out| (out, 0)),
        "plugin.list" => careerbrew_setup::cli::cmd_plugin_list().map(|out| (out, 0)),
        "plugin.verify" => careerbrew_setup::cli::cmd_plugin_verify(),
        "connectors.list" => careerbrew_setup::cli::cmd_connectors_list().map(|out| (out, 0)),
        "data.status" => {
            // `data status` prints the key path. Python prints it through
            // `pathlib`, which folds `//`, `/./` and a trailing `/`; a path
            // in that form goes to Python.
            if ["HOME", "CAREERBREW_KEY_FILE"]
                .iter()
                .any(|key| std::env::var(key).is_ok_and(|value| !plain_path(&value)))
            {
                return Some(refuse(name, "home"));
            }
            let Ok(ctx) = careerbrew_vault::transfer::Context::from_env() else {
                return Some(refuse(name, "home"));
            };
            return Some(match ctx.cmd_data_status() {
                Ok(stdout) => said(name, &root, stdout, 0),
                Err(_) => refuse(name, "handler"),
            });
        }
        _ => return Some(refuse(name, "route")),
    };
    Some(match result {
        Ok((stdout, code)) => said(name, &root, stdout, code),
        Err(_) => refuse(name, "handler"),
    })
}

fn backup_command(args: &[String]) -> Option<&'static str> {
    let [group, verb, ..] = args else { return None };
    match (group.as_str(), verb.as_str()) {
        ("backup", "create") => Some("backup.create"),
        ("backup", "verify") => Some("backup.verify"),
        ("backup", "restore") => Some("backup.restore"),
        _ => None,
    }
}

fn backup_files<'a>(name: &str, rest: &'a [String]) -> Option<&'a [String]> {
    let files = if rest.first().is_some_and(|word| word == "--") {
        &rest[1..]
    } else if rest.iter().any(|word| word.starts_with('-')) {
        return None;
    } else {
        rest
    };
    matches!(
        (name, files.len()),
        ("backup.create", 0) | ("backup.verify", 0 | 1) | ("backup.restore", 2)
    )
    .then_some(files)
}

fn run_backup(name: &str, files: &[String], env: &Env) -> Outcome {
    fn failed(message: &str) -> Outcome {
        Outcome {
            stdout: format!("error: {message}\n"),
            stderr: String::new(),
            code: 2,
            emit_event: false,
        }
    }

    if !std::env::var_os("HOME").is_some_and(|home| Path::new(&home).is_absolute()) {
        return failed("set HOME to your absolute home folder before running backup");
    }
    // An old archive named by path needs no restic, so RESTIC_* settings cannot block it.
    let legacy = files
        .first()
        .is_some_and(|file| restic::reference(Path::new(file)).is_none());
    let restic_password = (!legacy).then_some("RESTIC_PASSWORD_FILE");
    for path in files.iter().map(std::ffi::OsString::from).chain(
        ["CAREERBREW_HOME", "CAREERBREW_KEY_FILE"]
            .into_iter()
            .chain(restic_password)
            .filter_map(std::env::var_os),
    ) {
        if let Err(error) = snapshots::validate_path(Path::new(&path)) {
            return failed(&error.message);
        }
    }

    if !legacy {
        if let Err(error) = snapshots::validate_repository_env() {
            return failed(&error.message);
        }
    }
    // The ordinary route creates the vault root. A failed backup preflight
    // must leave even a missing root untouched.
    let Some(root) = env.caps.home.as_ref() else {
        return failed("set CAREERBREW_HOME to the vault folder");
    };
    let Ok(context) = Context::from_env() else {
        return failed("set CAREERBREW_HOME to the vault folder");
    };
    if context.root != *root {
        return failed("set CAREERBREW_HOME to the vault folder");
    }
    let terms = if env.caps.via == "ui" {
        Vec::new()
    } else {
        let Some(terms) = say_terms(root) else {
            return failed("check the vault and plugin redaction settings before running backup");
        };
        terms
    };
    let redact = |text: &str| careerbrew_policy::outputs::redact(text, &terms);
    let Ok(policy) = careerbrew_setup::plugins::effective_policy() else {
        return failed("check the installed plugin policy before running backup");
    };
    let allowed = policy["backup_targets"].as_array().map(|items| {
        items
            .iter()
            .filter_map(|item| item.as_str().map(str::to_owned))
            .collect::<Vec<_>>()
    });
    let backup = Backups {
        context: &context,
        allowed: allowed.as_deref(),
    };
    if let Some(allowed) = &allowed {
        for path in allowed {
            if let Err(error) = snapshots::validate_path(Path::new(path)) {
                return failed(&error.message);
            }
        }
    }
    if files.is_empty() {
        if let Err(error) = context.configured_targets() {
            return failed(&redact(&error.message));
        }
    }
    let Ok(_signals) = snapshots::Signals::install() else {
        return failed("cannot install backup interruption handlers");
    };
    if let Err(error) = snapshots::sweep(&context.home) {
        return failed(&redact(&error.message));
    }
    let mut completed = String::new();
    let result = match (name, files) {
        ("backup.create", _) => backup
            .create(&mut completed)
            .map(|()| Some(std::mem::take(&mut completed))),
        ("backup.verify", _) => backup.verify(files.first().map(Path::new)),
        ("backup.restore", [file, dest]) => {
            backup.restore(Path::new(file), Path::new(dest)).map(Some)
        }
        _ => unreachable!(),
    };
    if snapshots::signal() != 0 {
        return Outcome {
            stdout: redact(&completed),
            stderr: interrupted_line(name, result.as_ref().err()),
            code: 128 + snapshots::signal(),
            emit_event: false,
        };
    }
    match result {
        Ok(output) => {
            let code = i32::from(output.is_none());
            Outcome {
                stdout: redact(&output.unwrap_or_else(|| format!("{NO_BACKUP}\n"))),
                stderr: String::new(),
                code,
                emit_event: true,
            }
        }
        Err(error) if error.class == "ResticMissing" => Outcome {
            stdout: String::new(),
            stderr: redact(&format!("error: {}\n", error.message)),
            code: 2,
            emit_event: false,
        },
        Err(error) => {
            if matches!(name, "backup.verify" | "backup.restore") {
                use careerbrew_vault::canon::Canon;
                let _ = careerbrew_feed::emit(
                    root,
                    "cli.error",
                    vec![
                        ("command", Canon::Str(name.into())),
                        ("error", Canon::Str(error.class.to_ascii_lowercase())),
                        ("via", Canon::Str(env.caps.via.into())),
                    ],
                );
            }
            let mut outcome = failed(&error.message);
            completed.push_str(&outcome.stdout);
            outcome.stdout = redact(&completed);
            outcome
        }
    }
}

/// The outcome of a handler that printed `stdout`, with each line redacted
/// as Python's `say` does. The terms are read after the handler, as in
/// Python, and not at all when nothing is printed.
fn said(name: &str, root: &std::path::Path, stdout: String, code: i32) -> Outcome {
    let stdout = if stdout.is_empty() {
        Some(stdout)
    } else {
        say_terms(root).and_then(|terms| say(stdout, &terms))
    };
    match stdout {
        Some(stdout) => Outcome {
            stdout,
            stderr: String::new(),
            code,
            emit_event: true,
        },
        None => refuse(name, "redaction"),
    }
}

/// Drops the test-only switches unless the data root this run resolves is a
/// marked test home (#1577). Called first in `main`.
pub fn drop_unmarked_switches() {
    let unset = std::env::var_os("CAREERBREW_HOME").is_none();
    let home = events::Caps::from_env(|key| std::env::var(key).ok())
        .home
        .or_else(|| {
            let repo = unset.then(crate::checkout).flatten()?;
            Some(std::path::PathBuf::from(repo).join("private"))
        });
    careerbrew_vault::test_home::drop_unmarked_switches(home.as_deref());
}

/// Sets `CAREERBREW_HOME` for a hidden entry (`linkedin-mcp`,
/// `__report-html`), which `main` starts before `export_home`: `caps.home`,
/// else the `private/` folder of the checkout, Python's default. False when
/// neither is known; a set `CAREERBREW_HOME` that cannot be read never falls
/// back.
pub fn export_entry_home(caps: &events::Caps) -> bool {
    let unset = std::env::var_os("CAREERBREW_HOME").is_none();
    let home = caps.home.clone().or_else(|| {
        let repo = unset.then(crate::checkout).flatten()?;
        Some(std::path::PathBuf::from(repo).join("private"))
    });
    let Some(home) = home else {
        return false;
    };
    // No thread has started.
    std::env::set_var("CAREERBREW_HOME", home);
    true
}

/// Sets `CAREERBREW_HOME` to the data root Python resolves (`~` expanded,
/// or the default `<repo>/private`) for a routed argv and for `actions`
/// (its text listing reads the redaction terms). Called once in `main`,
/// before any thread starts.
pub fn export_home(command: &str, caps: &events::Caps) {
    if command == "other" {
        return;
    }
    if let Some(home) = &caps.home {
        std::env::set_var("CAREERBREW_HOME", home);
    }
}

/// What an interrupted backup command says. A restore that knows it replaced
/// nothing says so. Any other stopped restore can have replaced files.
fn interrupted_line(
    command: &str,
    failure: Option<&careerbrew_vault::transfer::TransferError>,
) -> String {
    match failure {
        Some(failure) if failure.class == "KeyboardInterrupt" => {
            format!("error: {}\n", failure.message)
        }
        _ if command == "backup.restore" => {
            "error: restore interrupted; some or all files can be replaced already; run the restore again\n"
                .into()
        }
        _ => "error: backup interrupted\n".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::without_dot_steps;

    /// Each pair is what `str(pathlib.PurePosixPath(path))` prints, but for
    /// a doubled or trailing slash, which stays for the slash checks.
    #[test]
    fn dot_steps_fold_as_pathlib_folds_them() {
        for (path, folded) in [
            ("/x/./data", "/x/data"),
            ("./x", "x"),
            ("/x/.", "/x"),
            ("/.", "/"),
            ("./", "."),
            (".", "."),
            ("~/./data", "~/data"),
            ("//x/./y", "//x/y"),
            ("/x/./", "/x/"),
            ("/x/../y", "/x/../y"),
            ("/x/.config", "/x/.config"),
        ] {
            assert_eq!(without_dot_steps(path), folded, "{path}");
        }
    }
}
#[cfg(test)]
mod interrupted {
    use super::interrupted_line;
    use careerbrew_vault::transfer::TransferError;

    #[test]
    fn a_restore_that_replaced_nothing_says_so() {
        let said = TransferError::new(
            "KeyboardInterrupt",
            "restore interrupted; nothing was replaced; run the restore again",
        );
        assert_eq!(
            interrupted_line("backup.restore", Some(&said)),
            "error: restore interrupted; nothing was replaced; run the restore again\n"
        );
    }

    #[test]
    fn a_signal_after_the_last_check_says_files_can_be_replaced() {
        let other = TransferError::new("OSError", "could not read");
        for failure in [None, Some(&other)] {
            let restore = interrupted_line("backup.restore", failure);
            assert!(restore.contains("can be replaced already; run the restore again"));
            let create = interrupted_line("backup.create", failure);
            assert_eq!(create, "error: backup interrupted\n");
        }
    }
}
