//! A synthetic home for the ported Python cases (#1812): the native binary and
//! the web front read it. No Python runs.
#![allow(dead_code)]
use careerbrew_vault::transfer::Context;
use careerbrew_web::http::Request;
use careerbrew_web::server::{Outcome, State};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command;

pub const BIN: &str = env!("CARGO_BIN_EXE_careerbrew-native");

pub struct Home {
    _dir: tempfile::TempDir,
    pub base: PathBuf,
    pub data: PathBuf,
}

/// The exit code, stdout and stderr.
pub type Ran = (i32, String, String);

impl Home {
    pub fn new(files: &[(&str, &str)]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().canonicalize().unwrap();
        let home = Self {
            data: base.join("data"),
            base,
            _dir: dir,
        };
        home.write(".plaintext", "");
        for (name, text) in files {
            home.write(name, text);
        }
        home
    }

    pub fn write(&self, name: &str, text: &str) {
        let path = self.data.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    pub fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.data.join(name)).unwrap()
    }

    pub fn run_with(&self, now: &str, envs: &[(&str, &str)], args: &[&str]) -> Ran {
        let out = Command::new(BIN)
            .args(args)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", &self.base)
            .env("TZ", "UTC")
            .env("CAREERBREW_HOME", &self.data)
            .env("CAREERBREW_KEY_FILE", self.base.join("backup.key"))
            .env("CAREERBREW_NOW", now)
            .env("CAREERBREW_MODEL_SERVERS", "")
            .env("DO_NOT_TRACK", "1")
            .envs(envs.iter().copied())
            .output()
            .unwrap();
        (
            out.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&out.stdout).into_owned(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    }

    pub fn run(&self, now: &str, args: &[&str]) -> Ran {
        self.run_with(now, &[], args)
    }

    /// Stdout of a command that must succeed.
    pub fn ok(&self, now: &str, args: &[&str]) -> String {
        let (code, out, err) = self.run(now, args);
        assert_eq!(code, 0, "{args:?}: {out}{err}");
        out
    }

    pub fn json(&self, now: &str, args: &[&str]) -> Value {
        serde_json::from_str(&self.ok(now, args)).unwrap()
    }

    /// The web front over this home. The variables are process-wide: a test
    /// binary that calls this has one test.
    pub fn front(&self, now: &str) -> State {
        let key = self.base.join("backup.key");
        for (name, value) in [
            ("HOME", self.base.as_os_str()),
            ("CAREERBREW_HOME", self.data.as_os_str()),
            ("CAREERBREW_KEY_FILE", key.as_os_str()),
            ("CAREERBREW_NOW", now.as_ref()),
            ("TZ", "UTC".as_ref()),
            ("DO_NOT_TRACK", "1".as_ref()),
            ("CAREERBREW_NATIVE_BIN", BIN.as_ref()),
        ] {
            std::env::set_var(name, value);
        }
        State::new(
            Context::from_env().unwrap(),
            4173,
            Some("synthetic-token".into()),
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../web/dist"),
        )
    }

    /// The status and body of a GET; None when the front hands it to Python.
    pub fn get(&self, now: &str, path: &str) -> Option<(u16, Value)> {
        let request = Request {
            method: "GET".into(),
            target: path.into(),
            headers: vec![
                ("Host".into(), "127.0.0.1:4173".into()),
                ("X-Careerbrew-Token".into(), "synthetic-token".into()),
            ],
            http09: false,
        };
        match self.front(now).handle(&request, b"") {
            Outcome::Answer(response) => {
                let body = serde_json::from_slice(&response.body).unwrap_or_default();
                Some((response.status, body))
            }
            Outcome::Forward(_) => None,
        }
    }
}

/// The values of `key` in each row.
pub fn column<'a>(rows: &'a Value, key: &str) -> Vec<&'a str> {
    let rows = rows.as_array().expect("a list");
    rows.iter().map(|row| row[key].as_str().unwrap()).collect()
}
