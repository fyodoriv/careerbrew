//! A signed plugin release through the native binary. Proves the asserts of
//! tests/unit/test_plugin_releases.py::test_signed_release_lifecycle, with
//! test-owned Git settings, identity and signing keys.
#![cfg(unix)]
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
}

impl Fixture {
    fn command(&self, dir: &Path, program: &str) -> Command {
        let mut command = Command::new(program);
        command
            .env_clear()
            .current_dir(dir)
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", self.root.join("home"))
            .env("GIT_CONFIG_GLOBAL", self.root.join("gitconfig"))
            .env("GIT_CONFIG_NOSYSTEM", "1");
        command
    }

    fn tool(&self, dir: &Path, program: &str, args: &[&str]) {
        let out = self.command(dir, program).args(args).output().unwrap();
        assert!(out.status.success(), "{program} {args:?}: {out:?}");
    }

    fn git(&self, args: &[&str]) {
        self.tool(&self.root.join("repo"), "git", args);
    }

    fn key(&self, name: &str) -> String {
        let key = self.root.join(name).display().to_string();
        let args = ["-q", "-t", "ed25519", "-N", "", "-C", "fixture", "-f", &key];
        self.tool(&self.root, "ssh-keygen", &args);
        key
    }

    /// A repo with signed v1 and v2, an unsigned tag and another signer's tag.
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        for folder in ["repo", "home", "records"] {
            fs::create_dir(root.join(folder)).unwrap();
        }
        fs::write(root.join("records/.plaintext"), "").unwrap();
        fs::write(root.join("records/settings.yaml"), "timezone: Etc/UTC\n").unwrap();
        let f = Self { _dir: dir, root };
        let trusted = f.key("trusted");
        let other = f.key("other");
        let public = fs::read_to_string(format!("{trusted}.pub")).unwrap();
        fs::write(f.root.join("allowed_signers"), format!("fixture {public}")).unwrap();
        f.git(&["init", "-q", "--template="]);
        f.git(&["config", "user.name", "fixture"]);
        f.git(&["config", "user.email", "fixture@example.invalid"]);
        f.git(&["config", "gpg.format", "ssh"]);
        f.git(&["config", "user.signingKey", &trusted]);
        let manifest = f.root.join("repo/careerbrew-plugin.yaml");
        fs::write(&manifest, "name: demo\nversion: '1'\n").unwrap();
        f.git(&["add", "careerbrew-plugin.yaml"]);
        f.git(&["commit", "-q", "-m", "first fixture"]);
        f.git(&["tag", "-s", "v1", "-m", "first release"]);
        fs::write(&manifest, "name: demo\nversion: '2'\n").unwrap();
        f.git(&["commit", "-q", "-am", "second fixture"]);
        f.git(&["tag", "-s", "v2", "-m", "second release"]);
        f.git(&["tag", "-a", "unsigned", "-m", "unsigned release"]);
        let signing = format!("user.signingKey={other}");
        f.git(&["-c", &signing, "tag", "-s", "other", "-m", "other signer"]);
        f
    }

    fn run(&self, args: &[&str]) -> Output {
        self.command(&self.root, env!("CARGO_BIN_EXE_careerbrew-native"))
            .env("CAREERBREW_HOME", self.root.join("records"))
            .env("CAREERBREW_KEY_FILE", self.root.join("backup.key"))
            .env("CAREERBREW_COMMANDS_DIR", self.root.join("commands"))
            .env("CAREERBREW_EVENTS", "off")
            .env("DO_NOT_TRACK", "1")
            .env("TZ", "UTC")
            .args(args)
            .output()
            .unwrap()
    }

    fn ok(&self, args: &[&str]) -> String {
        let out = self.run(args);
        assert_eq!(out.status.code(), Some(0), "{args:?}: {out:?}");
        String::from_utf8(out.stdout).unwrap()
    }

    fn install(&self, tag: &str) -> Output {
        let source = format!("file://{}@{tag}", self.root.join("repo").display());
        let signers = self.root.join("allowed_signers").display().to_string();
        self.run(&["plugin", "add", &source, "--signer", &signers])
    }

    /// The installed version, from the installed copy's manifest.
    fn version(&self) -> String {
        let manifest = self
            .root
            .join("records/plugins/demo/careerbrew-plugin.yaml");
        let text = fs::read_to_string(manifest).unwrap();
        let line = text.lines().find_map(|line| line.strip_prefix("version:"));
        line.unwrap().trim().trim_matches('\'').to_owned()
    }

    /// The lock record and the installed version.
    fn record(&self) -> (Vec<u8>, String) {
        let lock = fs::read(self.root.join("records/plugins.lock.json")).unwrap();
        (lock, self.version())
    }
}

#[test]
fn update_checks_settings_before_replacing_the_release() {
    let f = Fixture::new();
    assert!(f.install("v1").status.success());
    fs::write(
        f.root.join("repo/careerbrew-plugin.yaml"),
        "name: demo\nversion: '3'\nsettings_defaults: {target_level: staff}\n",
    )
    .unwrap();
    f.git(&["commit", "-q", "-am", "new defaults"]);
    f.git(&["tag", "-s", "v3", "-m", "third release"]);
    let settings = f.root.join("records/settings.yaml");
    let text = "timezone: Etc/UTC\n\t\n";
    fs::write(&settings, text).unwrap();
    let before = f.record();
    let out = f.run(&["plugin", "update", "demo", "v3"]);
    assert_eq!(out.status.code(), Some(2), "{out:?}");
    assert!(String::from_utf8(out.stdout)
        .unwrap()
        .contains("settings.yaml line 2 has a tab"));
    assert_eq!(f.record(), before);
    assert_eq!(fs::read_to_string(settings).unwrap(), text);
}

#[test]
fn signed_release_lifecycle() {
    let f = Fixture::new();
    let added = f.install("v1");
    assert_eq!(added.status.code(), Some(0), "{added:?}");
    assert_eq!(f.version(), "1");
    let listed = f.ok(&["plugin", "list"]);
    assert!(listed.contains("v1"), "{listed}");
    let before = f.record();
    for tag in ["unsigned", "other"] {
        let refused = f.install(tag);
        assert_ne!(refused.status.code(), Some(0), "{tag}: {refused:?}");
        // 64 is "the native binary does not serve this", not a refusal.
        assert_ne!(refused.status.code(), Some(64), "{tag}: {refused:?}");
        let said = [refused.stdout, refused.stderr].concat();
        let said = String::from_utf8(said).unwrap();
        assert!(said.contains("fix:"), "{tag}: {said}");
        assert_eq!(f.record(), before, "{tag}");
    }
    f.ok(&["plugin", "refresh"]);
    assert_eq!(f.version(), "1");
    f.ok(&["plugin", "update", "demo", "v2"]);
    assert_eq!(f.version(), "2");
}
