//! One clean snapshot per home. Only the fixture tools run with a system PATH.
use crate::common::{self, Home};
use careerbrew_vault::{store::Store, synthetic::key_for_data};
use std::fs::{self, File};
use std::io::{self, IsTerminal};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;
use wait_timeout::ChildExt;

const BLOCK: &str = r#"#!/bin/sh
printf 'blocked Python\n' > "${0%/*}/attempt"
exit 97
"#;

pub fn snapshot(plugin: bool) -> Home {
    let dir = tempfile::tempdir().unwrap();
    let live = dir.path().join("live");
    let bin = dir.path().join("bin");
    fs::create_dir(&bin).unwrap();
    // Checkup scans tracked sources via Git. Keep its transport local.
    std::os::unix::fs::symlink("/usr/bin/git", bin.join("git")).unwrap();
    for tool in ["python", "python3", "python3.12", "uv"] {
        let file = bin.join(tool);
        fs::write(&file, BLOCK).unwrap();
        fs::set_permissions(file, fs::Permissions::from_mode(0o700)).unwrap();
    }
    let home = Home {
        home: live.join("home"),
        data: live.join("records"),
        key: live.join("home/key").to_str().unwrap().to_owned(),
        path: bin.to_str().unwrap().to_owned(),
        env: Vec::new(),
        aliases: Vec::new(),
        console_bin: common::BIN.into(),
        fixture: format!("census/{plugin}"),
        _dir: dir,
    };
    fs::create_dir_all(&home.home).unwrap();
    // Some setup commands resolve examples, ladders and the plugin version
    // against cwd. Supply those tracked inputs without letting a mutating
    // test command write to the checkout.
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let files = Command::new("/usr/bin/git")
        .current_dir(&root)
        .args([
            "ls-files",
            "--",
            "pyproject.toml",
            "profile/examples",
            "knowledge/ladders",
        ])
        .output()
        .unwrap();
    assert!(files.status.success());
    for name in String::from_utf8(files.stdout).unwrap().lines() {
        let target = home.home.join(name);
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        fs::copy(root.join(name), target).unwrap();
    }
    assert_eq!(
        run(
            &home,
            Command::new(common::BIN).arg("init"),
            "init",
            if plugin { "plugin" } else { "init" }
        ),
        "ok"
    );
    assert!(home.data.join("profile.yaml").is_file());
    fs::write(home.home.join("sample"), "synthetic\n").unwrap();
    if plugin {
        install(&home);
    }
    common::copy_tree(&live, &live.with_file_name("snap"));
    home
}

// Mirror the signed release fixture in test_plugin_releases.py. The signed
// installer itself still needs Python. Use the native folder installer on
// the verified release and fill in the release fields from _fetch_release.
fn install(h: &Home) {
    let dir = h._dir.path();
    let repo = dir.join("plugin");
    fs::create_dir(&repo).unwrap();
    let tool = |name: &str, args: &[&str]| {
        let out = Command::new(Path::new("/usr/bin").join(name))
            .args(args)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", dir)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("LC_ALL", "C")
            .current_dir(&repo)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "signed fixture failed: {name} {}",
            args[0]
        );
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    };
    let git = |args: &[&str]| tool("git", args);
    tool(
        "ssh-keygen",
        &[
            "-q", "-t", "ed25519", "-N", "", "-C", "fixture", "-f", "../key",
        ],
    );
    let signer = dir.join("signers");
    fs::write(
        &signer,
        format!(
            "fixture {}",
            fs::read_to_string(dir.join("key.pub")).unwrap()
        ),
    )
    .unwrap();
    git(&["init", "-q"]);
    git(&["config", "user.name", "fixture"]);
    git(&["config", "user.email", "fixture@example.invalid"]);
    git(&["config", "gpg.format", "ssh"]);
    git(&[
        "config",
        "user.signingKey",
        dir.join("key").to_str().unwrap(),
    ]);
    git(&[
        "config",
        "gpg.ssh.allowedSignersFile",
        signer.to_str().unwrap(),
    ]);
    fs::write(
        repo.join("careerbrew-plugin.yaml"),
        "name: demo\nversion: '1'\nsensitive_terms: terms.txt\n",
    )
    .unwrap();
    fs::write(
        repo.join("terms.txt"),
        concat!("census-test-", "term-1237\n"),
    )
    .unwrap();
    git(&["add", "careerbrew-plugin.yaml", "terms.txt"]);
    git(&["commit", "-qm", "test: create fixture"]);
    git(&["tag", "-s", "v1", "-m", "test release"]);
    git(&["verify-tag", "v1"]);
    let oid = git(&["rev-parse", "v1"]);
    let fingerprint = tool("ssh-keygen", &["-lf", "../key.pub"]);
    git(&["checkout", "--detach", &oid]);
    assert_eq!(
        run(
            h,
            Command::new(common::BIN).args(["plugin", "add"]).arg(&repo),
            "plugin.add",
            "plugin"
        ),
        "ok",
        "cannot initialize plugin home"
    );
    let keys = |create| key_for_data(&h.data, Path::new(&h.key), create);
    let store = Store::new(&h.data, true, &keys);
    let path = h.data.join("plugins.lock.json");
    let mut lock: serde_json::Value =
        serde_json::from_str(&store.read_text(&path, None, false).unwrap().unwrap()).unwrap();
    let entry = &mut lock["plugins"]["demo"];
    assert_eq!(
        entry["tree_sha256"],
        careerbrew_setup::plugins::tree_hash(&h.data.join("plugins/demo")).unwrap()
    );
    entry["tag"] = "v1".into();
    entry["tag_oid"] = oid.into();
    entry["signer"] = signer.to_str().unwrap().into();
    entry["signer_fingerprint"] = fingerprint.split_whitespace().nth(1).unwrap().into();
    entry["source"] = format!("file://{}", repo.display()).into();
    entry["local_path"] = serde_json::Value::Null;
    store.write_text(&path, &lock.to_string()).unwrap();
}

fn terminal() -> (File, File) {
    let (mut master, mut slave) = (-1, -1);
    // SAFETY: both output pointers are valid, the optional inputs may be null.
    let rc = unsafe {
        libc::openpty(
            &mut master,
            &mut slave,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    assert_eq!(rc, 0, "{}", io::Error::last_os_error());
    // SAFETY: openpty returned two new descriptors, each owned once here.
    let pair = unsafe { (File::from_raw_fd(master), File::from_raw_fd(slave)) };
    for file in [&pair.0, &pair.1] {
        // SAFETY: file owns this descriptor throughout the call.
        assert_eq!(
            unsafe { libc::fcntl(file.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC) },
            0
        );
    }
    assert!(pair.1.is_terminal());
    pair
}

pub fn run(h: &Home, cmd: &mut Command, name: &str, kind: &str) -> &'static str {
    let bin = Path::new(&h.path);
    let marker = bin.join("attempt");
    common::base(cmd, h);
    cmd.current_dir(&h.home)
        .env_remove("CAREERBREW_POSTHOG_PERSONAL_KEY")
        .env("GIT_ALLOW_PROTOCOL", "file")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("CAREERBREW_NOW", "2026-12-03T10:00:00")
        // Most users are not in UTC. A command that runs in Rust only in UTC
        // still needs Python, on every machine that takes this census.
        .env("TZ", "America/New_York")
        .env("CAREERBREW_NATIVE_PYTHON", bin.join("python"))
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::null());
    let drain = (kind == "tty").then(|| {
        let (mut master, slave) = terminal();
        cmd.stdout(slave);
        std::thread::spawn(move || {
            // Linux ends a PTY with EIO. No output leaves the process.
            let _ = io::copy(&mut master, &mut io::sink());
        })
    });
    let mut child = cmd.spawn().unwrap();
    cmd.stdout(Stdio::null());
    // A suspended worker must not spend the whole child budget during
    // one queue pause. Wait for the same process in bounded intervals.
    let status = (0..30).find_map(|_| child.wait_timeout(Duration::from_secs(1)).unwrap());
    if status.is_none() {
        let _ = child.kill();
        child.wait().unwrap();
    }
    if let Some(thread) = drain {
        thread.join().unwrap();
    }
    let status = status.unwrap_or_else(|| panic!("timeout running {name} in {kind}"));
    if marker.exists() {
        fs::remove_file(marker).unwrap();
        return "python-exec";
    }
    match status.code() {
        Some(careerbrew_cli::UNSUPPORTED) => "exit-64",
        Some(0) => "ok",
        Some(2) => "exit-2",
        Some(1..=63) => "native-error",
        Some(97) => panic!("Python trap failed for {name} in {kind}"),
        _ => panic!("unexpected exit for {name} in {kind}: {status:?}"),
    }
}

/// `day watch on`, then the loop's first turn: the loop runs on after the
/// command returns, so its Python starts are read once that turn ended.
/// The loop is stopped before the next home.
pub fn watcher(h: &Home, kind: &str) -> &'static str {
    let on = ["day", "watch", "on", "--interval", "1"];
    let reason = run(h, Command::new(common::BIN).args(on), "watcher", kind);
    if reason != "ok" && reason != "python-exec" {
        return reason;
    }
    let status = || {
        let mut cmd = Command::new(common::BIN);
        common::base(&mut cmd, h);
        let out = cmd.args(["day", "watch", "status"]).output().unwrap();
        String::from_utf8(out.stdout).unwrap()
    };
    let marker = Path::new(&h.path).join("attempt");
    let mut python = reason == "python-exec";
    let mut text = String::new();
    for _ in 0..300 {
        python |= marker.exists();
        text = status();
        if python || text.lines().any(|l| l.starts_with("last cycle: 2")) {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let pid: i32 = text
        .split_once("pid: ")
        .and_then(|(_, rest)| rest.split_whitespace().next())
        .and_then(|pid| pid.parse().ok())
        .expect("a running watcher");
    // SAFETY: the pid is the watcher this home just started.
    unsafe { libc::kill(pid, libc::SIGKILL) };
    let _ = fs::remove_file(marker);
    if python {
        "python-exec"
    } else {
        "ok"
    }
}
