//! The connector repair cases (#2088): what stays
//! unchanged, who owns a connector, the preflight wording, the web action and
//! the helper program. All data is made up. No Python runs.
mod port_home;

use careerbrew_setup::preflight;
use port_home::{Home, BIN};
use serde_json::{json, Value};
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

const NOW: &str = "2026-10-20T09:00:00+00:00";
const FIX: [&str; 5] = ["day", "start", "--fix", "--yes", "--json"];
const EMPTY_TOKEN: &str = "test \"$*\" = 'getenv GITHUB_TOKEN'";
const TOKEN: &str = "synthetic-served-token-0123456789";

fn server() -> Value {
    json!({"type": "http", "url": "https://api.githubcopilot.com/mcp",
        "headers": {"Authorization": "Bearer ${GITHUB_TOKEN}"}})
}

fn config(change: impl FnOnce(&mut Value)) -> String {
    let mut entry = server();
    change(&mut entry);
    json!({"mcpServers": {"fixture": entry}}).to_string()
}

fn executable(path: &Path, body: &str) {
    fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
}

/// A home with the two stub programs, and the two settings that find them.
fn repair_home(text: &str, probe: &str) -> (Home, String, String) {
    let home = Home::new(&[]);
    let stubs = &home.base;
    executable(&stubs.join("launchctl"), probe);
    executable(&stubs.join("gh"), "echo synthetic-token");
    let config = home.base.join("claude.json");
    fs::write(&config, text).unwrap();
    let path = format!("{}:/usr/bin:/bin", home.base.display());
    let config = config.to_str().unwrap().to_owned();
    (home, path, config)
}

#[test]
fn only_the_known_broken_github_connector_is_repaired() {
    let plain = config(|_| {});
    let changed = |key: &'static str, value: Value| config(move |s| s[key] = value);
    let twice = config(|s| s["headers"]["authorization"] = json!("Bearer synthetic-static"));
    let owned = "mcpServers:\n  - name: fixture\n    source: user\n";
    // Name, configuration, launchctl, source registry, exit, words or count.
    type Row<'a> = (&'a str, String, &'a str, Option<&'a str>, i32, &'a str);
    let rows: [Row; 10] = [
        (
            "control",
            plain.clone(),
            EMPTY_TOKEN,
            None,
            0,
            "\"changed\": 1",
        ),
        (
            "foreign-host",
            changed("url", json!("https://github.com.example.test/mcp")),
            EMPTY_TOKEN,
            None,
            0,
            "\"changed\": 0",
        ),
        (
            "already-helper",
            changed("headersHelper", json!("/owner/helper")),
            EMPTY_TOKEN,
            None,
            0,
            "\"changed\": 0",
        ),
        (
            "disabled",
            changed("enabled", json!(false)),
            EMPTY_TOKEN,
            None,
            0,
            "\"changed\": 0",
        ),
        (
            "launchd-unknown",
            plain.clone(),
            "exit 7",
            None,
            0,
            "\"changed\": 0",
        ),
        (
            "token-matches",
            plain.clone(),
            "echo synthetic-token",
            None,
            0,
            "\"changed\": 0",
        ),
        (
            "ambiguous-auth",
            twice,
            EMPTY_TOKEN,
            None,
            0,
            "\"changed\": 0",
        ),
        (
            "unreadable-registry",
            plain.clone(),
            EMPTY_TOKEN,
            Some("mcpServers: ["),
            2,
            "source ownership is unreadable",
        ),
        (
            "owned-connector",
            plain.clone(),
            EMPTY_TOKEN,
            Some(owned),
            2,
            "agentbrew owns this connector",
        ),
        (
            "other-connector",
            plain,
            EMPTY_TOKEN,
            Some("mcpServers:\n  - name: other\n    source: user\n"),
            0,
            "\"changed\": 1",
        ),
    ];
    for (name, text, probe, registry, want, words) in rows {
        let (home, path, file) = repair_home(&text, probe);
        if let Some(registry) = registry {
            let folder = home.base.join(".config/agentbrew");
            fs::create_dir_all(&folder).unwrap();
            fs::write(folder.join("state.yaml"), registry).unwrap();
        }
        let env = [
            ("PATH", path.as_str()),
            ("CAREERBREW_CLAUDE_CONFIG", file.as_str()),
        ];
        let (code, out, err) = home.run_with(NOW, &env, &FIX);
        assert_eq!(code, want, "{name}: {out}{err}");
        if want == 0 {
            let reply: Value = serde_json::from_str(&out).unwrap();
            let count = u64::from(matches!(name, "control" | "other-connector"));
            assert_eq!(reply["changed"], count, "{name}: {out}");
        } else {
            assert!(out.contains(words), "{name}: {out}");
        }
        let kept = fs::read_to_string(&file).unwrap() == text;
        assert_eq!(kept, words != "\"changed\": 1", "{name}");
    }
}

fn make_fifo(path: &Path) {
    assert!(Command::new("mkfifo").arg(path).status().unwrap().success());
}

#[test]
fn a_source_registered_while_the_file_is_prepared_stops_the_repair() {
    check_staged_conflict(false);
}

#[test]
fn a_late_owner_edit_survives_the_last_registry_check() {
    check_staged_conflict(true);
}

fn check_staged_conflict(edit: bool) {
    let text = config(|_| {});
    let (home, path, file) = repair_home(&text, EMPTY_TOKEN);
    let folder = home.base.join(".config/agentbrew");
    fs::create_dir_all(&folder).unwrap();
    let registry = folder.join("state.yaml");
    make_fifo(&registry);
    // The repair reads the registry three times; the last read is after the
    // new file is staged. Each read gets its own pipe, so no two answers mix.
    let shown = registry.clone();
    let changed = config(|s| s["owner_edit"] = json!(true));
    let replacement = changed.clone();
    let target = file.clone();
    let writer = std::thread::spawn(move || {
        let free = "mcpServers: []\n";
        let owned = "mcpServers:\n  - name: fixture\n    source: user\n";
        for (i, answer) in [free, free, if edit { free } else { owned }]
            .into_iter()
            .enumerate()
        {
            let mut pipe = fs::OpenOptions::new().write(true).open(&shown).unwrap();
            let next = shown.with_extension("next");
            make_fifo(&next);
            fs::rename(&next, &shown).unwrap();
            if edit && i == 2 {
                fs::write(&target, &replacement).unwrap();
            }
            pipe.write_all(answer.as_bytes()).unwrap();
        }
    });
    let env = [
        ("PATH", path.as_str()),
        ("CAREERBREW_CLAUDE_CONFIG", file.as_str()),
    ];
    let (code, out, err) = home.run_with(NOW, &env, &FIX);
    assert_eq!(code, 2, "{out}{err}");
    let reason = if edit {
        "changed during repair"
    } else {
        "agentbrew owns this connector"
    };
    assert!(out.contains(reason), "{out}");
    assert_eq!(
        fs::read_to_string(&file).unwrap(),
        if edit { changed } else { text }
    );
    writer.join().unwrap();
    for entry in fs::read_dir(&home.base).unwrap() {
        let name = entry.unwrap().file_name().into_string().unwrap();
        assert!(!name.ends_with(".tmp"), "{name}");
    }
}

#[test]
fn only_the_claude_preflight_offers_the_approved_repair() {
    let servers = json!({"fixture": server()});
    let facts = json!({"servers": {"fixture": {"vars": {"GITHUB_TOKEN": ""}}}});
    let safe = |host: &str| {
        let rows = preflight::check_rows(&servers, &facts, host);
        assert_eq!(rows[0]["ok"], false);
        rows[0]["safe"].as_str().unwrap().to_owned()
    };
    let claude = safe("claude");
    assert!(
        claude.contains("--fix --yes") && claude.contains("owner approves"),
        "{claude}"
    );
    let mut stale = json!({"servers":{"fixture":{"vars":{"GITHUB_TOKEN":"synthetic-old"},"github_token":"synthetic-new"}}});
    let advice = preflight::check_rows(&servers, &stale, "claude");
    assert!(advice[0]["safe"]
        .as_str()
        .unwrap()
        .contains("day start --fix --yes"));
    stale["servers"]["fixture"]["ownership_error"] = json!("sync source");
    assert_eq!(
        preflight::check_rows(&servers, &stale, "claude")[0]["safe"],
        "sync source"
    );
    let codex = safe("codex");
    assert!(!codex.contains("--fix"), "{codex}");
}

struct Served(Child, u16);

impl Drop for Served {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn request(served: &Served, method: &str, path: &str, body: &str) -> (String, Value) {
    let port = served.1;
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(60)))
        .unwrap();
    let length = body.len();
    write!(
        stream,
        "{method} {path} HTTP/1.0\r\nHost: 127.0.0.1:{port}\r\nX-Careerbrew-Token: {TOKEN}\r\nSec-Fetch-Site: same-origin\r\nContent-Type: application/json\r\nContent-Length: {length}\r\n\r\n{body}"
    )
    .unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    let (head, body) = answer.split_once("\r\n\r\n").unwrap();
    let status = head.split_whitespace().nth(1).unwrap().to_owned();
    (status, serde_json::from_str(body).unwrap_or(Value::Null))
}

#[test]
fn the_web_action_lists_the_repair_and_runs_it_only_when_confirmed() {
    let text = config(|_| {});
    let (home, path, file) = repair_home(&text, EMPTY_TOKEN);
    let checkout = home.base.join("checkout");
    fs::create_dir_all(checkout.join("web/dist")).unwrap();
    fs::write(checkout.join("web/dist/index.html"), "").unwrap();
    let mut child = Command::new(BIN)
        .args(["serve", "--port", "0"])
        .env_clear()
        .env("PATH", &path)
        .env("HOME", &home.base)
        .env("TZ", "UTC")
        .env(
            "CAREERBREW_HOME",
            careerbrew_vault::test_home::marked(&home.data),
        )
        .env("CAREERBREW_KEY_FILE", home.base.join("backup.key"))
        .env("CAREERBREW_NOW", NOW)
        .env("CAREERBREW_MODEL_SERVERS", "")
        .env("DO_NOT_TRACK", "1")
        .env("CAREERBREW_SERVE_TOKEN", TOKEN)
        .env("CAREERBREW_CLAUDE_CONFIG", &file)
        .env("CAREERBREW_NATIVE_REPO", &checkout)
        .env("CAREERBREW_NATIVE_PYTHON", "/nonexistent/python")
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut line = String::new();
    BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    let port = line.split("127.0.0.1:").nth(1).unwrap();
    let port = port.split('/').next().unwrap().parse().unwrap();
    let served = Served(child, port);

    let (_, catalog) = request(&served, "GET", "/api/actions", "");
    let rows = catalog
        .as_array()
        .or_else(|| catalog["actions"].as_array())
        .unwrap();
    let action = rows.iter().find(|row| row["name"] == "day.start").unwrap();
    let fix = action["args"]
        .as_array()
        .unwrap()
        .iter()
        .find(|arg| arg["name"] == "fix")
        .unwrap();
    for message in [&fix["help"], &action["confirm"]] {
        assert!(message
            .as_str()
            .unwrap()
            .contains("empty or differs from the gh login"));
    }
    for wanted in ["fix", "yes"] {
        let args = action["args"].as_array().unwrap();
        assert!(args.iter().any(|arg| arg["name"] == wanted), "{wanted}");
    }
    let body = r#"{"values": {"fix": true, "json": true}}"#;
    let (status, answer) = request(&served, "POST", "/api/actions/day.start", body);
    assert_eq!(status, "400", "{answer}");
    assert!(answer.to_string().contains("confirm to run it"), "{answer}");
    assert_eq!(fs::read_to_string(&file).unwrap(), text);
    let body = r#"{"values": {"fix": true, "json": true}, "confirm": true}"#;
    let (status, answer) = request(&served, "POST", "/api/actions/day.start", body);
    assert_eq!(status, "200", "{answer}");
    assert_eq!(answer["exit"], 0, "{answer}");
    let output: Value = serde_json::from_str(answer["output"].as_str().unwrap()).unwrap();
    assert_eq!(output["changed"], 1, "{answer}");
    assert!(
        answer["argv"]
            .as_array()
            .unwrap()
            .iter()
            .any(|arg| arg == "--yes"),
        "{answer}"
    );
}

#[test]
fn the_helper_works_after_the_launcher_that_made_it_is_removed() {
    let (home, path, file) = repair_home(&config(|_| {}), EMPTY_TOKEN);
    let folder = home.base.join("temporary launcher");
    fs::create_dir(&folder).unwrap();
    let launcher = folder.join("careerbrew-native");
    symlink(BIN, &launcher).unwrap();
    let done = Command::new(&launcher)
        .args(FIX)
        .env_clear()
        .env("PATH", &path)
        .env("HOME", &home.base)
        .env(
            "CAREERBREW_HOME",
            careerbrew_vault::test_home::marked(&home.data),
        )
        .env("CAREERBREW_CLAUDE_CONFIG", &file)
        .env("CAREERBREW_NOW", NOW)
        .env("DO_NOT_TRACK", "1")
        .output()
        .unwrap();
    assert!(done.status.success(), "{done:?}");
    fs::remove_file(&launcher).unwrap();
    let saved: Value = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
    let helper = saved["mcpServers"]["fixture"]["headersHelper"]
        .as_str()
        .unwrap();
    let got = Command::new("/bin/sh")
        .args(["-c", helper])
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", &home.base)
        .output()
        .unwrap();
    assert!(got.status.success(), "{got:?}");
    let header: Value = serde_json::from_slice(&got.stdout).unwrap();
    assert!(
        careerbrew_day::sha256_hex(header["Authorization"].as_str().unwrap())
            == careerbrew_day::sha256_hex("Bearer synthetic-token")
    );
}
