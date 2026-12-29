//! `ops run` output from the web app, `tests/unit/test_issue_718.py` (#718,
//! #2075). Synthetic data only.

use careerbrew_web::{actions_run, json};
use serde_json::Value;
use std::fs::{self, File};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

const BIN: &str = env!("CARGO_BIN_EXE_careerbrew-native");

/// A plain home with a synthetic career-ops checkout, a stored web token and
/// an `npm` that runs `body`.
fn home(body: &str) -> tempfile::TempDir {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path();
    for dir in ["data/day", "code", "bin"] {
        fs::create_dir_all(path.join(dir)).unwrap();
    }
    fs::write(path.join("data/.plaintext"), "").unwrap();
    fs::write(
        path.join("data/settings.yaml"),
        "timezone: Etc/UTC\nweb_token_max_days: 36500\n",
    )
    .unwrap();
    fs::write(
        path.join("data/day/web-token.json"),
        r#"{"token":"synthetic-open-token-0123456789","created":"2026-11-20T09:00:00+00:00"}"#,
    )
    .unwrap();
    fs::write(path.join("code/package.json"), "{}").unwrap();
    let npm = path.join("bin/npm");
    fs::write(&npm, format!("#!/bin/sh\n{body}")).unwrap();
    fs::set_permissions(npm, fs::Permissions::from_mode(0o755)).unwrap();
    temp
}

fn variables(home: &Path) -> Vec<(&'static str, String)> {
    let at = |rel: &str| home.join(rel).display().to_string();
    vec![
        ("HOME", home.display().to_string()),
        ("PATH", format!("{}:/usr/bin:/bin", at("bin"))),
        (
            "CAREERBREW_HOME",
            careerbrew_vault::test_home::marked(at("data")),
        ),
        ("CAREERBREW_KEY_FILE", at("synthetic.key")),
        ("CAREERBREW_CAREER_OPS_DIR", at("code")),
        ("CAREERBREW_EVENTS", "off".into()),
        ("CAREERBREW_NOW", "2026-11-20T10:00:00+00:00".into()),
        ("DO_NOT_TRACK", "1".into()),
        ("TZ", "UTC".into()),
    ]
}

/// The web app's run of `ops.run`: the server's own call.
fn web_run() -> Value {
    let body = serde_json::json!({
        "values": {"script": "scan", "args": "remote"},
        "confirm": true,
    });
    let answer = actions_run::post("/api/actions/ops.run", &body)
        .expect("handed to Python")
        .unwrap();
    serde_json::from_str(&json::dumps(&answer)).unwrap()
}

/// Which file the server's standard output is.
fn server_stdout() -> String {
    // SAFETY: fstat fills the zeroed struct for an open descriptor.
    let stat = unsafe {
        let mut stat: libc::stat = std::mem::zeroed();
        assert_eq!(libc::fstat(1, &mut stat), 0);
        stat
    };
    format!("{}:{}", stat.st_dev, stat.st_ino)
}

/// One test: the web server's call reads process variables.
#[test]
fn a_web_run_captures_the_script_and_leaves_the_server_stdout_alone() {
    let temp = home("echo \"scan: 3 new ($*)\"\necho 'warn: one board timed out' >&2\nexit 4\n");
    for (key, value) in variables(temp.path()) {
        std::env::set_var(key, value);
    }
    std::env::set_var("CAREERBREW_NATIVE_BIN", BIN);
    let result = web_run();
    assert_eq!(result["exit"], 4, "{result}");
    // Intentional difference from Python (#3275). Keep both streams off the failed response.
    assert_eq!(result["argv"], serde_json::json!([]));
    assert_eq!(
        result["output"],
        "error: ops run failed. Run `careerbrew ops coverage` and check the script name."
    );
    fs::write(
        temp.path().join("bin/npm"),
        "#!/bin/sh\necho \"scan: 3 new ($*)\"\necho 'warn: one board timed out' >&2\n",
    )
    .unwrap();
    let result = web_run();
    assert_eq!(result["exit"], 0, "{result}");
    let output = result["output"].as_str().unwrap();
    assert!(
        output.contains("scan: 3 new (run --silent scan -- remote)"),
        "{output}"
    );
    assert!(output.contains("warn: one board timed out"), "{output}");

    // US-138: the owner sees the original short answer in the web app.
    fs::write(temp.path().join("data/sensitive-terms.txt"), "Zorblatt\n").unwrap();
    fs::write(
        temp.path().join("bin/npm"),
        "#!/bin/sh\necho 'Zorblatt gap'\n",
    )
    .unwrap();
    assert_eq!(web_run()["output"], "Zorblatt gap\n");

    // While one run is captured, the server keeps its own standard output,
    // and the script writes to a file of its own.
    let temp = home(
        ": > \"$HOME/started\"\nn=0\nwhile [ ! -f \"$HOME/go\" ] && [ $n -lt 600 ]; do sleep 0.05; n=$((n+1)); done\n[ -f /dev/stdout ] && echo own-file\n",
    );
    for (key, value) in variables(temp.path()) {
        std::env::set_var(key, value);
    }
    let before = server_stdout();
    let running = std::thread::spawn(web_run);
    let limit = Instant::now() + Duration::from_secs(20);
    while !temp.path().join("started").exists() {
        assert!(Instant::now() < limit, "the script did not start");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(server_stdout(), before);
    fs::write(temp.path().join("go"), "").unwrap();
    let result = running.join().unwrap();
    assert_eq!(result["output"], "own-file\n", "{result}");
    assert_eq!(server_stdout(), before);
}

fn ops_run(home: &Path) -> Command {
    let mut command = Command::new(BIN);
    command
        .args(["ops", "run", "scan"])
        .env_clear()
        .envs(variables(home));
    command
}

/// With `via` `ui`, the script's two streams reach the caller's standard
/// output in the order written, through careerbrew.
#[test]
fn a_captured_run_gives_the_script_one_private_stream_and_writes_it_out() {
    let temp =
        home("[ -f /dev/stdout ] && echo own-file\necho to-err >&2\necho 'scan: 3 new'\nexit 3\n");
    let out = ops_run(temp.path())
        .env("CAREERBREW_NATIVE_VIA", "ui")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(3), "{out:?}");
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "own-file\nto-err\nscan: 3 new\n"
    );
    assert_eq!(String::from_utf8_lossy(&out.stderr), "");
}

#[test]
fn a_terminal_run_lets_the_script_keep_the_callers_streams() {
    // The script reads its own lines back from the caller's files while it runs:
    // a captured and replayed stream would leave them empty until it ends.
    let temp = home(
        "echo to-out\necho to-err >&2\ngrep -q to-out \"$HOME/out.txt\" && echo same-out\ngrep -q to-err \"$HOME/err.txt\" && echo same-err >&2\n",
    );
    let out = temp.path().join("out.txt");
    let err = temp.path().join("err.txt");
    let status = ops_run(temp.path())
        .stdout(File::create(&out).unwrap())
        .stderr(File::create(&err).unwrap())
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(0));
    let out = fs::read_to_string(out).unwrap();
    let err = fs::read_to_string(err).unwrap();
    assert!(out.contains("to-out") && !out.contains("to-err"), "{out}");
    assert!(err.contains("to-err"), "{err}");
    assert!(out.contains("same-out"), "{out}");
    assert!(err.contains("same-err"), "{err}");
}
