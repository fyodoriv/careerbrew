//! Seven synthetic selection histories. Each owns its Git checkout and child reports.
use serde_json::{json, Value};
use std::{
    fs,
    os::unix::fs::symlink,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    thread,
    time::{Duration, Instant},
};
use wait_timeout::ChildExt;

const A: &str = "tests/unit/test_alpha.py";
const B: &str = "tests/unit/test_beta.py";
const C: &str = "tests/unit/test_other.py";
const VENV: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../.venv");

fn invoke(cmd: &mut Command) -> Output {
    let mut child = cmd
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    if child
        .wait_timeout(Duration::from_secs(120))
        .unwrap()
        .is_none()
    {
        let _ = child.kill();
        let _ = child.wait();
        panic!("selection timed out");
    }
    child.wait_with_output().unwrap()
}

struct Repo {
    tmp: tempfile::TempDir,
    root: PathBuf,
}

impl Repo {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap().join("repo");
        fs::create_dir(&root).unwrap();
        let r = Self { tmp, root };
        r.git(&["init", "-q"]);
        r.git(&["config", "user.name", "Synthetic Test"]);
        r.git(&["config", "user.email", "fixture@example.test"]);
        r
    }
    fn command(&self, tool: &str) -> Command {
        let mut cmd = Command::new(tool);
        cmd.env_clear()
            .current_dir(&self.root)
            .env("HOME", self.tmp.path())
            .env("PATH", "/usr/bin:/bin")
            .env("LC_ALL", "C")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_ALLOW_PROTOCOL", "")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("PYTEST_DISABLE_PLUGIN_AUTOLOAD", "1")
            .env("VIRTUAL_ENV", VENV)
            .stdin(Stdio::null());
        cmd
    }
    fn git(&self, args: &[&str]) -> String {
        let out = invoke(self.command("git").args(args));
        assert!(out.status.success(), "{out:?}");
        String::from_utf8(out.stdout).unwrap().trim_end().to_owned()
    }
    fn write(&self, path: &str, body: &str) {
        let path = self.root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, body).unwrap();
    }
    fn remove(&self, path: &str) {
        fs::remove_file(self.root.join(path)).unwrap();
    }
    fn commit(&self) -> String {
        self.git(&["add", "--", "tests"]);
        self.git(&["add", "--update"]);
        self.git(&["commit", "-qm", "test: synthetic history"]);
        self.git(&["rev-parse", "HEAD"])
    }
    fn baseline(&self, sources: [&str; 3]) -> String {
        for (path, body) in [A, B, C].into_iter().zip(sources) {
            self.write(path, &format!("{body}\n"));
        }
        self.commit()
    }
    fn selector(&self) -> Command {
        self.command(env!("CARGO_BIN_EXE_tests-affected"))
    }
    fn check(&self, args: &[&str], expected: &[&str]) {
        let out = invoke(self.selector().args(args));
        assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
        assert_eq!(
            String::from_utf8(out.stdout)
                .unwrap()
                .lines()
                .collect::<Vec<_>>(),
            expected
        );
    }
}

#[test]
fn union_of_staged_working_new_and_committed_changes() {
    let repo = Repo::new();
    repo.write(".gitignore", "ignored.md\n");
    for path in ["notes with spaces.md", "working.md", "committed.md"] {
        repo.write(path, "before");
    }
    repo.git(&[
        "add",
        "--",
        ".gitignore",
        "notes with spaces.md",
        "working.md",
        "committed.md",
    ]);
    let base = repo.baseline([
        r#"name = "notes with spaces.md""#,
        r#"name = "working.md""#,
        r#"names = ("committed.md", "ignored.md", "untracked.md")"#,
    ]);
    repo.write("committed.md", "after");
    repo.commit();
    repo.check(&[], &[]);
    repo.write("notes with spaces.md", "staged");
    repo.git(&["add", "--", "notes with spaces.md"]);
    repo.check(&[], &[A]);
    repo.write("working.md", "unstaged");
    repo.check(&[], &[A, B]);
    repo.write("ignored.md", "ignored");
    repo.check(&[], &[A, B]);
    repo.check(&[&base], &[A, B, C]);
    repo.write("untracked.md", "untracked");
    repo.check(&[], &[A, B, C]);
}

#[test]
fn edited_module_shared_helper_and_deletion() {
    let repo = Repo::new();
    repo.write("tests/unit/helper.py", "value = 1\n");
    repo.baseline([""; 3]);
    repo.write(A, "# edited\n");
    repo.check(&[], &[A]);
    repo.write("tests/unit/helper.py", "value = 2\n");
    repo.check(&[], &[A, B, C]);
    repo.write("tests/unit/helper.py", "value = 1\n");
    repo.remove(B);
    repo.check(&[], &[A, C]);
}

#[test]
fn literals_joins_globs_and_skill_directory() {
    let repo = Repo::new();
    repo.baseline([
        "direct = 'docs/one.md'\njoined = ROOT / 'docs' / 'two.md'",
        "pattern = (ROOT / 'docs' / 'recipes').glob('*.md')",
        "pattern = (ROOT / 'docs' / 'nested').rglob('*.md')\nskill = 'skills/local-review'",
    ]);
    for (path, expected) in [
        ("docs/one.md", A),
        ("docs/two.md", A),
        ("docs/recipes/sample.md", B),
        ("docs/nested/direct.md", C),
        ("docs/nested/deeper/sample.md", C),
        ("skills/local-review/notes.md", C),
    ] {
        repo.write(path, "changed");
        repo.check(&[], &[expected]);
        repo.remove(path);
    }
    repo.write("docs/recipes/deeper/no.md", "outside single segment");
    repo.check(&[], &[]);
}

#[test]
fn imported_and_literal_script_dependencies() {
    let repo = Repo::new();
    let script = "DATA = ROOT / 'config' / 'input.tsv'\n";
    repo.write("scripts/generate.py", script);
    repo.write(
        "scripts/read.sh",
        "cat < \"${ROOT}/config/shell data.tsv\"\ncat < \"$ROOT/ROOT-DATA.md\"\n",
    );
    for name in ["config/input.tsv", "config/shell data.tsv", "ROOT-DATA.md"] {
        repo.write(name, "before\n");
    }
    repo.git(&["add", "--", "scripts", "config", "ROOT-DATA.md"]);
    repo.baseline([
        "from scripts import generate",
        "source = 'scripts/generate.py'",
        "source = 'scripts/read.sh'",
    ]);
    repo.write("scripts/generate.py", &format!("# change\n{script}"));
    repo.check(&[], &[A, B]);
    repo.write("scripts/generate.py", script);
    for (path, expected) in [
        ("config/input.tsv", &[A, B][..]),
        ("config/shell data.tsv", &[C]),
        ("ROOT-DATA.md", &[C]),
    ] {
        repo.write(path, "after\n");
        repo.check(&[], expected);
        repo.write(path, "before\n");
    }
}

#[test]
fn unknown_edits_and_parse_failures_fall_back_to_all_tests() {
    let repo = Repo::new();
    repo.write("scripts/check.py", "value = 1\n");
    repo.git(&["add", "--", "scripts/check.py"]);
    repo.baseline([""; 3]);
    repo.write("unmatched.md", "no readers");
    repo.check(&[], &[]);
    repo.write("unknown.cfg", "no readers");
    repo.check(&[], &[A, B, C]);
    repo.remove("unknown.cfg");
    repo.write("scripts/check.py", "if invalid syntax\n");
    repo.check(&[], &[A, B, C]);
}

#[test]
fn invalid_ref_and_forbidden_reads() {
    let repo = Repo::new();
    repo.baseline(["path = 'private/secret.md'", "", ""]);
    let result = invoke(repo.selector().arg("missing-ref-359"));
    assert_eq!(result.status.code(), Some(2));
    assert!(result.stdout.is_empty());
    let target = repo.tmp.path().join("forbidden.py");
    fs::write(&target, "path = 'unmatched.md'\n").unwrap();
    repo.write("private/secret.md", "synthetic only");
    repo.check(&[], &[A, B, C]);
    repo.remove("private/secret.md");
    fs::create_dir(repo.root.join("scripts")).unwrap();
    for path in ["scripts/unsafe.py", "tests/unit/test_symlink.py"] {
        symlink(&target, repo.root.join(path)).unwrap();
        repo.check(&[], &[A, B, C]);
        repo.remove(path);
    }
    symlink(&target, repo.root.join("tests/conftest.py")).unwrap();
    let blocked = invoke(repo.selector().arg("--run"));
    assert_eq!(blocked.status.code(), Some(2));
    assert!(String::from_utf8(blocked.stderr)
        .unwrap()
        .contains("could not start"));
}

#[test]
fn only_selected_tests_overlap_and_cancellation_reaps_the_child() {
    // Retired with Python (#304): it runs the pytest selector.
    if careerbrew_xtask::project::retired_here() {
        return;
    }
    let repo = Repo::new();
    repo.write(".gitignore", ".pytest_cache/\n");
    repo.git(&["add", "--", ".gitignore"]);
    repo.baseline([""; 3]);
    let child = r#"import json, os, pathlib, sys, time
def test_registered_child():
    stem = pathlib.Path(__file__).stem
    reports = pathlib.Path.home()
    (reports / (stem + ".json")).write_text(json.dumps({"argv": sys.orig_argv, "pid": os.getpid(), "python": sys.executable}))
    deadline = time.monotonic() + 60
    while not all((reports / (name + ".json")).exists() for name in ("test_alpha","test_beta")):
        assert time.monotonic() < deadline
        time.sleep(0.01)
    (reports / (stem + ".overlap")).touch()
    assert stem != "test_beta", "registered synthetic child failure"
"#;
    repo.write(A, child);
    repo.write(B, child);
    let out = invoke(repo.selector().arg("--run"));
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    let reports = repo.tmp.path();
    let mut pids = Vec::new();
    for module in [A, B] {
        let stem = Path::new(module).file_stem().unwrap().to_str().unwrap();
        assert!(reports.join(format!("{stem}.overlap")).is_file(), "{out:?}");
        let record: Value =
            serde_json::from_slice(&fs::read(reports.join(format!("{stem}.json"))).unwrap())
                .unwrap();
        let argv = record["argv"].as_array().unwrap();
        assert_eq!(
            json!(&argv[1..]),
            json!([
                "-I",
                "-B",
                "-m",
                "pytest",
                "-q",
                "--confcutdir",
                repo.root,
                module
            ])
        );
        assert_eq!(
            Path::new(record["python"].as_str().unwrap())
                .canonicalize()
                .unwrap(),
            Path::new(VENV).join("bin/python").canonicalize().unwrap()
        );
        pids.push(record["pid"].as_u64().unwrap());
    }
    assert_ne!(pids[0], pids[1]);
    assert!(!reports.join("test_other.json").exists());
    repo.write(B, "\n");
    repo.write(
        A,
        r#"import os, pathlib, signal, time
def test_cancelled_child():
    reports = pathlib.Path.home()
    def stopped(_number, _frame):
        (reports / "child.terminated").touch()
        raise SystemExit(77)
    signal.signal(signal.SIGTERM, stopped)
    (reports / "child.ready").write_text(str(os.getpid()))
    time.sleep(90)
    raise AssertionError("selector did not cancel its child")
"#,
    );
    let mut parent = repo
        .selector()
        .arg("--run")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let start = Instant::now();
    let ready = reports.join("child.ready");
    while !ready.exists() && start.elapsed() < Duration::from_secs(60) {
        assert!(parent.try_wait().unwrap().is_none());
        thread::sleep(Duration::from_millis(20));
    }
    // SAFETY: the selector is our unreaped child.
    assert_eq!(unsafe { libc::kill(parent.id() as i32, libc::SIGTERM) }, 0);
    let Some(status) = parent.wait_timeout(Duration::from_secs(6)).unwrap() else {
        let _ = parent.kill();
        let _ = parent.wait();
        panic!("selector did not stop");
    };
    assert_eq!(status.code(), Some(130));
    assert!(reports.join("child.terminated").is_file());
    let pid = fs::read_to_string(ready).unwrap().parse::<i32>().unwrap();
    // Signal zero probes for an unreaped process without changing it.
    assert_eq!(unsafe { libc::kill(pid, 0) }, -1);
    assert_eq!(
        std::io::Error::last_os_error().raw_os_error(),
        Some(libc::ESRCH)
    );
}

#[test]
fn reader_refuses_links_and_non_public_components_before_opening() {
    use careerbrew_xtask::python_source::read;
    let repo = Repo::new();
    for path in [
        "private/missing.py",
        "scripts/private/missing.py",
        "data/missing.py",
        "../missing.py",
        ".git/config",
        "/missing.py",
    ] {
        // A missing forbidden path must fail validation before any lookup.
        assert_eq!(
            read(&repo.root, path).unwrap_err().kind(),
            std::io::ErrorKind::Other
        );
    }
    repo.write("source.py", "synthetic");
    symlink("source.py", repo.root.join("unsafe.py")).unwrap();
    symlink(&repo.root, repo.root.join("alias")).unwrap();
    assert!(read(&repo.root, "unsafe.py").is_err());
    assert!(read(&repo.root, "alias/source.py").is_err());
    assert_eq!(read(&repo.root, "source.py").unwrap(), "synthetic");
}
