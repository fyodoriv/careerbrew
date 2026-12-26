//! Native routing and web launch contracts after the Python dispatcher.
//! Each case owns its synthetic home, event log and child process records.
mod common;
use careerbrew_cli::{command_name, registry::Registry};
use common::{base, routes, Home, Setup};
use serde_json::Value;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::process::{Command, Output, Stdio};

struct Case(Home);

impl Case {
    fn new() -> Self {
        Self(common::prepare_step(
            &Setup {
                id: "routes",
                cli: &[],
                files: &[],
            },
            tempfile::tempdir().unwrap(),
            |_, _| {},
        ))
    }

    fn native(&self) -> Command {
        let mut cmd = Command::new(common::BIN);
        base(&mut cmd, &self.0);
        cmd
    }

    fn events(&self) -> Vec<Value> {
        let path = self.0.data.join("logs/events.jsonl");
        if !path.exists() {
            return Vec::new();
        }
        let log = fs::read_to_string(path).unwrap();
        assert!(!log.contains(self.0._dir.path().to_str().unwrap()));
        log.lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    fn application_files(&self) -> Vec<String> {
        let mut files = Vec::new();
        common::walk(&self.0.data, &self.0.data, &mut files);
        files.sort();
        files
    }
}

fn run(cmd: &mut Command, code: i32) -> Output {
    let out = cmd.output().unwrap();
    assert_eq!(
        out.status.code(),
        Some(code),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    out
}

// One launch attempt must leave a usable diagnostic and clear the saved state.
fn failed_open(args: &[&str], port: u16, hang: bool) {
    let case = Case::new();
    let h = &case.0;
    fs::create_dir_all(h.data.join("day")).unwrap();
    fs::write(h.data.join(".plaintext"), "").unwrap();
    fs::write(
        h.data.join("settings.yaml"),
        format!("serve_port: {port}\nweb_server: native\n"),
    )
    .unwrap();
    fs::write(
        h.data.join("day/web-token.json"),
        r#"{"token":"synthetic-open-token-0123456789","created":"2026-11-20T09:00:00+00:00"}"#,
    )
    .unwrap();
    if args[0] == "notify" {
        fs::write(h.data.join("sensitive-terms.txt"), "another program\n").unwrap();
    }
    fs::create_dir_all(h.home.join("web/dist")).unwrap();
    fs::write(h.home.join("web/dist/index.html"), "").unwrap();
    let front = h.home.join("front");
    let browser = h.home.join("browser");
    for (path, script) in [
        (
            front.clone(),
            r#"echo start >> "$HOME/starts"
if [ "$HANG" = yes ]; then exec /bin/sleep 55; fi
exit 1"#,
        ),
        (browser.clone(), r#"echo opened >> "$HOME/links""#),
    ] {
        fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    }
    let mut cmd = case.native();
    cmd.args(args)
        .env("CAREERBREW_NATIVE_REPO", &h.home)
        .env("CAREERBREW_NOW", "2026-11-20T10:00:00+00:00")
        .env("CAREERBREW_WEB_BIN", &front)
        .env("CAREERBREW_NATIVE_PYTHON", &front)
        .env("HANG", if hang { "yes" } else { "no" })
        .env("BROWSER", browser);
    let start = std::time::Instant::now();
    let out = run(&mut cmd, 2);
    let elapsed = start.elapsed();
    assert_eq!(
        fs::read_to_string(h.home.join("starts")).unwrap(),
        "start\n"
    );
    assert!(elapsed.as_secs() < 25, "{elapsed:?}");
    if hang {
        assert!(elapsed.as_secs() >= 20, "{elapsed:?}");
    }
    // The test names a front, so the one line a start may say is that notice.
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(
        said.lines().count() == 1 && said.contains("fix: unset CAREERBREW_WEB_BIN"),
        "{said}"
    );
    assert!(!h.home.join("links").exists());
    let saved: Value =
        serde_json::from_slice(&fs::read(h.data.join("day/web.json")).unwrap()).unwrap();
    assert_eq!(saved, serde_json::json!({}));
    let mut rows = case.events();
    assert_eq!(rows.len(), 1);
    let mut row = rows.pop().unwrap();
    assert!(row.as_object_mut().unwrap().remove("ts").is_some());
    assert_eq!(
        row,
        serde_json::json!({
            "command": args.join("."),
            "error": "runtimeerror",
            "event": "cli.error",
            "v": careerbrew_vault::events::project_version(),
            "via": "cli",
        })
    );
    let detail = if args[0] == "notify" {
        "[REDACTED]"
    } else {
        "another program"
    };
    let want = format!("error: the web app did not start on port {port}: {detail} may use it (fix: careerbrew config set serve_port <free port>, or stop the other one)\n");
    assert_eq!(out.stdout, want.as_bytes());
}

#[test]
fn an_early_exit_or_timeout_starts_the_web_front_only_once() {
    for args in [&["open"][..], &["notify", "open"]] {
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        failed_open(args, port, args[0] == "open");
    }
}

#[test]
fn open_checks_error_redaction_before_starting_a_server() {
    for args in [&["open"][..], &["notify", "open"]] {
        let case = Case::new();
        let h = &case.0;
        fs::create_dir_all(&h.data).unwrap();
        fs::write(h.data.join("sensitive-terms.txt"), [0xff]).unwrap();
        let mut cmd = Command::new(common::BIN);
        base(&mut cmd, h);
        // It refuses here: nothing hands over to Python (#1952).
        let out = run(
            cmd.args(args)
                .env("CAREERBREW_NATIVE_PYTHON", h.home.join("missing")),
            2,
        );
        let said = String::from_utf8_lossy(&out.stdout);
        assert!(
            said.starts_with("error: ") && said.contains("sensitive-terms.txt"),
            "{said}"
        );
        assert!(!h.data.join("day/web.lock").exists());
        assert!(case.events().is_empty());
    }
}

#[test]
fn every_command_matches_the_installed_route_table() {
    let routes = routes();
    assert!(routes.len() >= 281);
    for name in [
        "actions",
        "machine.show",
        "plugin.list",
        "plugin.verify",
        "connectors.list",
        "data.status",
        "backup.verify",
    ] {
        assert!(
            routes
                .iter()
                .any(|(key, route)| key == name && route == "native"),
            "{name}"
        );
    }
    let registry = Registry::load().unwrap();
    let cli_names: Vec<_> = registry
        .rows
        .iter()
        .filter(|row| row.get("route").is_none())
        .map(|row| row.get("name").unwrap().as_str().unwrap())
        .collect();
    assert_eq!(cli_names.len(), routes.len());
    for (i, (name, route)) in routes.iter().enumerate() {
        assert!(matches!(route.as_str(), "native" | "python"));
        assert_eq!(cli_names[i], name);
        // The catalog has a separate parser and no command event key.
        if route == "native" && name != "actions" {
            let args = name.split('.').map(str::to_owned).collect::<Vec<_>>();
            assert_eq!(command_name(&args), Some(name.as_str()));
        }
    }
}

#[test]
fn native_serve_replaces_its_process_and_passes_the_server_arguments() {
    let case = Case::new();
    let h = &case.0;
    fs::create_dir_all(&h.data).unwrap();
    fs::write(h.data.join(".plaintext"), "").unwrap();
    let dist = h.home.join("web/dist");
    fs::create_dir_all(&dist).unwrap();
    fs::write(dist.join("index.html"), "").unwrap();
    let front = h.home.join("front");
    fs::write(&front, "#!/bin/sh\nprintf '%s\\n' \"$$\" \"$@\"\nexit 3\n").unwrap();
    fs::set_permissions(&front, fs::Permissions::from_mode(0o755)).unwrap();
    let child = case
        .native()
        .args(["serve", "--port", "8999"])
        .env("CAREERBREW_NATIVE_REPO", &h.home)
        .env("CAREERBREW_WEB_BIN", &front)
        .env("CAREERBREW_NATIVE_PYTHON", &front)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let pid = child.id();
    let out = child.wait_with_output().unwrap();
    assert_eq!(out.status.code(), Some(3), "{out:?}");
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        format!(
            "{pid}\nserve\n--port\n8999\n--python\n{}\n--dist\n{}\n",
            front.display(),
            dist.display()
        )
    );
}

#[test]
fn native_refusals_are_fixed_and_the_local_table_counts_only_known_ids() {
    let case = Case::new();
    let h = &case.0;
    let log = h.data.join("logs/events.jsonl");
    fs::create_dir_all(h.data.join("work")).unwrap();
    fs::write(h.data.join(".plaintext"), "").unwrap();
    fs::write(h.data.join("work/projects.yaml"), "projects: [1]\n").unwrap();
    let application_files = case.application_files();
    let invalid = ["actions", "--json=secret_argument"];
    for (args, reason) in [
        (&invalid[..], b"arguments".as_slice()),
        (&["work", "project", "list"][..], b"handler".as_slice()),
    ] {
        let out = run(
            case.native()
                .args(args)
                .env("CAREERBREW_NATIVE_REASON", "1"),
            64,
        );
        assert!(out.stdout.is_empty());
        assert_eq!(out.stderr, reason);
        assert_eq!(case.application_files(), application_files);
    }
    let streamed = run(
        case.native()
            .args(invalid)
            .env("CAREERBREW_NATIVE_HANDOFF", "1"),
        64,
    );
    assert!(streamed.stdout.is_empty() && streamed.stderr.is_empty());
    assert_eq!(case.application_files(), application_files);
    assert!(!log.exists());
    fs::create_dir_all(log.parent().unwrap()).unwrap();
    let now = chrono::Utc::now() - chrono::Duration::seconds(1);
    let rows = [
        ("actions", "arguments"),
        ("actions", "arguments"),
        ("work.project.list", "handler"),
        ("actions", "secret_argument"),
        ("unregistered.command", "handler"),
    ]
    .map(|(command, reason)| {
        serde_json::json!({
            "event": "cli.native_unsupported",
            "command": command,
            "reason": reason,
            "ts": now.to_rfc3339(),
        })
        .to_string()
    })
    .join("\n");
    fs::write(&log, format!("{rows}\n")).unwrap();
    let before = fs::read(&log).unwrap();
    let out = run(case.native().args(["metrics", "field", "--handovers"]), 0);
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(!text.contains("secret_argument"), "{text}");
    assert!(!text.contains("unregistered.command"), "{text}");
    assert_eq!(
        text.matches("actions arguments 2\nwork.project.list handler 1\n")
            .count(),
        2
    );
    assert_eq!(fs::read(&log).unwrap(), before);
}

#[test]
fn native_checkup_passes_the_full_argv_and_records_one_local_handover() {
    for blocked_log in [false, true] {
        let case = Case::new();
        let h = &case.0;
        fs::create_dir_all(h.data.join("work")).unwrap();
        fs::write(h.data.join(".plaintext"), "").unwrap();
        fs::write(h.data.join("work/projects.yaml"), "projects: {alpha: {}}\n").unwrap();
        let application_files = case.application_files();
        // Before exec, native writes its daily hand-over counter outside the data root.
        let counter = h.home.join(".local/state/careerbrew/handovers");
        if blocked_log {
            fs::create_dir_all(counter.parent().unwrap()).unwrap();
            fs::write(&counter, "blocked").unwrap();
        }
        let stub = h.home.join("interpreter");
        fs::write(
            &stub,
            "#!/bin/sh\nprintf '%s\\n' \"$CAREERBREW_PYTHON_HANDOFF\" \"$CAREERBREW_NATIVE\" \"$@\"\n",
        )
        .unwrap();
        fs::set_permissions(&stub, fs::Permissions::from_mode(0o755)).unwrap();
        let out = run(
            case.native()
                .args(["checkup", "--offline"])
                .env("CAREERBREW_NATIVE_PYTHON", stub)
                .env("CAREERBREW_NATIVE_REASON", "1"),
            0,
        );
        assert_eq!(
            out.stdout,
            b"checkup\noff\n-m\ncareerbrew\ncheckup\n--offline\n"
        );
        assert!(out.stderr.is_empty());
        assert_eq!(case.application_files(), application_files);
        assert!(!h.data.join("logs/events.jsonl").exists());
        if blocked_log {
            assert_eq!(fs::read_to_string(&counter).unwrap(), "blocked");
        } else {
            let files: Vec<_> = fs::read_dir(&counter)
                .unwrap()
                .map(|entry| entry.unwrap().path())
                .collect();
            assert_eq!(files.len(), 1);
            assert_eq!(
                fs::read_to_string(&files[0]).unwrap(),
                "checkup\tpipe\tpython\n"
            );
        }
    }
}

#[test]
fn server_launch_and_state_errors_never_ask_python_to_retry() {
    for state_error in [false, true] {
        let case = Case::new();
        let h = &case.0;
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let day = h.data.join("day");
        fs::create_dir_all(&day).unwrap();
        fs::write(h.data.join(".plaintext"), "").unwrap();
        fs::write(
            h.data.join("settings.yaml"),
            format!("serve_port: {port}\nweb_server: python\n"),
        )
        .unwrap();
        let launcher = h.home.join("launcher");
        // The built server would start, so name a front that cannot.
        fs::create_dir_all(h.home.join("web/dist")).unwrap();
        fs::write(h.home.join("web/dist/index.html"), "").unwrap();
        let mut cmd = Command::new(common::BIN);
        base(&mut cmd, h);
        cmd.env("CAREERBREW_NATIVE_PYTHON", &launcher)
            .env("CAREERBREW_NATIVE_REPO", &h.home)
            .env("CAREERBREW_WEB_BIN", &launcher)
            .env("CAREERBREW_NOW", "2026-11-20T10:00:00+00:00")
            .env("BROWSER", "/bin/false");
        if state_error {
            fs::write(day.join("web-token.json"),
                r#"{"token":"synthetic-open-token-0123456789","created":"2026-11-20T09:00:00+00:00"}"#).unwrap();
            fs::write(&launcher, "#!/bin/sh\nexec /bin/sleep 30\n").unwrap();
            // The write receipt fails after the rename. We can still check
            // that the exact child recorded in the state file was reaped.
            cmd.env("CAREERBREW_RUST13_WRITE_TRACE", &day);
            cmd.args(["notify", "open"]);
        } else {
            // This executable passes preflight but its interpreter is missing.
            fs::write(&launcher, "#!/missing-synthetic-interpreter\n").unwrap();
            cmd.arg("open");
        }
        fs::set_permissions(&launcher, fs::Permissions::from_mode(0o755)).unwrap();
        let out = run(&mut cmd, 2);
        assert!(String::from_utf8_lossy(&out.stdout).contains("the web app did not start"));
        assert!(day.join("web-token.json").is_file());
        let events = case.events();
        assert_eq!(
            events
                .iter()
                .filter(|row| row["event"] == "cli.error")
                .count(),
            1
        );
        if state_error {
            let state: Value =
                serde_json::from_slice(&fs::read(day.join("web.json")).unwrap()).unwrap();
            let pid = i32::try_from(state["pid"].as_i64().unwrap()).unwrap();
            assert!(pid > 0);
            // SAFETY: signal zero only checks whether the process exists.
            assert_eq!(unsafe { libc::kill(pid, 0) }, -1);
            assert_eq!(
                std::io::Error::last_os_error().raw_os_error(),
                Some(libc::ESRCH)
            );
        } else {
            assert!(!day.join("web.json").exists());
        }
    }
}
