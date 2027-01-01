//! G01–G03. Each case retains its own synthetic checkout, tool journal and
//! evidence under a unique temporary directory. Commands own separate sessions.
use super::{process_identity, stub};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    io::{self, Write},
    os::unix::{
        fs::{symlink, PermissionsExt},
        process::{CommandExt, ExitStatusExt},
    },
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use wait_timeout::ChildExt;

/// The error number of a signal-zero check of a group: 0 when it answers.
pub fn group_probe(pid: libc::pid_t) -> i32 {
    // SAFETY: signal zero only checks existence, including after reaping.
    if unsafe { libc::killpg(pid, 0) } == 0 {
        return 0;
    }
    io::Error::last_os_error().raw_os_error().unwrap_or(0)
}

/// None when `probe` says the group of a reaped leader is gone, else the
/// error number of the last check. A member can still be ending: macOS says
/// EPERM for a group of ended processes that nobody reaped yet (#1111). So
/// ask again for two seconds. A group that stays is still refused.
pub fn group_left(mut probe: impl FnMut() -> i32) -> Option<i32> {
    let start = std::time::Instant::now();
    loop {
        let error = probe();
        if error == libc::ESRCH {
            return None;
        }
        if start.elapsed() >= Duration::from_secs(2) {
            return Some(error);
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

// Frozen argument vectors. Compare argv boundaries again after each invocation.
type Vector = (&'static str, &'static str, &'static str);
const VECTORS: &[Vector] = &[
    (
        "cargo",
        "xtask check-activation-anchors",
        "activation-anchors",
    ),
    ("cargo", "xtask python-growth", "python-growth"),
    ("cargo", "xtask crate-layers", "crate-layers"),
    ("cargo", "xtask handover-ledger", "handover-ledger"),
    ("cargo", "xtask check-unit-test-map", "unit-test-map"),
    (
        "cargo",
        "xtask check-release-additions",
        "release-additions",
    ),
    ("cargo", "xtask learnings-table --check", "learnings"),
    ("cargo", "xtask check-sources", "sources"),
    ("cargo", "xtask handbook", "handbook"),
    ("cargo", "xtask ai-coverage", "ai-coverage"),
    ("cargo", "xtask check-stories", "stories"),
    (
        "cargo",
        "run --locked --quiet --bin check-card-code",
        "card-code",
    ),
    (
        "cargo",
        "run --locked --quiet --bin exercise-reference-runner -- --check",
        "exercises",
    ),
    ("cargo", "fmt --all --check", "format"),
    ("cargo", "clippy --all-targets -- -D warnings", "lint"),
    (
        "cargo",
        "clippy --workspace --all-targets --locked --offline -- -D warnings",
        "lint",
    ),
    ("cargo", "nextest --version", "runner"),
    ("cargo", "build --workspace --bins", "build"),
    ("cargo", "test --workspace --exclude careerbrew-cli", "unit"),
    (
        "cargo",
        "nextest run -p careerbrew-cli --no-fail-fast",
        "cli",
    ),
    ("cargo", "test --doc -p careerbrew-cli", "cli-doc"),
    ("cargo", "test --workspace --locked --offline", "unit"),
    (
        "cargo",
        "test --quiet --locked -p careerbrew-xtask --lib session_contract",
        "registry",
    ),
    ("uv", "run ruff format --check .", "python"),
    ("uv", "run ruff check .", "python"),
    ("uv", "run --quiet pyright --version", "python"),
    ("uv", "run pyright", "python"),
    ("cargo", "xtask gen-registry --check", "python"),
    ("native", "cards public-check", "python"),
    (
        "gitleaks",
        "git --no-banner --redact -l warn --log-opts=-20",
        "secrets",
    ),
];
const VALUES: &[(&str, &str)] = &[
    ("LANG", "C"),
    ("LC_ALL", "C"),
    ("TZ", "UTC"),
    ("USER", "synthetic"),
    ("LOGNAME", "synthetic"),
    ("PYTHONDONTWRITEBYTECODE", "1"),
    ("CAREERBREW_LLM", "off"),
    ("CAREERBREW_EVENTS", "off"),
    ("CAREERBREW_NOTIFY", "off"),
    ("CAREERBREW_POSTHOG_KEY", ""),
    ("DO_NOT_TRACK", "1"),
    ("GIT_CONFIG_NOSYSTEM", "1"),
    ("GIT_CONFIG_COUNT", "0"),
    ("GIT_ATTR_NOSYSTEM", "1"),
    ("GIT_TERMINAL_PROMPT", "0"),
    ("GIT_ALLOW_PROTOCOL", ""),
    ("GIT_PROTOCOL_FROM_USER", "0"),
    ("CARGO_NET_OFFLINE", "true"),
    ("RUSTUP_AUTO_INSTALL", "0"),
    ("RUSTUP_NO_UPDATE_CHECK", "1"),
    ("UV_OFFLINE", "1"),
    ("UV_NO_SYNC", "1"),
    ("UV_PYTHON_DOWNLOADS", "never"),
    ("CHECK_OFFLINE", "1"),
];
const PATHS: &[(&str, &str)] = &[
    ("HOME", "home"),
    ("TMPDIR", "tmp"),
    ("XDG_CONFIG_HOME", "config"),
    ("XDG_STATE_HOME", "state"),
    ("XDG_CACHE_HOME", "cache"),
    ("XDG_RUNTIME_DIR", "runtime"),
    ("XDG_DATA_HOME", "data-home"),
    ("CAREERBREW_HOME", "data"),
    ("CAREERBREW_KEY_FILE", "keys/key"),
    ("CAREERBREW_PAIR_KEY_FILE", "keys/pair"),
    ("CAREERBREW_BACKUP_DIRS", "backups"),
    ("CAREERBREW_COMMANDS_DIR", "commands"),
    ("CAREERBREW_CODEX_CONFIG", "clients/codex"),
    ("CAREERBREW_CLAUDE_CONFIG", "clients/claude"),
    ("GIT_CONFIG_GLOBAL", "git-global"),
    ("GIT_TEMPLATE_DIR", "git-templates"),
    ("CARGO_HOME", "cargo"),
    ("CARGO_TARGET_DIR", "target"),
    ("RUSTUP_HOME", "rustup"),
    ("RUST_CACHE_CALLS", "calls.tsv"),
];

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos() as u64
}

fn record(path: &Path, value: &Value) {
    let mut file = fs::File::create_new(path).unwrap();
    let raw = format!("{value:#}\n");
    file.write_all(raw.as_bytes()).unwrap();
    file.sync_all().unwrap();
    assert_eq!(fs::read_to_string(path).unwrap(), raw);
}

fn snapshot(dir: &Path) -> BTreeMap<PathBuf, (Vec<u8>, u32)> {
    let mut result = BTreeMap::new();
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.ends_with(".git") || path.ends_with(".metrics") {
            continue;
        }
        if path.is_dir() {
            result.extend(snapshot(&path));
        } else {
            result.insert(
                path.clone(),
                (
                    fs::read(&path).unwrap(),
                    path.metadata().unwrap().permissions().mode(),
                ),
            );
        }
    }
    result
}

struct Case {
    root: PathBuf,
    name: &'static str,
    fault: &'static str,
    native: &'static str,
    nonce: String,
    commands: Vec<Value>,
}

impl Drop for Case {
    fn drop(&mut self) {
        let dir = self.root.join("evidence");
        if !dir.join("observation.json").exists() {
            let data =
                json!({"case":self.name,"status":"unobserved-or-blocked","commands":self.commands});
            if let Ok(mut file) = fs::File::create_new(dir.join("unobserved-or-blocked.json")) {
                let _ = writeln!(file, "{data:#}");
                let _ = file.sync_all();
            }
        }
    }
}

impl Case {
    fn new(name: &'static str, fault: &'static str, native: &'static str) -> Self {
        let temp = tempfile::Builder::new()
            .prefix(&format!("{name}-"))
            .rand_bytes(24)
            .tempdir()
            .unwrap();
        fs::set_permissions(temp.path(), fs::Permissions::from_mode(0o700)).unwrap();
        let root = temp.keep().canonicalize().unwrap();
        let nonce = root.file_name().unwrap().to_str().unwrap().to_owned();
        fs::create_dir(root.join("evidence")).unwrap();
        let mut case = Self {
            root,
            name,
            fault,
            native,
            nonce,
            commands: vec![],
        };
        case.prepare();
        for args in [
            &["init", "-q", "-b", "main"][..],
            &["add", "-A"],
            &["commit", "-qm", "init"],
        ] {
            let mut request = vec![];
            if args[0] == "commit" {
                request.extend(["-c", "maintenance.auto=false"]);
            }
            request.extend_from_slice(args);
            let out = case.execute(&format!("git:{}", args[0]), "git", &request);
            assert!(out.status.success(), "{out:?}");
        }
        case
    }

    fn prepare(&self) {
        let root = &self.root;
        let bin = root.join("bin");
        let repo = root.join("repo");
        for dir in [
            "repo/scripts",
            "bin",
            "home",
            "config",
            "state",
            "cache",
            "tmp",
            "keys",
            "clients",
            "cargo",
            "rustup",
            "target",
            "git-templates",
            "runtime",
            "data-home",
            "backups",
            "commands",
        ] {
            fs::create_dir_all(root.join(dir)).unwrap();
        }
        fs::write(root.join("git-global"), "").unwrap();
        fs::write(root.join(".owned-rust-gate"), &self.nonce).unwrap();
        let mut tools = json!({});
        for name in [
            "bash", "sh", "env", "git", "dirname", "mkdir", "cat", "date", "cut", "paste",
            "shasum", "mktemp", "cp", "rm",
        ] {
            let resolved = ["/bin", "/usr/bin", "/opt/homebrew/bin", "/usr/local/bin"]
                .into_iter()
                .map(|base| Path::new(base).join(name))
                .find(|p| p.is_file())
                .unwrap()
                .canonicalize()
                .unwrap();
            assert_ne!(resolved.metadata().unwrap().permissions().mode() & 0o111, 0);
            symlink(&resolved, bin.join(name)).unwrap();
            tools[name] = json!({"resolved":resolved,"sha256":digest(&fs::read(&resolved).unwrap()),"basis":"observed-current"});
        }
        let mut scripts = json!({});
        for name in ["check.sh", "checksum.sh", "input-key.sh"] {
            let source = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../scripts")
                .join(name);
            assert!(source.is_file() && !source.is_symlink());
            fs::copy(&source, repo.join("scripts").join(name)).unwrap();
            scripts[name] = json!(digest(&fs::read(source).unwrap()));
        }
        for name in ["check-docs.sh", "leak-check.sh", "e2e.sh"] {
            stub(&repo.join("scripts").join(name), "exit 0");
        }
        for tool in ["uv", "cargo", "gitleaks", "native"] {
            let mut script = r#"{ printf '%s\t%s\t%s' "$RUST_CACHE_NONCE" "TOOL" "$#"
for value in "$@"; do printf '\t%s' "$value"; done
printf '\n'; } >> "$RUST_CACHE_CALLS"
case "$*" in
"#
            .replace("TOOL", tool);
            for (command, args, step) in VECTORS {
                if *command == tool {
                    script.push_str(&format!("\"{args}\") step={step};;\n"));
                }
            }
            script.push_str(&format!(
                "*) echo unregistered-{tool}-vector >&2; exit 96;;\nesac\n"
            ));
            script.push_str(
                r#"if [ "$step" = "$RUST_CACHE_FAULT" ]; then
  printf 'native-failure\t%s\t%s\n' "$RUST_CACHE_NONCE" "$step"
  exit 73
fi
exit 0"#,
            );
            // `native` is the checkout's scripts/native.sh, not a command on PATH.
            let path = match tool {
                "native" => repo.join("scripts/native.sh"),
                _ => bin.join(tool),
            };
            stub(&path, &script);
        }
        for (name, contents) in [
            (".gitignore", ".metrics/\n"),
            ("notes.txt", "one\n"),
            (
                "pyproject.toml",
                "[project]\nname = 'native-cache-fixture'\nversion = '0.0.0'\n",
            ),
            ("Cargo.toml", "[workspace]\nmembers = []\n"),
        ] {
            fs::write(repo.join(name), contents).unwrap();
        }
        let env = self.environment();
        record(
            &root.join("evidence/inputs.json"),
            &json!({
                "case":self.name,"nonce":self.nonce,"source_basis":"observed-current","scripts":scripts,"tools":tools,
                "fault_step":self.fault,"native_step_name":self.native,"environment_keys":env.keys().collect::<Vec<_>>(),
                "environment_scope":"fresh child environment and fixture-owned paths",
                "intended_scope":"real gate, input key, Git and POSIX tools with synthetic project tools"
            }),
        );
    }

    fn environment(&self) -> BTreeMap<&'static str, String> {
        let mut env: BTreeMap<_, _> = VALUES.iter().map(|&(k, v)| (k, v.to_owned())).collect();
        for &(key, rel) in PATHS {
            env.insert(key, self.root.join(rel).to_str().unwrap().to_owned());
        }
        env.insert("PATH", self.root.join("bin").to_str().unwrap().to_owned());
        env.insert("RUST_CACHE_NONCE", self.nonce.clone());
        env.insert("RUST_CACHE_FAULT", self.fault.to_owned());
        env.insert("GIT_AUTHOR_NAME", "Test".into());
        env.insert("GIT_AUTHOR_EMAIL", "test@example.com".into());
        env.insert("GIT_COMMITTER_NAME", "Test".into());
        env.insert("GIT_COMMITTER_EMAIL", "test@example.com".into());
        env
    }

    fn execute(&mut self, label: &str, tool: &str, args: &[&str]) -> Output {
        let prefix = self
            .root
            .join(format!("evidence/command-{:02}", self.commands.len() + 1));
        let stdout = fs::File::create_new(prefix.with_extension("stdout")).unwrap();
        let stderr = fs::File::create_new(prefix.with_extension("stderr")).unwrap();
        let started = now();
        let mut cmd = Command::new(self.root.join("bin").join(tool));
        cmd.args(args)
            .current_dir(self.root.join("repo"))
            .env_clear()
            .envs(self.environment())
            .stdin(Stdio::null())
            .stdout(stdout.try_clone().unwrap())
            .stderr(stderr.try_clone().unwrap());
        // SAFETY: the only pre-exec operation is the async-signal-safe setsid call.
        unsafe {
            cmd.pre_exec(|| {
                if libc::setsid() < 0 {
                    Err(io::Error::last_os_error())
                } else {
                    Ok(())
                }
            });
        }
        let mut child = cmd.spawn().unwrap();
        let pid = child.id() as libc::pid_t;
        // The pre-exec `setsid` succeeded, or spawn would have failed. A command
        // that already exited is accepted only with a verified exit (#1115).
        let (identity, pgid, sid) =
            process_identity::classify(pid, process_identity::os_lookup(pid), || {
                matches!(child.try_wait(), Ok(Some(_)))
            });
        let owned = identity.owned();
        let wait = child.wait_timeout(Duration::from_secs(600));
        let timeout = matches!(wait, Ok(None));
        let mut errors = Vec::new();
        if !owned {
            errors.push("unverified-group");
        }
        let mut term = false;
        let mut kill = false;
        let status = match wait {
            Ok(Some(status)) => status,
            other => {
                if other.is_err() {
                    errors.push("wait");
                }
                if owned {
                    // SAFETY: never signal a group after its leader was reaped.
                    unsafe {
                        term = libc::killpg(pid, libc::SIGTERM) == 0;
                        std::thread::sleep(Duration::from_secs(3));
                        kill = libc::killpg(pid, libc::SIGKILL) == 0;
                    }
                }
                if !kill {
                    let _ = child.kill();
                }
                child.wait().unwrap()
            }
        };
        let group_error = group_left(|| group_probe(pid));
        let absent = group_error.is_none();
        if !absent {
            errors.push("group-outlived-reaped-leader");
        }
        for file in [stdout, stderr] {
            if file.sync_all().is_err() {
                errors.push("flush");
            }
        }
        let entry = json!({"command":label,"started_ns":started,"ended_ns":now(),"pid":pid,"queried_pgid":pgid,"queried_sid":sid,
            "identity":identity.label(),"requested_new_session":true,"exit":status.code(),"signal":status.signal(),"timeout":timeout,"term":term,"kill":kill,
            "leader_reaped":true,"group_absent":absent,"group_error":group_error,"errors":errors});
        record(&prefix.with_extension("json"), &entry);
        self.commands.push(entry);
        assert!(
            errors.is_empty() && !timeout,
            "{label}: {errors:?}, timeout={timeout}"
        );
        Output {
            status,
            stdout: fs::read(prefix.with_extension("stdout")).unwrap(),
            stderr: fs::read(prefix.with_extension("stderr")).unwrap(),
        }
    }

    fn check(mut self) {
        let repo = self.root.join("repo");
        let before = snapshot(&repo);
        let run = self.execute("gate:fast", "bash", &["scripts/check.sh", "fast"]);
        assert_eq!(before, snapshot(&repo));
        let stdout = String::from_utf8(run.stdout).unwrap();
        let stderr = String::from_utf8(run.stderr).unwrap();
        assert!(!stderr.contains("unregistered-"), "{stderr}");
        let journal = fs::read_to_string(self.root.join("calls.tsv")).unwrap();
        let mut calls = vec![];
        let mut native_calls = 0;
        let mut observed = BTreeMap::new();
        for line in journal.lines() {
            let fields: Vec<_> = line.split('\t').collect();
            let [nonce, tool, argc, argv @ ..] = fields.as_slice() else {
                panic!("invalid command record")
            };
            assert_eq!(*nonce, self.nonce);
            assert_eq!(argc.parse::<usize>().unwrap(), argv.len());
            let &(_, args, step) = VECTORS
                .iter()
                .find(|(name, expected, _)| {
                    name == tool && expected.split(' ').eq(argv.iter().copied())
                })
                .unwrap_or_else(|| panic!("unexpected {line}"));
            if *tool == "uv" {
                *observed.entry(args).or_insert(0) += 1;
            }
            if *tool == "cargo" && step == self.fault {
                native_calls += 1;
            }
            calls.push(json!({"tool":tool,"argv":argv}));
        }
        for check in ["run ruff format --check .", "run ruff check ."] {
            assert_eq!(observed.get(check), Some(&1), "{journal}");
        }
        let legacy = ["format", "lint"];
        let cache = repo.join(".metrics/cache");
        for name in legacy {
            assert!(!cache.join(name).exists());
        }
        let events: Vec<Value> = fs::read_to_string(repo.join(".metrics/events.jsonl"))
            .unwrap()
            .lines()
            .map(|s| serde_json::from_str(s).unwrap())
            .collect();
        let failed = events
            .iter()
            .any(|e| e["name"] == self.native && e["ok"] == false);
        let hits = events
            .iter()
            .filter(|e| legacy.contains(&e["name"].as_str().unwrap()) && e["cached"] == true)
            .count();
        let marker = format!("native-failure\t{}\t{}\n", self.nonce, self.fault);
        let markers = stdout.matches(&marker).count();
        let uncached = !cache.join(self.native).exists();
        record(
            &self.root.join("evidence/observation.json"),
            &json!({
                "case":self.name,"gate_exit":run.status.code(),"native_target_calls":native_calls,
                "actual_failure_markers":markers,"native_failed_step_observed":failed,"native_success_cache_absent":uncached,
                "python_cache_keys":{},"legacy_cache_hits":hits,"source_inputs_preserved":true,"commands":self.commands,
                "gate_output_sha256":digest(stdout.as_bytes()),"gate_error_sha256":digest(stderr.as_bytes()),"tool_calls":calls
            }),
        );
        assert_eq!(
            (
                native_calls,
                markers,
                hits,
                run.status.code(),
                failed,
                uncached
            ),
            (1, 1, 0, Some(1), true, true),
            "{journal}\n{stdout}\n{stderr}"
        );
    }
}

#[test]
fn g01_python_format_does_not_hide_rustfmt() {
    Case::new("G01", "format", "rust-fmt").check();
}
#[test]
fn g02_python_lint_does_not_hide_clippy() {
    Case::new("G02", "lint", "rust-clippy").check();
}

#[test]
fn g03_python_checks_do_not_hide_cargo_test() {
    Case::new("G03", "unit", "rust-test").check();
}
