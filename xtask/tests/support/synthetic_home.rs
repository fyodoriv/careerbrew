//! Isolate child processes without changing the test runner's environment.
use std::{
    ffi::OsStr,
    fs,
    os::unix::fs::symlink,
    path::{Path, PathBuf},
    process::Command,
};

pub fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("tests/fixtures")
}

fn copy_tree(source: &Path, target: &Path) {
    fs::create_dir_all(target).unwrap();
    for item in fs::read_dir(source).unwrap() {
        let item = item.unwrap();
        let dest = target.join(item.file_name());
        if item.file_type().unwrap().is_dir() {
            copy_tree(&item.path(), &dest);
        } else if item.file_type().unwrap().is_file() {
            fs::copy(item.path(), dest).unwrap();
        }
    }
}

struct Guard {
    path: PathBuf,
    before: Option<Vec<u8>>,
}

impl Guard {
    fn capture(path: PathBuf) -> Self {
        let before = match fs::read(&path) {
            Ok(bytes) => Some(bytes),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
            Err(err) => panic!("cannot check pyvenv.cfg: {err}"),
        };
        Self { path, before }
    }

    fn check(&self) -> Result<(), &'static str> {
        let Some(before) = &self.before else {
            return Ok(());
        };
        match fs::read(&self.path) {
            Ok(after) if before == &after => Ok(()),
            Ok(_) => {
                Err("pyvenv.cfg changed during the unit run (fix: uv sync --locked --reinstall)")
            }
            Err(_) => Err(
                "pyvenv.cfg was removed during the unit run (fix: uv sync --locked --reinstall)",
            ),
        }
    }
}

pub struct Home(tempfile::TempDir, Guard);

impl Drop for Home {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            self.1.check().unwrap();
        }
    }
}

#[test]
fn venv_change_and_removal() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("pyvenv.cfg");
    let absent = Guard::capture(path.clone());
    assert!(absent.check().is_ok());
    fs::write(&path, "home = /opt/python/bin\n").unwrap();
    assert!(absent.check().is_ok());
    let guard = Guard::capture(path.clone());
    assert!(guard.check().is_ok());
    fs::write(&path, "home = /tmp/temporary-test-home/bin\n").unwrap();
    let changed = guard.check().unwrap_err();
    assert!(changed.contains("pyvenv.cfg changed during the unit run"));
    assert!(changed.contains("uv sync --locked --reinstall"));
    fs::remove_file(path).unwrap();
    let removed = guard.check().unwrap_err();
    assert!(removed.contains("removed"));
    assert!(removed.contains("uv sync --locked --reinstall"));
}

impl Home {
    pub fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let bin = tmp.path().join("bin");
        fs::create_dir(&bin).unwrap();
        fs::create_dir(tmp.path().join("client")).unwrap();
        for tool in [
            "agentbrew",
            "careerbrew-fixture-tickets",
            "fake-stt",
            "alerter",
            "terminal-notifier",
            "fake-upstream",
        ] {
            symlink(env!("CARGO_BIN_EXE_synthetic-fixture"), bin.join(tool)).unwrap();
        }
        Self(
            tmp,
            Guard::capture(
                Path::new(env!("CARGO_MANIFEST_DIR"))
                    .parent()
                    .unwrap()
                    .join(".venv/pyvenv.cfg"),
            ),
        )
    }
    pub fn path(&self) -> &Path {
        self.0.path()
    }
    pub fn command(&self, program: impl AsRef<OsStr>) -> Command {
        let root = self.path();
        let mut cmd = Command::new(program);
        cmd.env_clear()
            .current_dir(root)
            .env("PATH", format!("{}/bin:/usr/bin:/bin", root.display()))
            .env("TZ", "Etc/GMT+4")
            .env("UV_PYTHON_DOWNLOADS", "never")
            .env("CAREERBREW_EVENTS", "off")
            .env("CAREERBREW_EXTRA_KNOWLEDGE", "0")
            .env("CAREERBREW_POSTHOG_KEY", "")
            .env("CAREERBREW_POSTHOG_PERSONAL_KEY", "")
            .env("CAREERBREW_TELEMETRY_URL", "http://127.0.0.1:9")
            .env("CAREERBREW_LLM", "off")
            .env("CAREERBREW_EXERCISES", fixtures().join("exercises"));
        for (key, path) in [
            ("HOME", "client"),
            ("XDG_STATE_HOME", "state"),
            ("CAREERBREW_HOME", "data"),
            ("CAREERBREW_COMMANDS_DIR", "commands"),
            ("CAREERBREW_CODEX_CONFIG", "no-codex.toml"),
            ("CAREERBREW_CLAUDE_CONFIG", "no-claude.json"),
            ("CAREERBREW_KEY_FILE", "key/backup.key"),
            ("CAREERBREW_PAIR_KEY_FILE", "key/pair.key"),
            ("CAREERBREW_BACKUP_DIRS", "backups"),
            ("CAREERBREW_PUBLIC_CARDS", "public-cards"),
            ("FAKE_NOTIFIER_LOG", "notify.log"),
            ("FAKE_LINKEDIN_LOG", "peer.log"),
        ] {
            cmd.env(key, root.join(path));
        }
        cmd
    }
    pub fn job_home(&self) -> PathBuf {
        let data = self.path().join("data");
        fs::create_dir_all(data.join("jobs")).unwrap();
        copy_tree(&fixtures().join("career-ops"), &data.join("career-ops"));
        fs::write(data.join("profile.yaml"),"name: CANARY-PERSON-7Q\nemployer: CANARY-EMPLOYER-3X\ncurrent_level: 3\ntarget_salary: 180000\nremote_preference: remote\nskills: {python: 4, typescript: 3, sql: 3}\nwant_to_learn: [llm, rust]\n").unwrap();
        data
    }
    pub fn plugin(&self) -> PathBuf {
        let dir = self.path().join("plugin-acme");
        copy_tree(&fixtures().join("plugin-acme"), &dir);
        dir
    }
}
