//! One clean snapshot per home. Only the fixture tools run with a system PATH.
use super::common::{self, Home};
use careerbrew_vault::{store::Store, synthetic::key_for_data};
use std::fs::{self, File};
use std::io::{self, IsTerminal};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;
use wait_timeout::ChildExt;
#[path = "../common/web_peer.rs"]
mod web_peer;

/// The census submits no learner code. Even an isolated catalog check
/// runs the app's reference solutions, so no exercise bypasses the trap.
const BLOCK: &str = r#"#!/bin/sh
printf 'blocked Python\n' > "${0%/*}/attempt"
exit 97
"#;

/// A new folder whose real path is as long as Linux's `/tmp/.tmpXXXXXX`: recorded file
/// sizes and signed inputs hold the path. A Mac reaches `/tmp` through a link, and its own
/// temp folder has a much longer path.
fn short_temp() -> tempfile::TempDir {
    let root = fs::canonicalize("/tmp").unwrap();
    let name = "/tmp/.tmpXXXXXX".len() - root.as_os_str().len() - 1;
    let prefix = if name > 6 { ".tmp" } else { "" };
    tempfile::Builder::new()
        .prefix(prefix)
        .rand_bytes(name - prefix.len())
        .tempdir_in(root)
        .unwrap()
}

pub fn snapshot(plugin: bool) -> Home {
    let dir = short_temp();
    // A plugin home behind a link goes to Python by design, and that is not the home this
    // measures. `short_temp` gives a real path.
    let base = dir.path().to_owned();
    let live = base.join("live");
    let bin = base.join("bin");
    fs::create_dir(&bin).unwrap();
    // Checkup scans tracked sources via Git. Keep its transport local.
    std::os::unix::fs::symlink("/usr/bin/git", bin.join("git")).unwrap();
    for tool in ["python", "python3", "python3.12", "uv"] {
        let file = bin.join(tool);
        fs::write(&file, BLOCK).unwrap();
        fs::set_permissions(file, fs::Permissions::from_mode(0o700)).unwrap();
    }
    // A Mac shows a pop-up with `osascript`. This one shows nothing, so the
    // census still measures the pop-up path. The app wants it open to everyone.
    let popup = bin.join("osascript");
    fs::write(&popup, "#!/bin/sh\nexit 0\n").unwrap();
    fs::set_permissions(popup, fs::Permissions::from_mode(0o755)).unwrap();
    // No case may open a real browser.
    let browser = bin.join("browser");
    fs::write(&browser, "#!/bin/sh\nexit 0\n").unwrap();
    fs::set_permissions(browser, fs::Permissions::from_mode(0o755)).unwrap();
    let home = Home {
        home: live.join("home"),
        data: live.join("records"),
        key: live.join("home/key").to_str().unwrap().to_owned(),
        path: bin.to_str().unwrap().to_owned(),
        env: Vec::new(),
        aliases: Vec::new(),
        unrecorded: Vec::new(),
        oracle_inputs: Vec::new(),
        console_bin: common::BIN.into(),
        day_start_bin: common::BIN.into(),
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

// Mirror the signed release fixture of the old Python test. The signed
// installer itself still needs Python. Use the native folder installer on
// the verified release and fill in the release fields from _fetch_release.
fn install(h: &Home) {
    let dir = &h._dir.path().canonicalize().unwrap();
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

/// Makes a `snapshot(true)` home sign the same inputs in each run, so that an answer
/// recorded for it stays valid. It changes the clean snapshot only.
#[allow(dead_code)]
pub fn stable_release(h: &mut Home) {
    h.aliases.push((h.home.display().to_string(), "<home>"));
    h.aliases.push((
        h._dir.path().canonicalize().unwrap().display().to_string(),
        "<root>",
    ));
    let snap = h.data.parent().unwrap().with_file_name("snap");
    let root = snap.join("records");
    // The rows of the setup hold clock times. A refusal is also checked for no events.
    fs::remove_file(root.join("logs/events.jsonl")).unwrap();
    let key = snap.join(
        Path::new(&h.key)
            .strip_prefix(h.data.parent().unwrap())
            .unwrap(),
    );
    let keys = |create| key_for_data(&root, &key, create);
    let store = Store::new(&root, true, &keys);
    // The setup verifies the real synthetic tag before it installs the plugin.
    // Each run makes a new signing key and commit: keep these two fields still.
    let lock = root.join("plugins.lock.json");
    let mut value: serde_json::Value =
        serde_json::from_str(&store.read_text(&lock, None, false).unwrap().unwrap()).unwrap();
    let entry = &mut value["plugins"]["demo"];
    entry["tag_oid"] = "0123456789abcdef0123456789abcdef01234567".into();
    entry["signer_fingerprint"] = "SHA256:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA".into();
    store.write_text(&lock, &value.to_string()).unwrap();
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

/// Whether a server on `port` answers `/api/ping` to the stored token.
fn pings(h: &Home, port: &u16) -> bool {
    use std::io::{Read, Write};
    let keys = |create| key_for_data(&h.data, Path::new(&h.key), create);
    let store = Store::new(&h.data, true, &keys);
    let path = h.data.join("day/web-token.json");
    let Ok(Some(text)) = store.read_text(&path, None, false) else {
        return false;
    };
    let saved: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
    let Some(token) = saved["token"].as_str() else {
        return false;
    };
    let Ok(mut stream) = std::net::TcpStream::connect(("127.0.0.1", *port)) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let request = format!(
        "GET /api/ping HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-Careerbrew-Token: {token}\r\nConnection: close\r\n\r\n"
    );
    let mut answer = String::new();
    stream.write_all(request.as_bytes()).is_ok()
        && stream.read_to_string(&mut answer).is_ok()
        && answer.contains("\"ok\": true")
}

/// A start of the web app needs a built one, and a port no other program
/// holds: a start stops a careerbrew server on its port.
fn web_app(h: &Home, cmd: &mut Command, name: &str, kind: &str) -> (u16, Option<web_peer::Peer>) {
    let checkout = h._dir.path().join("web-checkout");
    fs::create_dir_all(checkout.join("web/dist")).unwrap();
    fs::write(checkout.join("web/dist/index.html"), "<!doctype html>").unwrap();
    cmd.env("CAREERBREW_NATIVE_REPO", checkout);
    if kind == "odd" && name != "serve" {
        // Reuse an answering server. The preferred port stays exactly as typed.
        let peer = web_peer::fake_web();
        let port = peer.port;
        let day = h.data.join("day");
        fs::create_dir_all(&day).unwrap();
        fs::write(day.join("web-token.json"), web_peer::TOKEN).unwrap();
        fs::write(
            day.join("web.json"),
            format!(
                r#"{{"pid":{},"port":{port},"kind":"native","build":"fixture-{}"}}"#,
                peer.pid(),
                u128::MAX
            ),
        )
        .unwrap();
        return (port, Some(peer));
    }
    // Leave the setting being tested intact. Only open needs the saved port.
    if name == "serve" {
        let port = free_port();
        cmd.args(["--port", &port.to_string()]);
        return (port, None);
    }
    (own_port(h), None)
}

fn free_port() -> u16 {
    let held = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    held.local_addr().unwrap().port()
}

/// Saves a free port as the web app's port of this home.
fn own_port(h: &Home) -> u16 {
    let port = free_port();
    let keys = |create| key_for_data(&h.data, Path::new(&h.key), create);
    let store = Store::new(&h.data, true, &keys);
    let path = h.data.join("settings.yaml");
    let mut settings = store
        .read_text(&path, None, false)
        .unwrap()
        .unwrap_or_default();
    if !settings.is_empty() && !settings.ends_with('\n') {
        settings.push('\n');
    }
    settings.push_str(&format!("serve_port: {port}\n"));
    store.write_text(&path, &settings).unwrap();
    port
}

/// Stops a web app a command left running, so the next one finds the port free.
/// Waits for its end: a server that still writes makes the next `restore` fail
/// with "Directory not empty".
fn stop_web(h: &Home) {
    let keys = |create| key_for_data(&h.data, Path::new(&h.key), create);
    let store = Store::new(&h.data, true, &keys);
    let path = h.data.join("day/web.json");
    let Ok(Some(text)) = store.read_text(&path, None, false) else {
        return;
    };
    let state: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
    if let Some(pid) = state["pid"].as_i64().filter(|pid| *pid > 1) {
        // SAFETY: the pid is the server this census just started.
        let pid = pid as libc::pid_t;
        if unsafe { libc::kill(pid, libc::SIGTERM) } != 0 {
            return;
        }
        // The next case replaces the whole home. Wait for the server to stop
        // writing before it can race that cleanup.
        for _ in 0..100 {
            // SAFETY: signal 0 only checks whether the process still exists.
            if unsafe { libc::kill(pid, 0) } != 0 {
                return;
            }
            #[cfg(target_os = "linux")]
            if fs::read_to_string(format!("/proc/{pid}/stat"))
                .ok()
                .and_then(|stat| {
                    stat.rsplit_once(") ")
                        .map(|(_, tail)| tail.starts_with("Z "))
                })
                == Some(true)
            {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("the census web server did not stop after SIGTERM");
    }
}

pub fn run(h: &Home, cmd: &mut Command, name: &str, kind: &str) -> &'static str {
    let bin = Path::new(&h.path);
    let marker = bin.join("attempt");
    common::base(cmd, h);
    // Even an empty batch sorts and rewrites the existing public deck (#3428).
    if name == "cards.publish" {
        let deck = h.home.join("public-cards");
        common::copy_tree(&common::repo().join("knowledge/cards"), &deck);
        // Publish removes topic files with no cards. This proves which deck it wrote.
        fs::write(deck.join("census-empty.yaml"), "cards: []\n").unwrap();
        cmd.env("CAREERBREW_PUBLIC_CARDS", deck);
    }
    // The browser server pins its clock to the minute (#2144).
    let now = if kind == "seeded" {
        "2026-10-19T09:00"
    } else {
        "2026-12-03T10:00:00"
    };
    cmd.current_dir(&h.home)
        .env_remove("CAREERBREW_POSTHOG_PERSONAL_KEY")
        .env("GIT_ALLOW_PROTOCOL", "file")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("CAREERBREW_NOW", now)
        // Most users are not in UTC. A command that runs in Rust only in UTC
        // still needs Python, on every machine that takes this census.
        .env("TZ", "America/New_York")
        .env("CAREERBREW_NATIVE_PYTHON", bin.join("python"))
        .env("BROWSER", bin.join("browser"))
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::null());
    // PythonPractice finds the checkout's .venv before PATH and would
    // also mistake our executable python3 trap for a practice runtime.
    // Measure the real command on a machine with neither interpreter.
    let catalog = name == "exercises.check" && cmd.get_program() == common::BIN;
    // Replay start now runs the project's tests. Exercise the native refusal
    // without borrowing the build checkout's pytest or probing a trap.
    let replay = kind == "used" && name == "learn.replay.start" && cmd.get_program() == common::BIN;
    if replay {
        let git_only = bin.join("git-only");
        fs::create_dir_all(&git_only).unwrap();
        if !git_only.join("git").exists() {
            std::os::unix::fs::symlink("/usr/bin/git", git_only.join("git")).unwrap();
        }
        cmd.env("CAREERBREW_NATIVE_REPO", &h.home)
            .env("PATH", git_only)
            .stdout(Stdio::piped());
    }
    if catalog {
        cmd.env("CAREERBREW_NATIVE_REPO", &h.home)
            .env(
                "CAREERBREW_EXERCISES",
                common::repo().join("knowledge/exercises"),
            )
            .env("PATH", bin.join("no-interpreters"))
            .stdout(Stdio::piped());
    }
    let drain = (kind == "tty").then(|| {
        let (mut master, slave) = terminal();
        cmd.stdout(slave);
        std::thread::spawn(move || {
            // Linux ends a PTY with EIO. Keep only the practice diagnostic.
            let mut text = Vec::new();
            if catalog {
                let _ = io::copy(&mut master, &mut text);
            } else {
                let _ = io::copy(&mut master, &mut io::sink());
            }
            text
        })
    });
    let free = match name {
        "open" | "notify.open" | "serve" => Some(web_app(h, cmd, name, kind)),
        // Several homes start at the same time. On one port, a start stops
        // the server that another home just started, and that start fails.
        "start" if kind != "odd" => Some((own_port(h), None)),
        _ => None,
    };
    let port = cmd
        .get_args()
        .skip_while(|arg| *arg != "--port")
        .nth(1)
        .and_then(|port| port.to_str()?.parse::<u16>().ok())
        .or_else(|| free.as_ref().map(|(port, _)| *port))
        .unwrap_or(8765);
    let mut child = cmd.spawn().unwrap();
    let drain = drain.or_else(|| {
        child.stdout.take().map(|mut pipe| {
            std::thread::spawn(move || {
                let mut text = Vec::new();
                io::copy(&mut pipe, &mut text).unwrap();
                text
            })
        })
    });
    cmd.stdout(Stdio::null());
    // A suspended worker must not spend the whole child budget during
    // one queue pause. Wait for the same process in bounded intervals.
    // `serve` runs until it is stopped: after this long it must answer.
    // `checkup` and `machine ready` scan the whole checkout, and each has
    // reached 30 s on a busy runner. With plugin terms `checkup` takes about
    // a minute.
    let limit = match name {
        "serve" => 5,
        "checkup" => 180,
        _ => 120,
    };
    let mut answers = false;
    let mut status = None;
    let polls = if name == "serve" { 20 } else { 1 };
    for _ in 0..limit * polls {
        status = child
            .wait_timeout(Duration::from_millis(1000 / polls))
            .unwrap();
        if status.is_some() {
            break;
        }
        if name == "serve" && pings(h, &port) {
            answers = true;
            break;
        }
    }
    if status.is_none() {
        let _ = child.kill();
        child.wait().unwrap();
    }
    let output = drain
        .map(|thread| thread.join().unwrap())
        .unwrap_or_default();
    if !matches!(free, Some((_, Some(_)))) {
        stop_web(h);
    }
    if answers && !marker.exists() {
        return "ok";
    }
    let status = status.unwrap_or_else(|| panic!("timeout running {name} in {kind}"));
    if marker.exists() {
        fs::remove_file(marker).unwrap();
        return "python-exec";
    }
    if replay {
        assert_eq!(
            status.code(),
            Some(2),
            "expected missing replay interpreter"
        );
        assert!(std::str::from_utf8(&output)
            .unwrap()
            .contains("no Python to run the tests with: pass --python PATH"));
        assert!(!h.data.join("learn/alpha/replay/7").exists());
        assert!(!h.data.join("learn/alpha/replay/7.json").exists());
    }
    if catalog {
        assert_eq!(
            status.code(),
            Some(1),
            "{kind}: expected no practice runtime"
        );
        assert_eq!(
            String::from_utf8(output).unwrap().trim_end(),
            format!(
                "error: {}",
                careerbrew_exercises::runner::NO_PRACTICE_PYTHON
            ),
            "{kind}"
        );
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
