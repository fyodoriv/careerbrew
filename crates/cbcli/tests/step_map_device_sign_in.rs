//! Native proofs for the Outlook device sign-in (#199), part of #2088.
//! The sign-in code prints to a terminal only, so these runs use a real one.
//! Recorded answers and a stand-in Keychain: no network, synthetic values.

use std::io::{Read, Write};
use std::os::fd::FromRawFd;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const LOGIN: &str = "login.microsoftonline.com";
const CONNECT: [&str; 4] = ["connect", "outlook", "--client-id", "synthetic-client"];
const SIGNED_IN: &str = "connectors:\n- {kind: outlook, auth: device, client_id: synthetic-client, tenant: TENANT, token: 'keychain:careerbrew.outlook.refresh'}\n";
/// `security`: keeps what is stored, fails a store while `locked` is there.
const KEYCHAIN: &str = "#!/bin/sh\ndir=$(dirname \"$0\")\nif [ \"$1\" = -i ]; then\n  [ -e \"$dir/locked\" ] && exit 1\n  cat >> \"$dir/stored\"\n  exit 0\nfi\necho synthetic-refresh-token-1\n";

struct Home {
    dir: tempfile::TempDir,
}

impl Home {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let home = Self { dir };
        home.put("data/.plaintext", "");
        home.put(
            "data/settings.yaml",
            "timezone: Etc/UTC\nweb_token_max_days: 36500\n",
        );
        home.put("bin/security", KEYCHAIN);
        let tool = home.path("bin/security");
        std::fs::set_permissions(tool, std::fs::Permissions::from_mode(0o755)).unwrap();
        let recorded = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/http");
        for host in [LOGIN, "graph.microsoft.com"] {
            for entry in std::fs::read_dir(recorded.join(host)).unwrap() {
                let entry = entry.unwrap();
                let name = entry.file_name().into_string().unwrap();
                let text = std::fs::read_to_string(entry.path()).unwrap();
                home.put(&format!("http/{host}/{name}"), &text);
            }
        }
        home
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().canonicalize().unwrap().join(name)
    }

    fn put(&self, name: &str, text: &str) {
        let path = self.dir.path().join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.path(name)).unwrap_or_default()
    }

    /// Replaces the file in one step, so a waiting command never reads half.
    fn swap(&self, name: &str, text: &str) {
        self.put("swap", text);
        std::fs::rename(self.path("swap"), self.path(name)).unwrap();
    }

    /// The sign-in answers of a tenant of this test's own.
    fn tenant(&self, tenant: &str, code: &str, token: &str) {
        let base = format!("http/{LOGIN}/{tenant}_oauth2_v2.0_");
        self.put(&format!("{base}devicecode.json"), code);
        self.put(&format!("{base}token.json"), token);
    }

    fn signed_in(&self, tenant: &str) {
        self.put(
            "data/work/connectors.yaml",
            &SIGNED_IN.replace("TENANT", tenant),
        );
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"));
        command
            .args(args)
            .env_clear()
            .env(
                "PATH",
                format!("{}:/usr/bin:/bin", self.path("bin").display()),
            )
            .env("HOME", self.dir.path())
            .env("LOGNAME", "synthetic")
            .env(
                "CAREERBREW_HOME",
                careerbrew_vault::test_home::marked(self.path("data")),
            )
            .env("CAREERBREW_HTTP_FIXTURES", self.path("http"))
            .env(
                "CAREERBREW_NATIVE_REPO",
                Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."),
            )
            .env("CAREERBREW_NATIVE_PYTHON", "/nonexistent")
            .env("CAREERBREW_NOW", "2026-10-19T10:00:00+00:00")
            .env("CB_TEST_TOKEN", "test-token-not-real")
            .env("TZ", "UTC");
        command
    }

    fn piped(&self, args: &[&str]) -> Output {
        self.command(args).output().unwrap()
    }

    fn terminal(&self, args: &[&str]) -> Terminal {
        let (mut master, mut slave) = (-1, -1);
        // SAFETY: both descriptors are writable; default terminal settings.
        let opened = unsafe {
            libc::openpty(
                &mut master,
                &mut slave,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        assert_eq!(opened, 0, "{}", std::io::Error::last_os_error());
        // SAFETY: openpty returned two fresh descriptors, each owned once.
        let (mut reader, terminal) = unsafe {
            (
                std::fs::File::from_raw_fd(master),
                std::fs::File::from_raw_fd(slave),
            )
        };
        let mut command = self.command(args);
        let child = command
            .stdin(terminal.try_clone().unwrap())
            .stdout(terminal.try_clone().unwrap())
            .stderr(terminal)
            .spawn()
            .unwrap();
        drop(command);
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&seen);
        let reading = std::thread::spawn(move || {
            let mut chunk = [0; 4096];
            // Linux reports an error after the program closes the terminal.
            while let Ok(length @ 1..) = reader.read(&mut chunk) {
                log.lock().unwrap().extend_from_slice(&chunk[..length]);
            }
        });
        Terminal {
            child,
            seen,
            reading,
        }
    }
}

struct Terminal {
    child: Child,
    seen: Arc<Mutex<Vec<u8>>>,
    reading: std::thread::JoinHandle<()>,
}

impl Terminal {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.seen.lock().unwrap()).into_owned()
    }

    fn wait_for(&self, needle: &str) {
        let start = Instant::now();
        while !self.text().contains(needle) {
            assert!(start.elapsed() < Duration::from_secs(30), "{}", self.text());
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn finish(mut self) -> (i32, String) {
        let start = Instant::now();
        while self.child.try_wait().unwrap().is_none() {
            if start.elapsed() > Duration::from_secs(60) {
                let _ = self.child.kill();
                panic!("the command did not end: {}", self.text());
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let code = self.child.wait().unwrap().code().unwrap();
        self.reading.join().unwrap();
        let text = String::from_utf8_lossy(&self.seen.lock().unwrap()).replace("\r\n", "\n");
        (code, text)
    }
}

fn said(out: &Output) -> String {
    let mut all = String::from_utf8_lossy(&out.stdout).into_owned();
    all.push_str(&String::from_utf8_lossy(&out.stderr));
    all
}

/// `work collect` and every report it wrote.
fn collect(home: &Home) -> (Option<i32>, String) {
    let out = home.piped(&["work", "collect"]);
    let mut all = said(&out);
    if let Ok(reports) = std::fs::read_dir(home.path("data/out/reports")) {
        for entry in reports {
            all.push_str(&std::fs::read_to_string(entry.unwrap().path()).unwrap());
        }
    }
    (out.status.code(), all)
}

/// Whether a file under `folder` holds one of `secrets`.
fn leaked(folder: &Path, secrets: &[&str]) -> bool {
    std::fs::read_dir(folder).unwrap().any(|entry| {
        let path = entry.unwrap().path();
        if path.is_dir() {
            return leaked(&path, secrets);
        }
        let text = String::from_utf8_lossy(&std::fs::read(path).unwrap()).into_owned();
        secrets.iter().any(|secret| text.contains(secret))
    })
}

const TOKENS: [&str; 2] = ["synthetic-refresh", "synthetic-access"];
const RECONNECT: &str = "Reconnect Outlook";

fn reconnect_saved(home: &Home) -> bool {
    let text = home.read("data/work/outlook-auth.json");
    !text.is_empty()
        && serde_json::from_str::<serde_json::Value>(&text).unwrap()["reconnect"] == true
}

fn connector(home: &Home) -> serde_json::Value {
    let saved =
        careerbrew_setup::value::yaml_read(&home.read("data/work/connectors.yaml")).unwrap();
    let rows = saved["connectors"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    rows[0].clone()
}

#[test]
fn a_device_sign_in_keeps_only_the_refresh_token_in_the_keychain() {
    let home = Home::new();
    let (code, out) = home.terminal(&CONNECT).finish();
    assert_eq!(code, 0, "{out}");
    assert!(
        out.contains("Open https://microsoft.com/devicelogin and enter the code SYNTH123"),
        "{out}"
    );
    assert!(!out.contains("synthetic-access-token") && !out.contains("synthetic-refresh-token"));
    assert_eq!(
        connector(&home),
        serde_json::json!({
            "kind":"outlook", "auth":"device", "client_id":"synthetic-client",
            "tenant":"organizations", "token":"keychain:careerbrew.outlook.refresh"
        })
    );
    let stored = home.read("bin/stored");
    assert!(stored.contains("synthetic-refresh-token-2"), "{stored}");
    assert!(!leaked(&home.path("data"), &TOKENS));
}

#[test]
fn a_sign_in_without_a_client_id_names_the_setting_and_the_manual_token() {
    let out = Home::new().piped(&["connect", "outlook"]);
    let text = said(&out);
    assert_eq!(out.status.code(), Some(2), "{text}");
    for want in [
        "careerbrew config set outlook_client_id",
        "expires after about an hour",
        "--paste",
    ] {
        assert!(text.contains(want), "{want}: {text}");
    }
}

#[test]
fn the_client_id_and_tenant_come_from_the_flag_then_settings_then_the_plugin() {
    for (flag, setting, client) in [
        (None, "", "plugin-client"),
        (Some("flag-client"), "", "flag-client"),
        (None, "outlook_client_id: my-client\n", "my-client"),
    ] {
        let home = Home::new();
        home.put(
            "data/settings.yaml",
            &format!("timezone: Etc/UTC\n{setting}"),
        );
        home.put(
            "data/plugins.lock.json",
            r#"{"plugins": {"synth": {"name": "synth", "origin": "plugin:synth", "exec_allowed": true}}}"#,
        );
        home.put(
            "data/plugins/synth/careerbrew-plugin.yaml",
            "name: synth\nversion: 0.1.0\ndescription: Synthetic.\nconnector_defaults:\n  outlook: {client_id: plugin-client, tenant: plugin-tenant}\n",
        );
        let answer = |leaf: &str| {
            home.read(&format!(
                "http/{LOGIN}/organizations_oauth2_v2.0_{leaf}.json"
            ))
        };
        home.tenant("plugin-tenant", &answer("devicecode"), &answer("token"));
        let mut args = vec!["connect", "outlook"];
        if let Some(flag) = flag {
            args.extend(["--client-id", flag]);
        }
        let (code, out) = home.terminal(&args).finish();
        assert_eq!(code, 0, "{out}");
        let saved = connector(&home);
        assert_eq!(saved["client_id"], client);
        assert_eq!(saved["tenant"], "plugin-tenant");
    }
}

#[test]
fn a_declined_sign_in_saves_nothing() {
    let home = Home::new();
    let mut args = CONNECT.to_vec();
    args.extend(["--tenant", "synthetic-declined-tenant"]);
    let (code, out) = home.terminal(&args).finish();
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("you declined the sign-in"), "{out}");
    assert!(!home.path("data/work/connectors.yaml").exists());
    assert_eq!(home.read("bin/stored"), "");
}

const PENDING: &str = r#"{"error": "authorization_pending"}"#;

fn timed_code(interval: u32, expires: u32) -> String {
    format!(
        r#"{{"device_code": "synthetic-device-code", "user_code": "SYNTH789", "verification_uri": "https://microsoft.com/devicelogin", "expires_in": {expires}, "interval": {interval}}}"#
    )
}

#[test]
fn the_poll_waits_while_pending_and_slows_down_when_asked() {
    let home = Home::new();
    home.tenant("slow", &timed_code(4, 60), PENDING);
    let token = format!("http/{LOGIN}/slow_oauth2_v2.0_token.json");
    let done = home.read(&format!(
        "http/{LOGIN}/organizations_oauth2_v2.0_token.json"
    ));
    let mut args = CONNECT.to_vec();
    args.extend(["--tenant", "slow"]);
    let start = Instant::now();
    let run = home.terminal(&args);
    run.wait_for("SYNTH789");
    // The polls come at 0 s (pending), 4 s (slow down) and 13 s (done). With
    // no slow down, the third poll comes at 8 s.
    std::thread::sleep(Duration::from_secs(2));
    home.swap(&token, r#"{"error": "slow_down"}"#);
    std::thread::sleep(Duration::from_secs(4));
    home.swap(&token, &done);
    let (code, out) = run.finish();
    assert_eq!(code, 0, "{out}");
    let took = start.elapsed();
    assert!(took >= Duration::from_secs(11), "it did not slow: {took:?}");
}

#[test]
fn the_poll_stops_when_the_code_expires() {
    let home = Home::new();
    home.tenant("short", &timed_code(1, 2), PENDING);
    let mut args = CONNECT.to_vec();
    args.extend(["--tenant", "short"]);
    let (code, out) = home.terminal(&args).finish();
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("the code expired"), "{out}");
    assert!(!home.path("data/work/connectors.yaml").exists());
}

#[test]
fn one_failed_poll_read_keeps_waiting() {
    let home = Home::new();
    home.tenant("blip", &timed_code(2, 60), PENDING);
    let token = home.path(&format!("http/{LOGIN}/blip_oauth2_v2.0_token.json"));
    // A folder in place of the answer: the read fails as a network would.
    std::fs::remove_file(&token).unwrap();
    std::fs::create_dir(&token).unwrap();
    let done = home.read(&format!(
        "http/{LOGIN}/organizations_oauth2_v2.0_token.json"
    ));
    let mut args = CONNECT.to_vec();
    args.extend(["--tenant", "blip"]);
    let run = home.terminal(&args);
    run.wait_for("SYNTH789");
    std::thread::sleep(Duration::from_millis(1000));
    home.put("swap", &done);
    std::fs::remove_dir(&token).unwrap();
    std::fs::rename(home.path("swap"), &token).unwrap();
    let (code, out) = run.finish();
    assert_eq!(code, 0, "{out}");
}

#[test]
fn a_read_refreshes_the_sign_in_and_keeps_the_rotated_token() {
    let home = Home::new();
    home.signed_in("organizations");
    let (code, out) = collect(&home);
    assert_eq!(code, Some(0), "{out}");
    let stored = home.read("bin/stored");
    assert!(stored.contains("synthetic-refresh-token-2"), "{stored}");
    assert!(!leaked(&home.path("data"), &TOKENS));
}

#[test]
fn a_locked_keychain_still_reads_with_the_fresh_token() {
    let home = Home::new();
    home.signed_in("organizations");
    home.put("bin/locked", "");
    let (code, out) = collect(&home);
    assert_eq!(code, Some(0), "{out}");
    assert_eq!(home.read("bin/stored"), "");
}

#[test]
fn an_expired_sign_in_shows_the_reconnect_step_and_a_new_one_clears_it() {
    let home = Home::new();
    home.signed_in("synthetic-expired-tenant");
    let (code, out) = collect(&home);
    assert_eq!(code, Some(1), "{out}");
    assert!(out.contains(RECONNECT), "{out}");
    assert!(reconnect_saved(&home));

    // The calendar gives the reconnect note, not an empty day without one.
    let out = home.piped(&["day", "plan"]);
    assert_eq!(out.status.code(), Some(0), "{}", said(&out));
    let plan = home.read("data/day/plan-2026-10-19.json");
    let plan: serde_json::Value =
        serde_json::from_str(&plan).unwrap_or_else(|_| panic!("{}", said(&out)));
    assert_eq!(
        plan["calendar_errors"],
        serde_json::json!(["Reconnect Outlook: run `careerbrew connect outlook` in your terminal"])
    );
    assert_eq!(plan["meetings"], serde_json::json!([]));
    let out = home.piped(&["day", "next"]);
    assert_eq!(out.status.code(), Some(0), "{}", said(&out));

    // A feed pull fails and says how to reconnect.
    let out = home.piped(&["work", "feed", "pull"]);
    let text = said(&out);
    assert_eq!(out.status.code(), Some(1), "{text}");
    assert!(text.contains("1 error(s)"), "{text}");
    assert!(
        text.contains("outlook: ") && text.contains(RECONNECT),
        "{text}"
    );
    assert!(!leaked(&home.path("data"), &TOKENS));

    let (code, out) = home.terminal(&CONNECT).finish();
    assert_eq!(code, 0, "{out}");
    assert!(!reconnect_saved(&home));
}

#[test]
fn a_refusal_that_reconnecting_cannot_fix_names_its_code() {
    for refusal in ["unauthorized_client", "invalid_client", "invalid_scope"] {
        let home = Home::new();
        home.tenant("refused", PENDING, &format!(r#"{{"error": "{refusal}"}}"#));
        home.signed_in("refused");
        let (code, out) = collect(&home);
        assert_eq!(code, Some(1), "{out}");
        assert!(out.contains(refusal), "{out}");
        assert!(!out.contains(RECONNECT), "{out}");
        assert!(!reconnect_saved(&home));
    }
}

#[test]
fn a_network_failure_while_refreshing_never_asks_to_reconnect() {
    let home = Home::new();
    let token = format!("http/{LOGIN}/down_oauth2_v2.0_token.json");
    std::fs::create_dir_all(home.path(&token)).unwrap();
    home.signed_in("down");
    let (code, out) = collect(&home);
    assert_eq!(code, Some(1), "{out}");
    assert!(
        out.contains("could not reach Microsoft sign-in") && out.contains("check the network"),
        "{out}"
    );
    assert!(!out.contains(RECONNECT), "{out}");
    assert!(!reconnect_saved(&home));
}

#[test]
fn a_manual_token_still_works_by_reference() {
    let home = Home::new();
    let out = home.piped(&["connect", "outlook", "--ref", "env:CB_TEST_TOKEN"]);
    let text = said(&out);
    assert_eq!(out.status.code(), Some(0), "{text}");
    assert!(text.contains("expires after about an hour"), "{text}");
    let saved = connector(&home);
    assert_eq!(saved["token"], "env:CB_TEST_TOKEN");
    assert!(saved.get("auth").is_none());
}

#[test]
fn the_sign_in_code_never_prints_to_a_pipe() {
    let home = Home::new();
    // With no recorded device code, a request for one would fail with exit 1.
    let code = format!("http/{LOGIN}/organizations_oauth2_v2.0_devicecode.json");
    std::fs::remove_file(home.path(&code)).unwrap();
    let out = home.piped(&CONNECT);
    let text = said(&out);
    assert_eq!(out.status.code(), Some(3), "{text}");
    assert!(
        text.contains("in your own terminal") && !text.contains("SYNTH123"),
        "{text}"
    );
    assert!(!home.path("data/work/connectors.yaml").exists());
    assert!(!leaked(&home.path("data"), &["SYNTH123"]));
}

#[test]
fn the_web_app_refuses_the_device_sign_in() {
    let home = Home::new();
    let made = home.piped(&["web", "rotate-token", "--yes"]);
    assert_eq!(made.status.code(), Some(0), "{}", said(&made));
    let stored: serde_json::Value =
        serde_json::from_str(&home.read("data/day/web-token.json")).unwrap();
    let mut child = home
        .command(&CONNECT)
        .env("CAREERBREW_OWNER_PROOF", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let line = format!("{}\n", stored["token"].as_str().unwrap());
    child
        .stdin
        .take()
        .unwrap()
        .write_all(line.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    let text = said(&out);
    assert_eq!(out.status.code(), Some(3), "{text}");
    assert!(
        text.contains("in your terminal") && !text.contains("SYNTH123"),
        "{text}"
    );
    assert!(!home.path("data/work/connectors.yaml").exists());
}
