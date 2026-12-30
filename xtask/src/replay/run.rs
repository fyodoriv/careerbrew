//! The owned environment and the bounded run of one component phase.

use serde_json::Value;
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

/// The test-home mark (#1577) that `owned_environment` puts beside its data
/// root. No recording holds it. A mark anywhere else, and anything but an
/// empty regular file, stays in the written tree and is compared.
pub(super) fn harness_mark(owned: &Path, path: &Path) -> bool {
    path == owned.join(".data.careerbrew-test-owner")
        && path
            .symlink_metadata()
            .is_ok_and(|found| found.is_file() && found.len() == 0)
}

/// Intentional difference (#3234): a native writer holds these locks at its
/// data root while it publishes. The recorded Python tree had none. Only an
/// empty regular file is left out, so a record under such a name still differs.
/// `day loop run` holds its own file, not the `day` folder (#3298).
pub(super) fn publication_lock(owned: &Path, path: &Path) -> bool {
    let named = [
        careerbrew_vault::lock::MODE_LOCK,
        "work/.events.jsonl.lock",
        "work/feed/.events.jsonl.lock",
        "work/agents/.events.jsonl.lock",
        "day/watch.run.lock",
    ]
    .iter()
    .any(|name| {
        let depth = Path::new(name).components().count();
        path.ends_with(name)
            && path
                .ancestors()
                .nth(depth)
                .is_some_and(|root| root.starts_with(owned) && root.ends_with("data"))
    });
    // The recordings of other phases hold the feed folder's own lock.
    let feed = owned.join("data/rust17-workload/pm-sent-receipts/data/work/feed/.lock");
    (named || path == feed)
        && path
            .symlink_metadata()
            .is_ok_and(|found| found.is_file() && found.len() == 0)
}

/// The folder of the recheck marks (#41): the native program marks each command
/// that was saved on this machine, and the recording predates the marks. The
/// folder is left out only while it holds nothing but empty mark files.
pub(super) fn recheck_marks(owned: &Path, path: &Path) -> bool {
    let entries = |folder: &Path| {
        let real = folder.symlink_metadata().is_ok_and(|found| found.is_dir());
        real.then(|| {
            fs::read_dir(folder)
                .ok()?
                .collect::<Result<Vec<_>, _>>()
                .ok()
        })
        .flatten()
        .filter(|found| !found.is_empty())
    };
    let mark = |entry: &fs::DirEntry| {
        let name = entry.file_name();
        let name = name.as_encoded_bytes();
        name.len() == 64
            && name.iter().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
            && entry
                .path()
                .symlink_metadata()
                .is_ok_and(|found| found.is_file() && found.len() == 0)
    };
    path == owned.join("state/careerbrew")
        && entries(path).is_some_and(|found| found.len() == 1 && found[0].file_name() == "rechecks")
        && entries(&path.join("rechecks")).is_some_and(|found| found.iter().all(mark))
}

/// The save times of exercise drafts (#3037): the recording predates the file.
/// It is left out only in the two teacher data roots, and only while it is
/// sealed with that root's key and holds one time with a zone for each exercise.
pub(super) fn draft_times(owned: &Path, path: &Path) -> bool {
    let time = |value: &Value| {
        let text = value.as_str().unwrap_or_default();
        careerbrew_vault::clock::aware_at(text).is_some()
    };
    ["flow", "drafts"].iter().any(|home| {
        let home = owned.join("data/rust21-workload").join(home);
        let times = || {
            let sealed = fs::read(path).ok()?;
            let key = fs::read_to_string(home.join("keys/backup.key")).ok()?;
            let plain = careerbrew_vault::open(Some(key.trim()), &sealed).ok()?;
            let times: Value = serde_json::from_slice(&plain).ok()?;
            sealed
                .starts_with(careerbrew_vault::MAGIC)
                .then(|| times.as_object().cloned())
                .flatten()
        };
        path == home.join("data/teach/draft-times.json")
            && path.symlink_metadata().is_ok_and(|found| found.is_file())
            && times().is_some_and(|times| !times.is_empty() && times.values().all(time))
    })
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

#[cfg(test)]
mod tests {
    use super::{draft_times, harness_mark, publication_lock, recheck_marks};
    use std::fs;

    #[test]
    fn only_the_empty_mark_of_the_owned_data_root_is_left_out() {
        let dir = tempfile::tempdir().unwrap();
        let owned = dir.path();
        let mark = owned.join(".data.careerbrew-test-owner");
        assert!(!harness_mark(owned, &mark), "a missing file");
        for other in [
            ".records.careerbrew-test-owner",
            "data/.data.careerbrew-test-owner",
            "data.careerbrew-test-owner",
            "extra",
        ] {
            let path = owned.join(other);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, "").unwrap();
            assert!(!harness_mark(owned, &path), "{other}");
        }
        fs::write(&mark, "x").unwrap();
        assert!(!harness_mark(owned, &mark), "a filled file");
        fs::remove_file(&mark).unwrap();
        std::os::unix::fs::symlink(owned.join("extra"), &mark).unwrap();
        assert!(!harness_mark(owned, &mark), "a link");
        fs::remove_file(&mark).unwrap();
        fs::write(&mark, "").unwrap();
        assert!(harness_mark(owned, &mark));
    }

    #[test]
    fn only_empty_publication_locks_of_a_data_root_are_left_out() {
        let dir = tempfile::tempdir().unwrap();
        let owned = dir.path();
        let put = |name: &str, text: &str| {
            let path = owned.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, text).unwrap();
            path
        };
        for name in [
            "data/.encryption.lock",
            "data/rust14-workload/a/data/.encryption.lock",
            "data/rust07-workload/a/data/work/.events.jsonl.lock",
            "data/rust14-workload/a/data/work/feed/.events.jsonl.lock",
            "data/rust10-workload/a/data/work/agents/.events.jsonl.lock",
            "data/rust16-workload/loop-pass/data/day/watch.run.lock",
            "data/rust17-workload/pm-sent-receipts/data/work/feed/.lock",
        ] {
            let path = put(name, "");
            assert!(publication_lock(owned, &path), "{name}");
            fs::write(&path, "x").unwrap();
            assert!(!publication_lock(owned, &path), "filled {name}");
            fs::remove_file(&path).unwrap();
            assert!(!publication_lock(owned, &path), "missing {name}");
            std::os::unix::fs::symlink(owned, &path).unwrap();
            assert!(!publication_lock(owned, &path), "link {name}");
        }
        for name in [
            "home/.encryption.lock",
            "data/work/.encryption.lock",
            "data/day/.events.jsonl.lock",
            "home/work/feed/.events.jsonl.lock",
            "home/day/watch.run.lock",
            "data/rust14-workload/live-cycle/data/work/feed/.lock",
        ] {
            assert!(!publication_lock(owned, &put(name, "")), "{name}");
        }
    }

    #[test]
    fn only_a_folder_of_empty_recheck_marks_is_left_out() {
        let dir = tempfile::tempdir().unwrap();
        let owned = dir.path();
        let state = owned.join("state/careerbrew");
        let marks = state.join("rechecks");
        assert!(!recheck_marks(owned, &state), "a missing folder");
        fs::create_dir_all(&marks).unwrap();
        assert!(!recheck_marks(owned, &state), "no mark");
        let mark = marks.join("0a".repeat(32));
        fs::write(&mark, "").unwrap();
        assert!(recheck_marks(owned, &state));
        assert!(!recheck_marks(owned, &marks), "another folder");
        for (other, text) in [
            (marks.join("extra"), ""),
            (marks.join("3D".repeat(32)), ""),
            (marks.join("1b".repeat(32)), "x"),
            (state.join("extra"), ""),
        ] {
            fs::write(&other, text).unwrap();
            assert!(!recheck_marks(owned, &state), "{}", other.display());
            fs::remove_file(&other).unwrap();
        }
        let link = marks.join("2c".repeat(32));
        std::os::unix::fs::symlink(&mark, &link).unwrap();
        assert!(!recheck_marks(owned, &state), "a link");
        fs::remove_file(&link).unwrap();
        assert!(recheck_marks(owned, &state));
    }

    #[test]
    fn only_a_file_of_draft_times_is_left_out() {
        const KEY: &str = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=";
        const OTHER_KEY: &str = "AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE=";
        let seal = |key: &str, text: &str| careerbrew_vault::seal(key, text.as_bytes()).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let owned = dir.path();
        let good = r#"{"py-1":"2026-09-01T10:00:00+00:00"}"#;
        for home in ["flow", "drafts"] {
            let home = owned.join("data/rust21-workload").join(home);
            let file = home.join("data/teach/draft-times.json");
            assert!(!draft_times(owned, &file), "a missing file");
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::create_dir_all(home.join("keys")).unwrap();
            fs::write(&file, seal(KEY, good)).unwrap();
            assert!(!draft_times(owned, &file), "no key");
            fs::write(home.join("keys/backup.key"), KEY).unwrap();
            for bad in [
                "",
                "{}",
                "[]",
                r#"{"py-1":"def f(): pass"}"#,
                r#"{"py-1":"2026-09-01T10:00:00"}"#,
                r#"{"py-1":"2026-09-01T10:00:00+00:00","py-2":{}}"#,
            ] {
                fs::write(&file, seal(KEY, bad)).unwrap();
                assert!(!draft_times(owned, &file), "{bad}");
            }
            fs::write(&file, good).unwrap();
            assert!(!draft_times(owned, &file), "a plain file");
            fs::write(&file, seal(OTHER_KEY, good)).unwrap();
            assert!(!draft_times(owned, &file), "another key");
            fs::write(&file, seal(KEY, good)).unwrap();
            assert!(draft_times(owned, &file));
            let other = file.with_file_name("drafts.json");
            fs::write(&other, seal(KEY, good)).unwrap();
            assert!(!draft_times(owned, &other), "another file");
            fs::remove_file(&file).unwrap();
            std::os::unix::fs::symlink(&other, &file).unwrap();
            assert!(!draft_times(owned, &file), "a link");
        }
        let other = owned.join("data/teach/draft-times.json");
        fs::create_dir_all(other.parent().unwrap()).unwrap();
        fs::write(&other, seal(KEY, good)).unwrap();
        assert!(!draft_times(owned, &other), "another folder");
    }
}
