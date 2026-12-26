//! The masked parity run of a `careerbrew start` with its refresh, shared by
//! the refresh suites. The refresh stamps its cursors and stats with the wall
//! clock and the process's CPU time, so those values are masked on both
//! sides: each `at`, `last_good`, `cpu_ms`, `rss_mb` and `cpu_history` in
//! `day/watch.json` and `day/cursors.json` (a sealed copy is compared by name
//! only), and `cpu_ms` and `rss_mb` in the `day.cycle` row. A masked number
//! keeps its form (an integer stays `0`, a float becomes `0.0`), so the
//! serialized type is still compared. Everything else must match byte for
//! byte. The native side has no Python (`CAREERBREW_NATIVE_PYTHON` names a
//! missing file).
use crate::common::*;
use crate::oracle::{self, prepare_setup};
use std::fs::OpenOptions;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::process::Command;
use std::time::Duration;

pub fn leak(text: String) -> &'static str {
    Box::leak(text.into_boxed_str())
}

/// A home for `setup`, with no Python on the native side and, unless
/// `notify` is set, `CAREERBREW_NOTIFY=off` (no pop-up on any side).
pub fn home(setup: Setup, notify: bool) -> Home {
    let mut h = prepare_setup(&setup);
    with_env(&mut h, "CAREERBREW_NATIVE_PYTHON", "/nonexistent/python");
    if notify {
        // Select the same notification backend on Linux and macOS.
        // The inbox pop-up invokes osascript separately on macOS.
        fake_tools(&mut h, &[("terminal-notifier", "exit 1")]);
    } else {
        with_env(&mut h, "CAREERBREW_NOTIFY", "off");
    }
    h
}

/// A number masked to zero in its own form: `0` for an integer, `0.0` for
/// a float; anything else is kept.
pub fn mask_number(item: &mut serde_json::Value) {
    if item.is_f64() {
        *item = serde_json::Value::from(0.0);
    } else if item.is_i64() || item.is_u64() {
        *item = serde_json::Value::from(0);
    }
}

/// Sets every clock and usage value in a JSON tree to a fixed one.
pub fn mask_json(value: &mut serde_json::Value) {
    match value {
        serde_json::Value::Object(map) => {
            for (name, item) in map.iter_mut() {
                match name.as_str() {
                    "at" => *item = serde_json::Value::String("<at>".into()),
                    // A clock of the run is masked; a planted value of
                    // another shape stays and must match as it is.
                    "last_good" => {
                        let text = item.as_str().unwrap_or_default();
                        if chrono::NaiveDateTime::parse_from_str(text, "%Y-%m-%dT%H:%M:%S").is_ok()
                        {
                            *item = serde_json::Value::String("<last_good>".into());
                        }
                    }
                    "cpu_ms" | "rss_mb" => mask_number(item),
                    "cpu_history" => {
                        if let serde_json::Value::Array(list) = item {
                            list.iter_mut().for_each(mask_number);
                        }
                    }
                    _ => mask_json(item),
                }
            }
        }
        serde_json::Value::Array(list) => list.iter_mut().for_each(mask_json),
        _ => {}
    }
}

/// The data-root files with the refresh's clock files masked.
pub fn masked_files(h: &Home) -> Vec<String> {
    let mut files = Vec::new();
    walk_with(&h.data, &h.data, &mut files, &h.aliases);
    let receipt = "osascript-argv.txt";
    let path = h.home.join(receipt);
    if path.exists() {
        files.push(file_line(receipt, &std::fs::read(path).unwrap()));
    }
    for line in files.iter_mut() {
        for rel in ["day/watch.json", "day/cursors.json"] {
            if !line.starts_with(&format!("{rel} ")) {
                continue;
            }
            let bytes = std::fs::read(h.data.join(rel)).unwrap();
            *line = if bytes.starts_with(b"gAAAAA") || bytes.starts_with(b"CBV1\n") {
                format!("{rel} sealed")
            } else {
                let mut value: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
                mask_json(&mut value);
                format!("{rel} {value}")
            };
        }
    }
    // A cache entry's name hashes the repository path, which differs on
    // every run, and its text holds the time.
    for line in files.iter_mut() {
        let Some(rel) = line.strip_prefix("cache/") else {
            continue;
        };
        let rel = rel.split(' ').next().unwrap();
        let bytes = std::fs::read(h.data.join("cache").join(rel)).unwrap();
        *line = if bytes.starts_with(b"gAAAAA") || bytes.starts_with(b"CBV1\n") {
            "cache/entry sealed".into()
        } else {
            let mut value: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
            value.as_object_mut().unwrap().remove("at");
            format!("cache/entry {value}")
        };
    }
    files.sort();
    files
}

/// A repository in the home with commits of today, by the wanted author and
/// by another one, and a merge commit; then the snapshot each run restores.
pub fn git_home(h: &Home) {
    let repo = h.home.join("sample-repo");
    std::fs::create_dir_all(&repo).unwrap();
    let commit = |file: &str, message: &str, more: &[&str]| {
        std::fs::write(repo.join(file), "x = 1\n").unwrap();
        git(&repo, &["add", file]);
        git(&repo, &[&["commit", "-qm", message], more].concat());
    };
    git(&repo, &["init", "-q"]);
    git(&repo, &["symbolic-ref", "HEAD", "refs/heads/main"]);
    commit("parser.py", "feat: ship the parser cleanup (#7)", &[]);
    commit(
        "other.py",
        "chore: another author's commit",
        &["--author=other <other@example.invalid>"],
    );
    git(&repo, &["checkout", "-qb", "side"]);
    commit("side.py", "fix: a side change", &[]);
    git(&repo, &["checkout", "-q", "main"]);
    commit("main.py", "docs: a main change", &[]);
    git(
        &repo,
        &[
            "merge",
            "-q",
            "--no-ff",
            "side",
            "-m",
            "Merge the side branch",
        ],
    );
    snapshot_home(h);
}

/// `git` with a fixed identity and fixed dates, so each run has the same ids.
fn git(repo: &std::path::Path, args: &[&str]) {
    let done = Command::new("git")
        .args(["-c", "user.name=fixture"])
        .args(["-c", "user.email=sample@example.invalid"])
        // Background maintenance would change the repository while a test
        // copies it.
        .args(["-c", "maintenance.auto=false", "-c", "gc.auto=0"])
        .args(args)
        .current_dir(repo)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_DATE", "2026-11-30T08:00:00-05:00")
        .env("GIT_COMMITTER_DATE", "2026-11-30T08:00:00-05:00")
        .status()
        .unwrap();
    assert!(done.success(), "git {args:?}");
}

fn snapshot_home(h: &Home) {
    let live = h.home.parent().unwrap();
    let snap = live.with_file_name("snap");
    std::fs::remove_dir_all(&snap).unwrap();
    copy_tree(live, &snap);
}

/// An event row with the cycle's usage values masked: `*` for an integer,
/// `*.*` for a float, so the serialized form is still compared.
pub fn mask_event(row: &str) -> String {
    if !row.contains("day.cycle") {
        return row.to_owned();
    }
    row.split(';')
        .map(|part| {
            if part.starts_with("cpu_ms\"") || part.starts_with("rss_mb\"") {
                let (name, value) = part.split_once(':').unwrap();
                let form = if value.contains(['.', 'e', 'E']) {
                    "*.*"
                } else {
                    "*"
                };
                format!("{name}: {form}")
            } else {
                part.to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join(";")
}

/// `day watch once` prints the process's CPU time and peak memory after the
/// count of new results: those two are masked.
pub fn mask_usage(stdout: String) -> String {
    match stdout.split_once(", ") {
        Some((count, _)) if count.starts_with("cycle: ") => format!("{count}, <usage>\n"),
        _ => stdout,
    }
}

/// One run, with `day/watch.lock` held by this test process when `locked`
/// (to `watch.running()` a watcher is running), then masked.
pub fn run(h: &Home, args: &[&str], side: &Side, locked: bool) -> Observed {
    restore(h);
    let lock = locked.then(|| {
        let day = h.data.join("day");
        std::fs::create_dir_all(&day).unwrap();
        let lock = OpenOptions::new()
            .create(true)
            .append(true)
            .open(day.join("watch.lock"))
            .unwrap();
        lock.lock().unwrap();
        lock
    });
    let output = match side {
        Side::Python => python(h, args)
            .env("CAREERBREW_NATIVE", "off")
            .output()
            .unwrap(),
        Side::Console => python(h, args)
            .env("CAREERBREW_NATIVE_BIN", &h.console_bin)
            .output()
            .unwrap(),
        Side::Native => {
            let mut cmd = Command::new(BIN);
            cmd.args(args);
            base(&mut cmd, h);
            cmd.output().unwrap()
        }
    };
    if let Some(lock) = lock {
        lock.unlock().unwrap();
    }
    let events = std::fs::read_to_string(h.data.join("logs/events.jsonl"))
        .unwrap_or_default()
        .lines()
        .map(|row| mask_event(&normalize(row)))
        .collect();
    Observed {
        code: output.status.code(),
        stdout: mask_usage(portable(
            String::from_utf8(output.stdout).unwrap(),
            &h.aliases,
        )),
        files: masked_files(h),
        events,
    }
}

/// Python, native and the console script give the same masked result, and
/// the native binary serves the run itself.
pub fn same(h: &Home, args: &[&str], locked: bool, label: &str) {
    let start = oracle::start_with(h, args, |name, text| {
        if !matches!(name, "day/watch.json" | "day/cursors.json") {
            return text;
        }
        let mut value = serde_json::from_str(&text).unwrap();
        mask_json(&mut value);
        value.to_string()
    });
    let mut want = oracle::answer(
        &format!("refresh/{label}"),
        serde_json::json!([start, locked]),
        || {
            let expected = run(h, args, &Side::Python, locked);
            let console = run(h, args, &Side::Console, locked);
            assert_eq!(
                console, expected,
                "{label}: {args:?} via the console script"
            );
            serde_json::json!({"args":args,"locked":locked,"python":oracle::result(&expected)})
        },
    );
    assert_eq!(want["args"], serde_json::json!(args));
    assert_eq!(want["locked"], locked);
    let direct = run(h, args, &Side::Native, locked);
    assert_eq!(direct.code, Some(0), "{label}: {}", direct.stdout);
    assert!(
        direct.events.iter().any(|e| e.contains("day.cycle")),
        "{label}: no cycle"
    );
    if label == "notice" {
        let files = want["python"]["files"].as_array_mut().unwrap();
        let receipt =
            |v: &serde_json::Value| v.as_str().unwrap().starts_with("osascript-argv.txt ");
        assert!(
            files.iter().any(receipt),
            "record the notification on macOS"
        );
        if !cfg!(target_os = "macos") {
            files.retain(|line| !receipt(line));
        }
    }
    assert_eq!(
        oracle::result(&direct),
        want["python"],
        "{label}: {args:?} natively"
    );
}

/// The first start in an empty data folder: `init`, every source, the
/// rebuild with the goal proposal for the top gap, the page that lists it.
/// Move all six cursors past their refresh interval without changing
/// whether the synthetic home is sealed.
pub fn age_cursors(h: &Home) {
    use careerbrew_vault::canon::{insert, Canon};
    let keys = |create| {
        careerbrew_vault::synthetic::key_for_data(&h.data, std::path::Path::new(&h.key), create)
    };
    let store =
        careerbrew_vault::store::Store::new(&h.data, !h.data.join(".plaintext").exists(), &keys);
    let path = h.data.join("day/cursors.json");
    let mut value = store.read_json(&path, Canon::Null, false).unwrap();
    let Canon::Map(cursors) = &mut value else {
        panic!("missing cursors")
    };
    assert_eq!(cursors.len(), 6);
    // Cursors have no offset. Age them in the same zone as the child
    // processes so a host east of UTC cannot put them in the future.
    let old = (chrono::Utc::now() - chrono::Duration::hours(2))
        .format("%Y-%m-%dT%H:%M:%S")
        .to_string();
    for (_, cursor) in cursors {
        let Canon::Map(fields) = cursor else {
            panic!("invalid cursor")
        };
        insert(fields, Canon::Str("at".into()), Canon::Str(old.clone()));
    }
    store.write_json(&path, &value).unwrap();
    let _ = std::fs::remove_file(h.data.join("logs/events.jsonl"));
    let live = h.home.parent().unwrap();
    let snap = live.with_file_name("snap");
    std::fs::remove_dir_all(&snap).unwrap();
    copy_tree(live, &snap);
}

/// The saved token of `fake_web`'s home.
pub const TOKEN: &str =
    "{\n  \"created\": \"2026-11-29T07:00:00+00:00\",\n  \"token\": \"synthetic_token_0123456789abcdef\"\n}";

/// A stand-in for a running careerbrew web app: every request gets
/// `200 {"ok": true}`, which is all `server._ping` checks.
pub fn fake_web() -> u16 {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else {
                continue;
            };
            std::thread::spawn(move || {
                let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                let mut got = Vec::new();
                let mut buf = [0u8; 4096];
                while !got.windows(4).any(|w| w == b"\r\n\r\n") {
                    match stream.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => got.extend_from_slice(&buf[..n]),
                    }
                }
                let body = b"{\"ok\": true}";
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(body);
            });
        }
    });
    port
}
