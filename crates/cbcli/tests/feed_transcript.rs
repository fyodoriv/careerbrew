//! #234 twins that the rust-13 `*-transcript` parity rows do not read: the
//! `feed_tool_sources` setting, the CLI text, Codex transcripts, and the
//! error texts. Each test owns the process environment while it holds `ENV`.
use careerbrew_feed::{cli, feed, transcript, ComponentProvider, Declaration, Result};
use serde_json::{json, Value};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

#[cfg(target_os = "linux")]
mod port_home;

static ENV: Mutex<()> = Mutex::new(());

const MAP: [&str; 3] = [
    "mcp__chat__*=chat",
    "mcp__tickets__*=tickets",
    "mcp__mail__*=mail",
];

fn lock() -> MutexGuard<'static, ()> {
    ENV.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// No live-feed health seam: the transcript store needs none of it.
struct NoTools;

impl ComponentProvider for NoTools {
    fn declaration(&self, _: &Path) -> Result<Declaration> {
        Ok(Declaration::default())
    }
    fn complete(&self, _: &Path, _: &[String], _: &Value) -> Result<()> {
        Ok(())
    }
    fn required_gaps(&self, _: &Path) -> Result<Vec<String>> {
        Ok(Vec::new())
    }
    fn track_fresh(&self, _: &[(Value, String)]) -> Result<()> {
        Ok(())
    }
}

/// A sealed synthetic data root; the clock is the rust-13 parity clock.
struct Home {
    _dir: tempfile::TempDir,
    base: PathBuf,
    root: PathBuf,
}

fn home() -> Home {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let root = base.join("data");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700)).unwrap();
    std::env::set_var("HOME", base.join("home"));
    std::env::set_var(
        "CAREERBREW_HOME",
        careerbrew_vault::test_home::marked(&root),
    );
    std::env::set_var("CAREERBREW_KEY_FILE", base.join("keys/backup.key"));
    std::env::set_var("CAREERBREW_EVENTS", "off");
    std::env::set_var("CAREERBREW_ENCRYPT", "on");
    std::env::set_var("CAREERBREW_NOTIFY", "off");
    std::env::set_var("CAREERBREW_NOW", "2026-10-21T16:00:00+00:00");
    std::env::set_var("TZ", "UTC");
    Home {
        _dir: dir,
        base,
        root,
    }
}

fn tool_map(home: &Home, entries: &[&str]) {
    let settings = json!({"feed_tool_sources": entries});
    careerbrew_feed::write_yaml(&home.root, "settings.yaml", &settings).unwrap();
}

fn copy_dir(source: &Path, target: &Path) {
    std::fs::create_dir_all(target).unwrap();
    for entry in std::fs::read_dir(source).unwrap() {
        let entry = entry.unwrap();
        let to = target.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &to);
        } else {
            std::fs::copy(entry.path(), to).unwrap();
        }
    }
}

/// The fixture transcript in a temp folder, its pointer made absolute as
/// Claude Code writes it, and the three-source tool map.
fn session(home: &Home) -> PathBuf {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/transcripts");
    let folder = home.base.join("projects/p");
    copy_dir(&fixtures.join("feed-cycle"), &folder.join("feed-cycle"));
    let path = folder.join("feed-cycle.jsonl");
    let text = std::fs::read_to_string(fixtures.join("feed-cycle.jsonl"))
        .unwrap()
        .replace("@DIR@", &folder.to_string_lossy());
    std::fs::write(&path, text).unwrap();
    tool_map(home, &MAP);
    path
}

fn store(home: &Home, path: &Path, since: &str) -> Value {
    transcript::store(&home.root, path, since, &NoTools).unwrap()
}

fn write_rows(path: &Path, rows: &[Value]) {
    let lines = rows.iter().map(Value::to_string).collect::<Vec<_>>();
    std::fs::write(path, lines.join("\n")).unwrap();
}

/// `config.set_value("feed_tool_sources", raw)` through the native settings rules.
fn set_tool_sources(raw: &str) -> Value {
    let vectors = json!({"vectors": [{"id": "set", "op": "set", "input": {"key": "feed_tool_sources", "raw": raw}}]});
    let report = careerbrew_purevec::run("settings", &vectors).unwrap();
    report["results"][0]["output"]["ok"].clone()
}

#[test]
fn a_short_title_with_a_term_is_saved_as_given() {
    let _guard = lock();
    let home = home();
    tool_map(&home, &MAP);
    let terms = home.root.join("sensitive-terms.txt");
    std::fs::write(&terms, "Zorblatt\n").unwrap();
    let path = home.base.join("batch.jsonl");
    let items = (0..12).map(|id| json!({
        "id":id.to_string(), "at":"2026-10-21T12:00:00Z",
        "title":if id == 0 {format!("{} Zorblatt","q".repeat(195))} else {"Keep Zorblatt\nSecond line".to_owned()}
    })).collect::<Vec<_>>();
    write_rows(
        &path,
        &[
            json!({"message":{"content":[{"type":"tool_use","id":"batch","name":"mcp__chat__list"}]}}),
            json!({"message":{"content":[{"type":"tool_result","tool_use_id":"batch","content":json!(items).to_string()}]}}),
        ],
    );
    #[cfg(target_os = "linux")]
    let watch = port_home::watch_reads(&terms);
    store(&home, &path, "");
    #[cfg(target_os = "linux")]
    port_home::assert_reads(watch, 1);
    let saved = feed::load(&home.root).unwrap();
    assert_eq!(saved.len(), 12);
    assert_eq!(
        saved
            .iter()
            .filter(|row| row["title"] == "Keep Zorblatt")
            .count(),
        11
    );
    let long = saved
        .iter()
        .find(|row| row["title"].as_str().unwrap().starts_with("qqqq"))
        .unwrap();
    assert!(!long["title"].as_str().unwrap().contains("Zorb"));
}

#[test]
fn the_setting_maps_tool_globs_to_feed_sources() {
    let set = set_tool_sources(&MAP.join(", "));
    let stored = set["value"]["v"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["v"].as_str().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(stored, MAP);
    let no_glob = set_tool_sources("mcp__chat__search");
    assert_eq!(no_glob["raised"], "ValueError");
    assert!(no_glob["message"].as_str().unwrap().contains("glob=source"));
    let bad_source = set_tool_sources("mcp__chat__*=Chat Room");
    assert_eq!(bad_source["raised"], "ValueError");
    assert!(bad_source["message"].as_str().unwrap().contains("source"));
}

#[test]
fn text_and_payload_stay_encrypted_and_out_of_the_ids() {
    let _env = lock();
    let home = home();
    let path = session(&home);
    store(&home, &path, "");
    for entry in std::fs::read_dir(home.root.join("work/feed")).unwrap() {
        let file = entry.unwrap().path();
        if file
            .extension()
            .is_some_and(|extension| extension == "jsonl")
        {
            let bytes = std::fs::read(&file).unwrap();
            let canary = b"CANARYCHAT";
            let plain = bytes.windows(canary.len()).any(|part| part == canary);
            assert!(!plain, "{} is plaintext on disk", file.display());
        }
    }
    let originals = feed::originals(&home.root).unwrap();
    let text = originals["chat:C1-1001"]["text"].as_str().unwrap();
    assert!(text.contains("Can you look"));
    for row in feed::load(&home.root).unwrap() {
        assert!(!row["id"].to_string().contains("CANARYCHAT"));
    }
}

#[test]
fn no_tool_map_is_an_error_with_the_fix() {
    let _env = lock();
    let home = home();
    let path = home.base.join("t.jsonl");
    std::fs::write(&path, "").unwrap();
    let error = transcript::store(&home.root, &path, "", &NoTools).unwrap_err();
    assert_eq!(error.class, "FeedError");
    assert!(error
        .message
        .contains("careerbrew config set feed_tool_sources"));
}

#[test]
fn cli_prints_counts_and_gaps_only_and_fails_on_a_gap() {
    let _env = lock();
    let home = home();
    let path = session(&home);
    let out = cli::transcript_command(&home.root, &path, "", &NoTools);
    assert_eq!(
        out["exit"], 1,
        "a source that stored nothing fails the cycle"
    );
    let stdout = out["stdout"].as_str().unwrap();
    assert!(
        stdout.contains("stored 4 new event(s), 0 updated, 0 already stored, 1 skipped"),
        "{stdout}"
    );
    assert!(stdout.contains("gap  mail: nothing stored this cycle"));
    let folder = path.parent().unwrap().to_string_lossy().into_owned();
    for secret in [
        "CANARYCHAT",
        "CANARYTICKET",
        "Can you look",
        folder.as_str(),
    ] {
        assert!(!stdout.contains(secret), "{secret}");
    }
    tool_map(&home, &["mcp__chat__*=chat"]);
    let out = cli::transcript_command(&home.root, &path, "", &NoTools);
    assert_eq!(out["exit"], 0, "{}", out["stdout"]);
}

/// The Claude transcript rewritten as Codex `response_item` rows.
fn as_response_items(path: &Path) -> Vec<Value> {
    let mut rows = Vec::new();
    for line in std::fs::read_to_string(path).unwrap().lines() {
        let row: Value = serde_json::from_str(line).unwrap();
        let content = row["message"]["content"].as_array().cloned();
        for block in content.unwrap_or_default() {
            let payload = match block["type"].as_str() {
                Some("tool_use") => {
                    json!({"type": "function_call", "name": block["name"], "call_id": block["id"], "arguments": "{}"})
                }
                Some("tool_result") => {
                    let is_error = block.get("is_error").cloned().unwrap_or(json!(false));
                    json!({"type": "function_call_output", "call_id": block["tool_use_id"], "output": block.get("content").cloned().unwrap_or(Value::Null), "is_error": is_error})
                }
                _ => continue,
            };
            let timestamp = row.get("timestamp").cloned().unwrap_or(Value::Null);
            rows.push(json!({"type": "response_item", "timestamp": timestamp, "payload": payload}));
        }
    }
    rows
}

#[test]
fn native_call_results_match_claude_feed_facts() {
    let _env = lock();
    let home = home();
    let path = session(&home);
    let original = store(&home, &path, "");
    let native = path.with_file_name("native.jsonl");
    write_rows(&native, &as_response_items(&path));
    let result = store(&home, &native, "");
    for key in ["stored", "replies", "errors", "pointers"] {
        assert_eq!(result[key], original[key], "{key}");
    }
    assert_eq!(
        (result["new"].as_i64(), result["already"].as_i64()),
        (Some(0), Some(4))
    );
    let quiet = store(&home, &native, "30m");
    assert_eq!(quiet["gaps"], json!(["chat", "tickets", "mail"]));
}

#[test]
fn native_input_text_result_pairs_and_quiet_sources() {
    let _env = lock();
    let home = home();
    tool_map(&home, &["mcp__mail__*=mail"]);
    let path = home.base.join("native.jsonl");
    write_rows(
        &path,
        &[
            json!({"type": "response_item", "payload": {"type": "function_call", "name": "mcp__mail__search", "call_id": "quiet", "arguments": "{}"}}),
            json!({"type": "response_item", "payload": {"type": "function_call_output", "call_id": "quiet", "output": [{"type": "input_text", "text": "{\"messages\": []}"}]}}),
        ],
    );
    let result = store(&home, &path, "");
    assert_eq!(result["gaps"], json!([]));
    assert_eq!(result["replies"], json!({"mail": 1}));
}

#[test]
fn an_unknown_transcript_format_names_the_unsupported_input() {
    let _env = lock();
    let home = home();
    let path = session(&home);
    std::fs::write(&path, "{\"type\":\"future_format\",\"payload\":{}}\n").unwrap();
    let error = transcript::store(&home.root, &path, "", &NoTools).unwrap_err();
    assert_eq!(error.class, "FeedError");
    assert!(error.message.contains("unsupported transcript format"));
}

#[test]
fn native_mcp_end_events_keep_quiet_and_error_distinct() {
    // Codex rust-v0.166.0 protocol.rs McpToolCallEndEvent / mcp.rs CallToolResult.
    let _env = lock();
    let home = home();
    tool_map(&home, &["mcp__mail__*=mail", "mcp__tickets__*=tickets"]);
    let path = home.base.join("native.jsonl");
    write_rows(
        &path,
        &[
            json!({"type": "event_msg", "timestamp": "2026-10-21T15:59:00Z", "payload": {"type": "mcp_tool_call_end", "call_id": "q", "invocation": {"server": "mail", "tool": "search", "arguments": {}}, "result": {"Ok": {"content": [{"type": "text", "text": "{\"messages\": []}"}]}}}}),
            json!({"type": "event_msg", "timestamp": "2026-10-21T15:59:00Z", "payload": {"type": "mcp_tool_call_end", "call_id": "e", "invocation": {"server": "tickets", "tool": "search", "arguments": {}}, "result": {"Err": "CANARY-NATIVE-ERROR"}}}),
        ],
    );
    let result = store(&home, &path, "");
    assert_eq!(result["replies"], json!({"mail": 1, "tickets": 1}));
    assert_eq!(result["errors"], 1);
    assert_eq!(result["gaps"], json!(["tickets"]));
    assert!(!result.to_string().contains("CANARY-NATIVE-ERROR"));
}
