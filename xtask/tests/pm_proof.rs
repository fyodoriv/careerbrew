//! Replay PM proof evidence without starting a browser or importing the app.
#![cfg(unix)]
use regex::Regex;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    fs,
    os::unix::fs::{symlink, PermissionsExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::Duration,
};
use tempfile::TempDir;
use wait_timeout::ChildExt;

const TOOL: &str = env!("CARGO_BIN_EXE_pm-proof");
const SOURCES: &str = include_str!("../../tests/safety/issue373-sources.txt");
const RUNNER: &str = "tests/safety/run_issue_373_ui.sh";
const CHILD: &str = "tests/safety/issue373_ui_child.sh";

fn repo() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap()
}
fn put(path: impl AsRef<Path>, value: impl AsRef<[u8]>) {
    let path = path.as_ref();
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, value).unwrap();
}
fn script(path: &Path, body: &str) {
    put(path, format!("#!/bin/sh\n{body}\n"));
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}
fn read(path: PathBuf) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}
fn run(command: &mut Command) -> i32 {
    let mut child = command.stdin(Stdio::null()).spawn().unwrap();
    if let Some(exit) = child.wait_timeout(Duration::from_secs(20)).unwrap() {
        return exit.code().unwrap();
    }
    child.kill().unwrap();
    child.wait().unwrap();
    panic!("proof command timed out")
}

fn portability(browser_found: bool) {
    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path().canonicalize().unwrap();
    let root = base.join("checkout");
    let tools = base.join("alternate-tools");
    let browser = tools.join("browser");
    let node = tools.join("node");
    let python = root.join(".venv/bin/python");
    let metadata = root.join("target/debug/pm-proof");
    put(root.join(RUNNER), fs::read(repo().join(RUNNER)).unwrap());
    put(
        root.join(CHILD),
        r#"printf '%s\n' "$ISSUE373_NODE" "$ISSUE373_PYTHON" "$ISSUE373_BROWSER" "$ISSUE373_METADATA" >"$ISSUE373_RUN/selected"
"#,
    );
    fs::create_dir_all(root.join("web")).unwrap();
    for tool in [&browser, &python, &metadata] {
        script(tool, "exit 0");
    }
    script(
        &tools.join("cargo"),
        r#"[ "$*" = "build --quiet --offline --locked -p careerbrew-xtask --bin pm-proof" ]"#,
    );
    script(
        &node,
        if browser_found {
            r#"printf '%s\n' "$(dirname "$0")/browser""#
        } else {
            "exit 1"
        },
    );
    let code = run(Command::new("/bin/bash")
        .arg(root.join(RUNNER))
        .arg("geometry")
        .env_clear()
        .env("HOME", &base)
        .env("PATH", format!("{}:/usr/bin:/bin", tools.display())));
    let selections = fs::read_dir(root.join(".metrics/issue373/ui-runs"))
        .unwrap()
        .map(|entry| entry.unwrap().path().join("selected"))
        .filter(|path| path.exists())
        .collect::<Vec<_>>();
    if browser_found {
        assert_eq!(code, 0);
        assert_eq!(selections.len(), 1);
        let selected = fs::read_to_string(&selections[0]).unwrap();
        assert_eq!(
            selected.lines().map(PathBuf::from).collect::<Vec<_>>(),
            [node, python, browser, metadata]
        );
    } else {
        assert_ne!(code, 0);
        assert!(selections.is_empty());
    }
}
#[test]
fn alternate_checkout_tools() {
    portability(true);
}
#[test]
fn missing_browser_discovery() {
    portability(false);
}
#[test]
fn no_pinned_installation() {
    let home = Regex::new(r"/(?:Users|home)/[^/\s]+/").unwrap();
    for name in [
        RUNNER,
        CHILD,
        "tests/safety/issue373_web_server.sh",
        "xtask/src/bin/pm-proof.rs",
        "tests/safety/issue373-sources.txt",
        "web/playwright.issue373.config.ts",
    ] {
        let source = fs::read_to_string(repo().join(name)).unwrap();
        assert!(
            !home.is_match(&source) && !source.contains(".venv/lib/python3.12/"),
            "{name}"
        );
    }
}

struct Proof {
    _tmp: TempDir,
    root: PathBuf,
    dir: PathBuf,
    mode: &'static str,
}
impl Proof {
    fn new(mode: &'static str) -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp
            .path()
            .canonicalize()
            .unwrap()
            .join("checkout with spaces");
        let dir = root.join(".metrics/issue373/ui-runs/owned");
        put(dir.join(".owned-issue373-ui"), "registered373\n");
        for name in SOURCES.lines() {
            put(root.join(name), name);
        }
        put(root.join("tests/safety/issue373-sources.txt"), SOURCES);
        put(
            root.join(".venv/pyvenv.cfg"),
            "version_info = 3.13.2.final.0\n",
        );
        put(
            root.join(".venv/lib/python3.13/site-packages/careerbrew.pth"),
            "synthetic",
        );
        for name in [
            "node",
            "browser",
            ".venv/bin/python",
            "src/careerbrew/additional.py",
            "web/src/additional.css",
        ] {
            put(root.join(name), name);
        }
        Self {
            _tmp: tmp,
            root,
            dir,
            mode,
        }
    }
    fn command(&self) -> Command {
        let mut cmd = Command::new(TOOL);
        cmd.current_dir(&self.root)
            .env_clear()
            .env("ISSUE373_RUN", &self.dir)
            .env("ISSUE373_MODE", self.mode)
            .env("ISSUE373_NODE", self.root.join("node"))
            .env("ISSUE373_BROWSER", self.root.join("browser"))
            .env("ISSUE373_PYTHON", self.root.join(".venv/bin/python"));
        cmd
    }
    fn phase(&self, name: &str) -> i32 {
        run(self.command().arg(name))
    }
    fn seed(&self) {
        assert_eq!(self.phase("entry"), 0);
        let header = read(self.dir.join("launch-header.json"));
        let (cases, boundaries) = match self.mode {
            "primary" => (vec!["ascii"], 1),
            "dates" => (
                vec![
                    "ascii",
                    "unicode",
                    "legacy-missing",
                    "legacy-invalid",
                    "legacy-naive",
                    "legacy-unavailable",
                ],
                1,
            ),
            "geometry" => (vec!["crowded"], 8),
            _ => (vec!["crowded"], 4),
        };
        assert_eq!(header["scenarios"], json!(cases));
        assert_eq!(header["stage"], "before-build-and-app-import");
        assert_eq!(
            header["argv"]["servers"].as_array().unwrap().len(),
            cases.len()
        );
        assert_eq!(
            header["bounds"]["whole_Playwright_including_build_startup_ms"],
            600000
        );
        assert!(header["execution_result"].is_null());
        for name in SOURCES.lines().chain([
            "src/careerbrew/additional.py",
            "web/src/additional.css",
            ".venv/lib/python3.13/site-packages/careerbrew.pth",
        ]) {
            let hash = Sha256::digest(fs::read(self.root.join(name)).unwrap());
            assert_eq!(header["source_sha256"][name], format!("{hash:x}"));
        }
        for case in cases {
            put(
                self.dir.join(case).join("ready.json"),
                r#"{"identity":{"pid":15},"port":7}"#,
            );
            put(
                self.dir.join(case).join("terminal.json"),
                r#"{"identity":{"pid":15},"server_closed":true,"forbidden_attempts":[],"outcome":"owned-Playwright-SIGINT"}"#,
            );
        }
        put(self.dir.join("playwright.exit"), "0\n");
        put(
            self.dir.join("playwright.stderr"),
            "<launched> pid=7\n[pid=7] <process did exit: 0\n",
        );
        for index in 0..boundaries {
            put(
                self.dir
                    .join(format!("playwright/{index}/boundary-terminal.json")),
                r#"{"attempts":[],"errors":[]}"#,
            );
        }
    }
    fn terminal(&self, code: i32, errors: &[&str]) -> Value {
        assert_eq!(self.phase("terminal"), code, "{}", self.mode);
        let result = read(self.dir.join("terminal.json"));
        assert_eq!(result["errors"], json!(errors));
        assert_eq!(result["runner_exit"], code);
        result
    }
}

#[test]
fn seven_mode_matrix() {
    for mode in [
        "primary",
        "dates",
        "comfort",
        "geometry",
        "paint",
        "proof-before",
        "proof-after",
    ] {
        let proof = Proof::new(mode);
        proof.seed();
        let result = proof.terminal(0, &[]);
        assert_eq!(result["source_preserved"], true);
        assert_eq!(
            result["servers"].as_object().unwrap().len(),
            if mode == "dates" { 6 } else { 1 }
        );
        assert_ne!(proof.phase("terminal"), 0);
        assert_eq!(read(proof.dir.join("terminal.json")), result);
    }
}

#[test]
fn owned_startup_and_exclusive_records() {
    let proof = Proof::new("primary");
    let startup = |name: &str| {
        run(proof
            .command()
            .args(["startup", name])
            .arg(&proof.dir)
            .arg("37"))
    };
    assert_ne!(startup("unknown"), 0);
    assert_eq!(startup("ascii"), 0);
    assert_ne!(startup("ascii"), 0);
    let record = read(proof.dir.join("startup-ascii.json"));
    assert_eq!(record["pid"], 37);
    assert_eq!(record["mode"], "primary");
    assert!(record["started_ns"].as_u64().unwrap() > 0);
    assert_ne!(proof.phase("unknown"), 0);
    assert_ne!(Proof::new("unknown").phase("entry"), 0);
    let link = proof.dir.with_file_name("linked");
    symlink(&proof.dir, &link).unwrap();
    assert_ne!(
        run(proof.command().env("ISSUE373_RUN", link).arg("entry")),
        0
    );
    put(proof.dir.join(".owned-issue373-ui"), "other");
    assert_ne!(proof.phase("entry"), 0);
    assert!(!proof.dir.join("launch-header.json").exists());
}

#[test]
fn missing_or_inconsistent_evidence_fails() {
    for (file, value, error) in [
        (
            "playwright.stderr",
            "",
            "Playwright-processLauncher-launch-exit-correspondence",
        ),
        (
            "playwright.stderr",
            "<launched> pid=1\n[pid=2] <process did exit:",
            "Playwright-processLauncher-launch-exit-correspondence",
        ),
        (
            "playwright/extra/boundary-terminal.json",
            r#"{"attempts":[],"errors":[]}"#,
            "missing-case-boundary-record",
        ),
        (
            "playwright/0/boundary-terminal.json",
            r#"{"attempts":["synthetic"],"errors":[]}"#,
            "browser-boundary",
        ),
        (
            "playwright/0/boundary-terminal.json",
            r#"{"attempts":[],"errors":["synthetic"]}"#,
            "browser-boundary",
        ),
        (
            "ascii/ready.json",
            r#"{"identity":{"pid":16},"port":7}"#,
            "server-boundary-or-close:ascii",
        ),
        ("ascii/terminal.json", "{", "JSONDecodeError"),
        ("ascii/terminal.json", "{}", "KeyError"),
        ("playwright.exit", "bad", "ValueError"),
    ] {
        let proof = Proof::new("primary");
        proof.seed();
        put(proof.dir.join(file), value);
        proof.terminal(2, &[error]);
    }
    for (key, value) in [
        ("server_closed", json!(false)),
        ("forbidden_attempts", json!(["external"])),
        ("outcome", json!("unexpected")),
    ] {
        let proof = Proof::new("primary");
        proof.seed();
        let path = proof.dir.join("ascii/terminal.json");
        let mut terminal = read(path.clone());
        terminal[key] = value;
        put(path, terminal.to_string());
        proof.terminal(2, &["server-boundary-or-close:ascii"]);
    }
    let proof = Proof::new("primary");
    proof.seed();
    fs::remove_file(proof.dir.join("ascii/terminal.json")).unwrap();
    proof.terminal(2, &["FileNotFoundError"]);
}

#[test]
fn changing_the_pm_projection_test_invalidates_the_proof() {
    let proof = Proof::new("primary");
    proof.seed();
    put(
        proof.root.join("crates/cbcli/tests/pm_projection.rs"),
        "changed",
    );
    assert_eq!(
        proof.terminal(2, &["source-drift"])["source_preserved"],
        false
    );
}

#[test]
fn stale_or_changed_sources_and_real_exit() {
    let proof = Proof::new("paint");
    proof.seed();
    put(proof.dir.join("playwright.exit"), "7");
    assert_eq!(proof.terminal(7, &[])["actual_Playwright_exit"], 7);
    let proof = Proof::new("primary");
    proof.seed();
    put(proof.root.join("web/src/additional.css"), "changed");
    let path = proof.dir.join("launch-header.json");
    let mut header = read(path.clone());
    header["started_monotonic_ns"] = json!(-600_000_000_001_i64);
    put(path, header.to_string());
    assert_eq!(
        proof.terminal(2, &["whole-invocation-budget-exceeded", "source-drift"])
            ["source_preserved"],
        false
    );
    let proof = Proof::new("primary");
    symlink(
        proof.root.join("node"),
        proof.root.join("src/careerbrew/link.py"),
    )
    .unwrap();
    assert_ne!(proof.phase("entry"), 0);
}

#[test]
fn shell_handoff_checks_startup_through_shutdown() {
    let proof = Proof::new("primary");
    let root = &proof.root;
    for name in [RUNNER, CHILD, "tests/safety/issue373_web_server.sh"] {
        put(root.join(name), fs::read(repo().join(name)).unwrap());
    }
    script(&root.join("cargo"), "exit 0");
    script(&root.join("browser"), "exit 0");
    fs::create_dir_all(root.join("target/debug")).unwrap();
    symlink(TOOL, root.join("target/debug/pm-proof")).unwrap();
    script(
        &root.join("node"),
        r#"set -eu
case "$1" in
    -e) printf '%s\n' "$PWD/../browser" ;;
    node_modules/vite/bin/vite.js) exit 0 ;;
    node_modules/playwright/cli.js)
        /bin/bash ../tests/safety/issue373_web_server.sh ascii "$ISSUE373_RUN"
        echo '<launched> pid=7' >&2
        echo '[pid=7] <process did exit: 0' >&2
        mkdir -p "$ISSUE373_RUN/playwright/case"
        echo '{"attempts":[],"errors":[]}' > "$ISSUE373_RUN/playwright/case/boundary-terminal.json"
        exit 7 ;;
    *) exit 99 ;;
esac"#,
    );
    script(
        &root.join(".venv/bin/python"),
        r#"set -eu
[ "$4" = ascii ]
[ -s "$5/startup-ascii.json" ]
mkdir "$5/ascii"
echo '{"identity":{"pid":15},"port":7}' > "$5/ascii/ready.json"
echo '{"identity":{"pid":15},"server_closed":true,"forbidden_attempts":[],"outcome":"owned-Playwright-SIGINT"}' > "$5/ascii/terminal.json""#,
    );
    let status = run(Command::new("/bin/bash")
        .current_dir(root)
        .arg(RUNNER)
        .arg("primary")
        .env_clear()
        .env("HOME", root)
        .env("PATH", format!("{}:/usr/bin:/bin", root.display()))
        .stdout(Stdio::null()));
    assert_eq!(status, 7);
    let dir = fs::read_dir(proof.dir.parent().unwrap())
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|path| path.join("runner.exit").exists())
        .unwrap();
    assert_eq!(fs::read_to_string(dir.join("runner.exit")).unwrap(), "7\n");
    let terminal = read(dir.join("terminal.json"));
    assert_eq!(terminal["source_preserved"], true);
    assert_eq!(terminal["errors"], json!([]));
    assert_eq!(terminal["actual_Playwright_exit"], 7);
}
