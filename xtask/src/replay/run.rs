//! The owned environment and the bounded run of one component phase.

use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;
use wait_timeout::ChildExt;

/// One phase may wait behind a paused `heavy-run`, so the cap is wide.
const CAP: Duration = Duration::from_secs(300);

pub(super) fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// Runs the command in its own process group. Returns the process id, the exit
/// code, stdout and stderr.
pub(super) fn execute(mut command: Command) -> Result<(u32, Option<i32>, String, String), String> {
    let mut stdout = tempfile::tempfile().map_err(|_| "cannot capture stdout")?;
    let mut stderr = tempfile::tempfile().map_err(|_| "cannot capture stderr")?;
    let clone = |file: &fs::File| file.try_clone().map_err(|_| "cannot capture output");
    let mut child = command
        .stdin(Stdio::null())
        .stdout(clone(&stdout)?)
        .stderr(clone(&stderr)?)
        .process_group(0)
        .spawn()
        .map_err(|_| "cannot start the candidate")?;
    let pid = child.id();
    let status = child
        .wait_timeout(CAP)
        .map_err(|_| "cannot wait for the candidate")?;
    let Some(status) = status else {
        // SAFETY: the child leads its own process group.
        unsafe { libc::killpg(pid as i32, libc::SIGKILL) };
        let _ = child.wait();
        return Err("the candidate timed out".into());
    };
    let read = |file: &mut fs::File| -> Result<String, String> {
        use std::io::Seek;
        file.rewind().map_err(|_| "cannot read the output")?;
        let mut text = String::new();
        file.read_to_string(&mut text)
            .map_err(|_| "cannot read the output")?;
        Ok(text)
    };
    Ok((pid, status.code(), read(&mut stdout)?, read(&mut stderr)?))
}

/// A fresh home with every folder the components read or write.
pub(super) fn owned_environment(
    root: &Path,
    owned: &Path,
) -> Result<BTreeMap<String, String>, String> {
    fs::create_dir(owned).map_err(|_| "cannot prepare the owned home")?;
    fs::set_permissions(owned, fs::Permissions::from_mode(0o700))
        .map_err(|_| "cannot protect the owned home")?;
    let mut environment = BTreeMap::new();
    for (name, suffix) in [
        ("HOME", "home"),
        ("CAREERBREW_HOME", "data"),
        ("TMPDIR", "tmp"),
        ("XDG_CONFIG_HOME", "config"),
        ("XDG_CACHE_HOME", "cache"),
        ("XDG_STATE_HOME", "state"),
        ("CAREERBREW_KEY_FILE", "keys/backup.key"),
        ("CAREERBREW_PAIR_KEY_FILE", "keys/pair.key"),
        ("CAREERBREW_COMMANDS_DIR", "commands"),
        ("CAREERBREW_BACKUP_DIRS", "backups"),
        ("CAREERBREW_CODEX_CONFIG", "no-codex.toml"),
        ("CAREERBREW_CLAUDE_CONFIG", "no-claude.json"),
    ] {
        environment.insert(
            name.to_owned(),
            owned.join(suffix).to_string_lossy().into_owned(),
        );
    }
    careerbrew_vault::test_home::marked(owned.join("data"));
    for folder in [
        "home", "data", "tmp", "config", "cache", "state", "keys", "commands", "backups",
    ] {
        fs::create_dir(owned.join(folder)).map_err(|_| "cannot prepare an owned folder")?;
        fs::set_permissions(owned.join(folder), fs::Permissions::from_mode(0o700))
            .map_err(|_| "cannot protect an owned folder")?;
    }
    for (key, value) in [
        ("CAREERBREW_EVENTS", "off"),
        ("CAREERBREW_NATIVE", "off"),
        ("CAREERBREW_LLM", "off"),
        ("CAREERBREW_NOTIFY", "off"),
        ("CAREERBREW_POSTHOG_KEY", ""),
        ("CAREERBREW_NOW", "2026-10-19T09:00:00"),
        ("PYTHONDONTWRITEBYTECODE", "1"),
        ("PYTHONHASHSEED", "0"),
        ("LC_ALL", "C"),
    ] {
        environment.insert(key.to_owned(), value.to_owned());
    }
    environment.insert(
        "CAREERBREW_HTTP_FIXTURES".into(),
        root.join("tests/fixtures/http")
            .to_string_lossy()
            .into_owned(),
    );
    Ok(environment)
}
