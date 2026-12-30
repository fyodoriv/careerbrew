//! How a careerbrew program starts, and its content-free `cli.run` row in
//! `<data root>/logs/events.jsonl`, the row Python's `events.emit` writes
//! after `careerbrew actions`. `careerbrew-native` (as `events`) and
//! `careerbrew-scan` share it. It never sends telemetry
//! (docs/decisions/0010-native-pilot-hooks.md): the next command sends the
//! queue.
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

pub use careerbrew_vault::events::project_version as version;

/// What the binary may touch, built from the environment only.
pub struct Caps {
    /// The data root, or None when it cannot be resolved the way Python
    /// does (an empty `CAREERBREW_HOME`, `~user`, or an unset home with no
    /// `CAREERBREW_NATIVE_REPO`).
    pub home: Option<PathBuf>,
    /// False when `CAREERBREW_EVENTS=off`.
    pub events_on: bool,
    /// `agent` when an agent host's variable is set, else `cli`.
    pub via: &'static str,
}

impl Caps {
    pub fn from_env(get: impl Fn(&str) -> Option<String>) -> Caps {
        let home = match get("CAREERBREW_HOME") {
            // Python raises on an empty value; exit 64 lets it do so.
            Some(value) if value.trim().is_empty() => None,
            Some(value) => expand_user(&value, get("HOME")).map(PathBuf::from),
            // Python's default is `<repo>/private`, with the repo found from
            // its own package. The console script passes that repo in
            // `CAREERBREW_NATIVE_REPO`; a run without it goes to Python, as a
            // folder fixed at build time could be another checkout.
            None => get("CAREERBREW_NATIVE_REPO")
                .filter(|repo| repo.starts_with('/'))
                .map(|repo| PathBuf::from(repo).join("private")),
        }
        // As `pathlib` spells it: a repeated or trailing `/` and a `.` part
        // go away, and two leading slashes stay. macOS ends `TMPDIR` with
        // `/`, so a folder under it can hold `//`, which some steps refuse.
        .map(|home| PathBuf::from(crate::scan::pathlib_str(&home.to_string_lossy())));
        let agent = ["CLAUDECODE", "CODEX_SANDBOX"]
            .iter()
            .any(|key| get(key).is_some_and(|value| !value.is_empty()));
        Caps {
            home,
            events_on: get("CAREERBREW_EVENTS").as_deref() != Some("off"),
            // The web front's Actions run (rust-29m) is `ui`, as Python's
            // `ran_via` is under `OWNER_UI`.
            via: if get("CAREERBREW_NATIVE_VIA").as_deref() == Some("ui") {
                "ui"
            } else if agent {
                "agent"
            } else {
                "cli"
            },
        }
    }

    /// Python's `paths.data_root()`: create the root and make it 0700.
    pub fn data_root(&self) -> Option<PathBuf> {
        let root = self.home.clone()?;
        std::fs::create_dir_all(&root).ok()?;
        let _ = std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700));
        Some(root)
    }
}

/// Python's `posixpath.expanduser` for `~` and `~/...`. `~user` and a
/// missing `HOME` return None: Python reads the password database there.
pub fn expand_user(path: &str, home: Option<String>) -> Option<String> {
    if !path.starts_with('~') {
        return Some(path.to_owned());
    }
    let rest = &path[1..];
    if !(rest.is_empty() || rest.starts_with('/')) {
        return None;
    }
    let home = home?;
    let joined = format!("{}{rest}", home.trim_end_matches('/'));
    Some(if joined.is_empty() {
        "/".to_owned()
    } else {
        joined
    })
}

/// True for `~<this account's name>`, which Python expands and this reader
/// does not: not another user's home.
pub fn own_shorthand(path: &str) -> bool {
    let name = path
        .strip_prefix('~')
        .and_then(|rest| rest.split('/').next());
    careerbrew_vault::keyfile::current_user().is_some_and(|(own, _)| name == Some(own.as_str()))
}

/// `%Y-%m-%dT%H:%M:%SZ` in UTC for seconds since the epoch.
pub fn stamp(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rest = secs % 86_400;
    // Howard Hinnant's civil_from_days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

/// The row, keys sorted as `json.dumps(sort_keys=True)` sorts them.
pub fn row(ts: &str, ms: u64, version: &str, via: &str) -> String {
    command_row("actions", true, ts, ms, version, via)
}

/// The `cli.run` row for one command (`machine.show`), with `status` `ok`
/// for exit 0 and `fail` otherwise, as `cli.main` writes it. `command` is
/// a fixed registry id, so it needs no escaping.
pub fn command_row(command: &str, ok: bool, ts: &str, ms: u64, version: &str, via: &str) -> String {
    let mut out = String::from("{\"command\": ");
    word(command, &mut out);
    out.push_str(", \"event\": \"cli.run\", \"ms\": ");
    out.push_str(&ms.to_string());
    out.push_str(if ok {
        ", \"status\": \"ok\", \"ts\": "
    } else {
        ", \"status\": \"fail\", \"ts\": "
    });
    word(ts, &mut out);
    out.push_str(", \"v\": ");
    word(version, &mut out);
    out.push_str(", \"via\": ");
    word(via, &mut out);
    out.push_str("}\n");
    out
}

/// `json.dumps` of a fixed word: each value of the row is plain ASCII.
fn word(text: &str, out: &mut String) {
    out.push_str(&serde_json::Value::from(text).to_string());
}

/// Appends the row when events are on. Errors are ignored: the command's
/// output is already written, as Python's would be.
pub fn emit(caps: &Caps, ms: u64) {
    emit_command(caps, "actions", true, ms);
}

/// The name `cli.main` logs: `cmd.sub` with at most two words, so
/// `work.live.stop` is logged as `work.live`.
pub fn python_name(command: &str) -> &str {
    match command.match_indices('.').nth(1) {
        Some((at, _)) => &command[..at],
        None => command,
    }
}

static RAN: AtomicBool = AtomicBool::new(false);

/// Notes that this run reached the point where `cli.main` writes its
/// `cli.run` row: Python makes the daily telemetry send right after it.
/// Call it beside every `cli.run` row that `emit_command` does not write.
pub fn ran() {
    RAN.store(true, Ordering::Relaxed);
}

/// True once a `cli.run` row was due, with events on or off.
pub fn did_run() -> bool {
    RAN.load(Ordering::Relaxed)
}

/// `emit` for a routed command (`crate::routed`).
pub fn emit_command(caps: &Caps, command: &str, ok: bool, ms: u64) {
    ran();
    if !caps.events_on {
        return;
    }
    let Some(root) = caps.data_root() else {
        return;
    };
    let logs = root.join("logs");
    if std::fs::create_dir_all(&logs).is_err() {
        return;
    }
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let line = command_row(
        python_name(command),
        ok,
        &stamp(secs),
        ms,
        version(),
        caps.via,
    );
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(logs.join("events.jsonl"))
    {
        let _ = file.write_all(line.as_bytes());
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

fn without_dot_steps(path: &str) -> String {
    let kept: Vec<&str> = path.split('/').filter(|step| *step != ".").collect();
    match kept.join("/") {
        empty if empty.is_empty() && path.starts_with('/') => "/".to_owned(),
        empty if empty.is_empty() => ".".to_owned(),
        folded => folded,
    }
}

/// Drops the test-only switches unless the data root this run resolves is a
/// marked test home (#1577). Called first in `main`.
pub fn drop_unmarked_switches() {
    let unset = std::env::var_os("CAREERBREW_HOME").is_none();
    let home = Caps::from_env(|key| std::env::var(key).ok())
        .home
        .or_else(|| {
            let repo = unset.then(checkout).flatten()?;
            Some(std::path::PathBuf::from(repo).join("private"))
        });
    careerbrew_vault::test_home::drop_unmarked_switches(home.as_deref());
}

/// Resolve the launcher checkout, or a binary still in its Cargo target tree.
/// A copied binary must never report the build machine's checkout or the cwd.
pub fn checkout() -> Option<String> {
    let root = match std::env::var_os("CAREERBREW_NATIVE_REPO") {
        Some(value) => {
            let path = std::path::PathBuf::from(value);
            if !path.is_absolute() {
                return None;
            }
            path.canonicalize().ok()?
        }
        None => careerbrew_vault::checkout::around_program()?,
    };
    if !careerbrew_vault::checkout::is_checkout(&root) {
        return None;
    }
    root.into_os_string().into_string().ok()
}

#[cfg(test)]
mod dot_tests {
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
mod name_tests {
    use super::python_name;

    #[test]
    fn a_three_word_command_is_logged_with_its_first_two_words() {
        assert_eq!(python_name("work.live.stop"), "work.live");
        assert_eq!(python_name("day.question.close"), "day.question");
        assert_eq!(python_name("config.unset"), "config.unset");
        assert_eq!(python_name("init"), "init");
    }
}
