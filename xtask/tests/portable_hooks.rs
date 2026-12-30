//! Portable dispatch and pinned native Git hook qualification.
#![cfg(unix)]

use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    env,
    fs::{self, File, OpenOptions, Permissions},
    io::{self, Write},
    os::unix::{
        fs::{symlink, DirBuilderExt, MetadataExt, PermissionsExt},
        process::{CommandExt, ExitStatusExt},
    },
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus, Stdio},
    thread::sleep,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use wait_timeout::ChildExt;

// These limits are hang guards, not speed checks: every wait ends as soon as its
// condition holds. They stay wide so a run paused or slowed on a loaded Mac does
// not fail on wall-clock time (#794).
const SETTLE: Duration = Duration::from_secs(60);
const STEP: Duration = Duration::from_millis(20);
const GRACE: Duration = Duration::from_secs(30);
const COMMAND_LIMIT: Duration = Duration::from_secs(120);

fn sha(bytes: impl AsRef<[u8]>) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn retain(path: PathBuf, value: &Value) -> io::Result<()> {
    let mut bytes = serde_json::to_vec_pretty(value)?;
    bytes.push(b'\n');
    let mut file = File::create_new(&path)?;
    file.write_all(&bytes)?;
    file.sync_all()?;
    if fs::read(path)? != bytes {
        return Err(io::Error::other("evidence read-back differs"));
    }
    Ok(())
}

fn files(base: &Path) -> Value {
    fn collect(base: &Path, folder: &Path, out: &mut Value) {
        for entry in fs::read_dir(folder).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            if entry.file_type().unwrap().is_dir() {
                collect(base, &path, out);
            } else if path.is_file() {
                let m = path.metadata().unwrap();
                out[path.strip_prefix(base).unwrap().to_str().unwrap()] = json!({
                    "sha256":sha(fs::read(&path).unwrap()),"mode":m.mode() & 0o7777,
                    "mtime_ns":m.mtime()*1_000_000_000+m.mtime_nsec()
                });
            }
        }
    }
    let mut out = json!({});
    collect(base, base, &mut out);
    out
}

fn executable(name: &str) -> PathBuf {
    env::split_paths(&env::var_os("PATH").unwrap())
        .map(|p| p.join(name))
        .find(|p| p.is_file() && p.metadata().unwrap().mode() & 0o111 != 0)
        .expect("required ordinary tool unavailable")
        .canonicalize()
        .unwrap()
}

fn quote(path: &Path) -> String {
    format!("'{}'", path.to_str().unwrap().replace('\'', "'\\''"))
}

fn log(tag: &str) -> String {
    format!(
        r#"printf '{tag}\t%s' "$#" >>"$HOOK_PORTABLE_CALLS"
if [ "$#" -gt 0 ]; then printf "\t%s" "$@" >>"$HOOK_PORTABLE_CALLS"; fi
printf "\n" >>"$HOOK_PORTABLE_CALLS"
"#
    )
}

// A case owns a miniature repository, its environment and a retained ledger.
struct Fixture {
    case: &'static str,
    root: PathBuf,
    env: BTreeMap<String, String>,
    commands: Vec<Value>,
    effective: Option<PathBuf>,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        if let Err(e) = retain(
            self.root.join("retention.json"),
            &json!({
                "schema":1,"case":self.case,"commands":self.commands,"evidence_retained":true,
                "cleanup_scope":"direct-owned-standalone-sessions","outer_mode":"held-until-qualified-adapter"
            }),
        ) {
            if !std::thread::panicking() {
                panic!("retention failed: {e}");
            }
            eprintln!("retention failed: {e}");
        }
    }
}

impl Fixture {
    fn script(&self, path: &str, body: &str) {
        let path = self.root.join(path);
        let bash = fs::read_link(self.root.join("bin/bash")).unwrap();
        fs::write(
            &path,
            format!("#!{}\nset -euo pipefail\n{body}", bash.display()),
        )
        .unwrap();
        fs::set_permissions(path, Permissions::from_mode(0o700)).unwrap();
    }

    fn new(case: &'static str) -> Self {
        assert!(
            env::var_os("CAREERBREW_TEST_DIAGNOSTIC_OWNER").is_none(),
            "outer-owner adapter qualification pending"
        );
        let checkout = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .canonicalize()
            .unwrap();
        let mut retained = checkout.clone();
        for part in [".metrics", "issue327-portable", "retained"] {
            retained.push(part);
            assert!(!retained.is_symlink());
            fs::create_dir_all(&retained).unwrap();
        }
        assert!(retained.canonicalize().unwrap().starts_with(&checkout));
        let root = tempfile::Builder::new()
            .prefix(&format!("{case}-"))
            .tempdir_in(retained)
            .unwrap()
            .keep();
        fs::set_permissions(&root, Permissions::from_mode(0o700)).unwrap();
        let mut f = Self {
            case,
            root,
            env: BTreeMap::new(),
            commands: vec![],
            effective: None,
        };
        let root = &f.root;
        fs::write(root.join(".owned-327-portable"), case).unwrap();
        for part in [
            "repo",
            "home",
            "bin",
            "evidence",
            "tmp",
            "templates",
            "xdg-config",
            "xdg-state",
            "xdg-cache",
            "xdg-data",
            "home/global-hooks",
            "home/local-hooks",
        ] {
            fs::DirBuilder::new()
                .mode(0o700)
                .create(root.join(part))
                .unwrap();
        }
        fs::write(root.join("calls.tsv"), "").unwrap();
        let mut tools = json!({});
        for name in [
            "bash", "sh", "env", "dirname", "mkdir", "chmod", "cp", "git",
        ] {
            let path = executable(name);
            tools[name] = json!({"resolved":path,"sha256":sha(fs::read(&path).unwrap())});
            if name != "git" {
                symlink(path, root.join("bin").join(name)).unwrap();
            }
        }
        for path in [
            "home/global-hooks/pre-commit",
            "home/local-hooks/pre-commit",
        ] {
            f.script(path, "exit 95\n");
        }
        let global = root.join("home/global-hooks");
        let local = root.join("home/local-hooks");
        let config = |path: &Path| format!("[core]\n\thooksPath = {}\n", path.display());
        if matches!(case, "U01" | "U02" | "U08") {
            f.effective = Some(global);
        }
        fs::write(
            root.join("home/gitconfig"),
            f.effective.as_deref().map(config).unwrap_or_default(),
        )
        .unwrap();
        for (key, path) in [
            ("HOME", "home"),
            ("PATH", "bin"),
            ("TMPDIR", "tmp"),
            ("XDG_CONFIG_HOME", "xdg-config"),
            ("XDG_CACHE_HOME", "xdg-cache"),
            ("XDG_STATE_HOME", "xdg-state"),
            ("XDG_DATA_HOME", "xdg-data"),
            ("GIT_CONFIG_GLOBAL", "home/gitconfig"),
            ("GIT_TEMPLATE_DIR", "templates"),
            ("HOOK_PORTABLE_CALLS", "calls.tsv"),
        ] {
            f.env
                .insert(key.into(), root.join(path).to_str().unwrap().into());
        }
        for (key, value) in [
            ("LANG", "C"),
            ("LC_ALL", "C"),
            ("TZ", "UTC"),
            ("GIT_CONFIG_SYSTEM", "/dev/null"),
            ("GIT_CONFIG_NOSYSTEM", "1"),
            ("GIT_CONFIG_COUNT", "0"),
            ("GIT_ATTR_NOSYSTEM", "1"),
            ("GIT_TERMINAL_PROMPT", "0"),
            ("GIT_OPTIONAL_LOCKS", "0"),
            ("GIT_ALLOW_PROTOCOL", ""),
            ("GIT_PROTOCOL_FROM_USER", "0"),
            ("SETUP_SKIP_DEPS", "1"),
        ] {
            f.env.insert(key.into(), value.into());
        }
        let git = quote(Path::new(tools["git"]["resolved"].as_str().unwrap()));
        f.script("bin/git",&format!(r#"{}case "$#:${{1-}}:${{2-}}:${{3-}}:${{4-}}" in
"3:init:-q:--initial-branch=main:"|"3:config:--get:core.hooksPath:"|"4:config:--local:--get:core.hooksPath"|"4:config:--global:--get:core.hooksPath"|"2:rev-parse:--show-toplevel::") ;;
*) exit 96;;
esac
exec {git} "$@"
"#,log("git")));
        let mut source = json!({});
        for name in [
            "scripts/setup.sh",
            "scripts/telemetry-install.sh",
            "hooks/pre-commit",
            "lefthook.yml",
        ] {
            let path = checkout.join(name);
            assert!(!path.is_symlink() && path.canonicalize().unwrap().starts_with(&checkout));
            let raw = fs::read(path).unwrap();
            source[name] = json!(sha(&raw));
            let target = root.join("repo").join(name);
            fs::create_dir_all(target.parent().unwrap()).unwrap();
            fs::write(&target, &raw).unwrap();
            fs::set_permissions(
                &target,
                Permissions::from_mode(if name.ends_with(".yml") { 0o600 } else { 0o700 }),
            )
            .unwrap();
            assert_eq!(fs::read(target).unwrap(), raw);
        }
        for (path, tag, args, status) in [
            ("repo/scripts/install-launcher.sh", "launcher", "", 0),
            (
                "repo/scripts/doctor.sh",
                "doctor",
                "--contributor",
                if case == "U08" { 9 } else { 0 },
            ),
            ("repo/scripts/leak-check.sh", "leaks", "--staged", 0),
            ("repo/scripts/check-docs.sh", "docs", "", 0),
            (
                "repo/scripts/check-xtask-sources.sh",
                "xtask-sources",
                "",
                0,
            ),
            ("repo/scripts/check-commit-files.sh", "commit-files", "", 0),
            (
                "bin/gitleaks",
                "secrets",
                "git --staged --no-banner --redact -l warn",
                if case == "U07" {
                    9
                } else if case == "failed" {
                    7
                } else {
                    0
                },
            ),
        ] {
            f.script(
                path,
                &format!(
                    "{}[ \"$#\" -eq {} ] && [ \"$*\" = '{args}' ] || exit 96\nexit {status}\n",
                    log(tag),
                    args.split_whitespace().count()
                ),
            );
        }
        if !matches!(case, "U06" | "U07") {
            f.script("bin/lefthook",&format!(r#"{}case "$#:${{1-}}:${{2-}}:${{3-}}" in "1:install::"|"3:run:--no-auto-install:pre-commit") ;; *) exit 96;; esac
printf 'portable dispatch stub\n'
exit {}
"#,log("lefthook"),if case=="U05"{7}else{0}));
        }
        let env_text = f
            .env
            .iter()
            .map(|(k, v)| format!("{}: {}", json!(k), json!(v)))
            .collect::<Vec<_>>()
            .join(", ");
        retain(root.join("evidence/inputs.json"),&json!({
            "schema":1,"case":case,"source_basis":"observed-current","reviewed":false,
            "source_sha256":source,"tools":tools,"env_keys":f.env.keys().collect::<Vec<_>>(),
            "env_sha256":sha(format!("{{{env_text}}}")),"fixture_files":files(&root.join("bin")),
            "lifecycle":"standalone-direct-owned-session","native_qualification":false
        })).unwrap();
        assert_eq!(f.execute(Action::Init).code, 0);
        if case == "U02" {
            OpenOptions::new()
                .append(true)
                .open(f.root.join("repo/.git/config"))
                .unwrap()
                .write_all(config(&local).as_bytes())
                .unwrap();
            f.effective = Some(local);
        }
        let query = f.execute(Action::Effective);
        assert_eq!(query.code, i32::from(f.effective.is_none()));
        assert_eq!(
            query.stdout.trim(),
            f.effective
                .as_deref()
                .unwrap_or(Path::new(""))
                .to_str()
                .unwrap()
        );
        f
    }

    fn execute(&mut self, action: Action<'_>) -> ResultRecord {
        self.run(action, SETTLE, probe)
            .expect("owned command lifecycle/evidence failed")
    }

    fn run(
        &mut self,
        action: Action<'_>,
        settle: Duration,
        check: impl FnMut(i32) -> io::Result<()>,
    ) -> io::Result<ResultRecord> {
        self.run_with(action, settle, check, |cmd, out, err| {
            cmd.stdout(out).stderr(err).spawn()
        })
    }

    // Replace only process creation. Both children use the same command,
    // owned descriptors, supervision, flush and terminal evidence.
    fn run_with<C: Owned>(
        &mut self,
        action: Action<'_>,
        settle: Duration,
        mut check: impl FnMut(i32) -> io::Result<()>,
        spawn: impl FnOnce(&mut Command, File, File) -> io::Result<C>,
    ) -> io::Result<ResultRecord> {
        let (label, tool, args): (_, _, &[&str]) = match action {
            Action::Git(args) => ("git", "git", args),
            Action::Init => ("init", "git", &["init", "-q", "--initial-branch=main"]),
            Action::Effective => ("effective", "git", &["config", "--get", "core.hooksPath"]),
            Action::Setup => ("measured", "bash", &["scripts/setup.sh"]),
            Action::Commit => ("measured", "bash", &["hooks/pre-commit"]),
        };
        let bin = self.root.join("bin").join(tool);
        let stem = self
            .root
            .join("evidence")
            .join(format!("{:02}-{label}", self.commands.len() + 1));
        let stdout = stem.with_extension("stdout");
        let stderr = stem.with_extension("stderr");
        let mut record = json!({
            "label":label,"argv":([&[bin.to_str().unwrap()][..],args].concat()),
            "started_ns":now(),"ended_ns":null,"pid":null,"pgid":null,"sid":null,"exit":null,
            "timeout":false,"leader_reaped":false,"group_absent":null,"signals":[],"errors":[]
        });
        let launch = || -> io::Result<_> {
            let out = File::create_new(&stdout)?;
            let err = File::create_new(&stderr)?;
            let mut cmd = Command::new(bin);
            cmd.args(args)
                .current_dir(self.root.join("repo"))
                .env_clear()
                .envs(&self.env)
                .stdin(Stdio::null());
            // SAFETY: only async-signal-safe setsid and errno access before exec.
            unsafe {
                cmd.pre_exec(|| {
                    if libc::setsid() < 0 {
                        Err(io::Error::last_os_error())
                    } else {
                        Ok(())
                    }
                });
            }
            Ok((
                spawn(&mut cmd, out.try_clone()?, err.try_clone()?)?,
                out,
                err,
            ))
        };
        match launch() {
            Err(e) => error(&mut record, "launch-or-wait", &e),
            Ok((mut child, out, err)) => {
                supervise(&mut child, &mut record, settle, &mut check);
                for file in [out, err] {
                    if let Err(e) = file.sync_all() {
                        error(&mut record, "output-flush", &e);
                    }
                }
            }
        }
        record["ended_ns"] = json!(now());
        self.finish(record, &stem)
    }

    fn finish(&mut self, record: Value, stem: &Path) -> io::Result<ResultRecord> {
        let stdout = stem.with_extension("stdout");
        let stderr = stem.with_extension("stderr");
        self.commands.push(record.clone());
        retain(stem.with_extension("json"), &record)?;
        if record["errors"] != json!([])
            || record["timeout"] != false
            || record["leader_reaped"] != true
            || record["group_absent"] != true
        {
            return Err(io::Error::other(format!(
                "lifecycle/evidence failed: {}",
                record["errors"]
            )));
        }
        Ok(ResultRecord {
            code: record["exit"].as_i64().unwrap() as i32,
            stdout: fs::read_to_string(stdout)?,
            stderr: fs::read_to_string(stderr)?,
            calls: vec![],
        })
    }

    fn snapshot(&self) -> Value {
        json!({"repo_files":files(&self.root.join("repo")),"home_files":files(&self.root.join("home")),"tool_files":files(&self.root.join("bin"))})
    }

    fn measure(&mut self) -> ResultRecord {
        let before = self.snapshot();
        let journal = self.root.join("calls.tsv");
        let earlier = fs::read_to_string(&journal).unwrap();
        let setup = matches!(self.case, "U01" | "U02" | "U03" | "U08");
        let mut result = self.execute(if setup { Action::Setup } else { Action::Commit });
        result.calls = fs::read_to_string(journal)
            .unwrap()
            .strip_prefix(&earlier)
            .unwrap()
            .lines()
            .map(str::to_owned)
            .collect();
        let after = self.snapshot();
        retain(self.root.join("evidence/preservation.json"),&json!({
            "before":before,"after":after,"actual_exit":result.code,
            "actual_calls":result.calls.iter().map(|s|s.split('\t').collect::<Vec<_>>()).collect::<Vec<_>>(),
            "stdout_sha256":sha(&result.stdout),"stderr_sha256":sha(&result.stderr)
        })).unwrap();
        assert_eq!(
            before, after,
            "configured routes or source fixture files changed"
        );
        assert!(!self.root.join("repo/.env").exists());
        if setup {
            let dir = self.root.join("repo/private");
            assert!(dir.is_dir() && fs::read_dir(&dir).unwrap().next().is_none());
            assert_eq!(dir.metadata().unwrap().mode() & 0o7777, 0o700);
        }
        result
    }
}

enum Action<'a> {
    Git(&'a [&'a str]),
    Init,
    Effective,
    Setup,
    Commit,
}
#[derive(Debug)]
struct ResultRecord {
    code: i32,
    stdout: String,
    stderr: String,
    calls: Vec<String>,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos() as u64
}

fn fail(record: &mut Value, message: &str) {
    record["errors"]
        .as_array_mut()
        .unwrap()
        .push(json!(message));
}
fn error(record: &mut Value, context: &str, e: &io::Error) {
    let kind = if e.kind() == io::ErrorKind::PermissionDenied {
        "PermissionError".to_owned()
    } else {
        format!("{:?}", e.kind())
    };
    fail(record, &format!("{context}:{kind}"));
}

fn probe(pid: i32) -> io::Result<()> {
    // SAFETY: signal zero checks existence without signalling any process.
    if unsafe { libc::killpg(pid, 0) } < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

// A departing peer can still answer signal zero after the leader is reaped.
// On macOS a zombie-only group can instead return EPERM.
fn alive(
    pid: i32,
    reaped: bool,
    settle: Duration,
    check: &mut impl FnMut(i32) -> io::Result<()>,
) -> io::Result<bool> {
    let until = Instant::now() + settle;
    loop {
        let answer = check(pid);
        let remaining = until.saturating_duration_since(Instant::now());
        match answer {
            Err(e) if e.raw_os_error() == Some(libc::ESRCH) => return Ok(false),
            Err(e) if e.raw_os_error() != Some(libc::EPERM) => return Err(e),
            result if !reaped || remaining.is_zero() => return result.map(|()| true),
            _ => sleep(STEP.min(remaining)),
        }
    }
}

fn cleanup_group(child: &mut Child, record: &mut Value) -> io::Result<Option<ExitStatus>> {
    let pid = child.id() as i32;
    for (kind, name) in [(libc::SIGTERM, "SIGTERM"), (libc::SIGKILL, "SIGKILL")] {
        if !alive(pid, false, Duration::ZERO, &mut probe)? {
            break;
        }
        record["signals"].as_array_mut().unwrap().push(json!(name));
        // SAFETY: the caller verified this session and has not reaped the leader.
        if unsafe { libc::killpg(pid, kind) } < 0 {
            let e = io::Error::last_os_error();
            if e.raw_os_error() != Some(libc::ESRCH) {
                return Err(e);
            }
        }
        let until = Instant::now() + GRACE;
        while alive(pid, false, Duration::ZERO, &mut probe)? && Instant::now() < until {
            sleep(STEP);
        }
    }
    child.wait_timeout(GRACE)
}

trait Owned {
    fn ids(&self) -> (i32, i32, i32, i32);
    fn wait_for(&mut self, limit: Duration) -> io::Result<Option<ExitStatus>>;
    fn group(&mut self, record: &mut Value) -> io::Result<Option<ExitStatus>>;
    fn direct(&mut self, kind: i32) -> io::Result<()>;
}
impl Owned for Child {
    fn ids(&self) -> (i32, i32, i32, i32) {
        let pid = self.id() as i32;
        // SAFETY: read-only process identifiers for our unreaped child and this test.
        let (pgid, sid, own) = unsafe { (libc::getpgid(pid), libc::getsid(pid), libc::getpgrp()) };
        (pid, pgid, sid, own)
    }
    fn wait_for(&mut self, limit: Duration) -> io::Result<Option<ExitStatus>> {
        self.wait_timeout(limit)
    }
    fn group(&mut self, record: &mut Value) -> io::Result<Option<ExitStatus>> {
        cleanup_group(self, record)
    }
    fn direct(&mut self, kind: i32) -> io::Result<()> {
        if kind == libc::SIGKILL {
            return self.kill();
        }
        // SAFETY: only the direct child is targeted while its handle is unreaped.
        if unsafe { libc::kill(self.id() as i32, kind) } < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
}
fn supervise(
    child: &mut impl Owned,
    record: &mut Value,
    settle: Duration,
    check: &mut impl FnMut(i32) -> io::Result<()>,
) {
    let (pid, pgid, sid, own) = child.ids();
    record["pid"] = json!(pid);
    record["pgid"] = json!(pgid);
    record["sid"] = json!(sid);
    let mut status = None;
    let mut absence_settle = settle;
    if pid == pgid && pid == sid && pid != own && pid > 1 {
        match child.wait_for(COMMAND_LIMIT) {
            Ok(Some(exit)) => status = Some(exit),
            Ok(None) => {
                record["timeout"] = json!(true);
                fail(record, "command-timeout");
            }
            Err(e) => error(record, "launch-or-wait", &e),
        }
        // A reaped leader never authorizes a signal to a potentially reused group.
        if status.is_some() {
            // The final evidence probe must not start a second settle window.
            absence_settle = Duration::ZERO;
            match alive(pid, true, settle, check) {
                Ok(true) => fail(record, "group-outlived-reaped-leader"),
                Err(e) => error(record, "group-cleanup", &e),
                Ok(false) => {}
            }
        } else {
            fail(record, "unreaped-command-cleanup");
            match child.group(record) {
                Ok(exit) => status = exit,
                Err(e) => error(record, "group-cleanup", &e),
            }
        }
    } else {
        fail(record, "unverified-group");
    }
    if status.is_none() {
        if let Err(e) = child.direct(libc::SIGTERM) {
            error(record, "direct-terminate", &e);
        }
        match child.wait_for(GRACE) {
            Ok(exit) => status = exit,
            Err(e) => error(record, "direct-wait", &e),
        }
    }
    if status.is_none() {
        if let Err(e) = child.direct(libc::SIGKILL) {
            error(record, "direct-kill", &e);
        }
        match child.wait_for(GRACE) {
            Ok(exit) => status = exit,
            Err(e) => error(record, "direct-reap", &e),
        }
    }
    if let Some(exit) = status {
        record["exit"] = json!(exit.code().unwrap_or_else(|| -exit.signal().unwrap()));
        record["leader_reaped"] = json!(true);
    }
    match alive(pid, status.is_some(), absence_settle, check) {
        Ok(live) => record["group_absent"] = json!(!live),
        Err(e) => error(record, "group-absence", &e),
    }
}

fn contract(case: &'static str) {
    let mut f = Fixture::new(case);
    let result = f.measure();
    let config = "git\t3\tconfig\t--get\tcore.hooksPath";
    let root = "git\t2\trev-parse\t--show-toplevel";
    let secrets = "secrets\t6\tgit\t--staged\t--no-banner\t--redact\t-l\twarn";
    let doctor = "doctor\t1\t--contributor";
    let expected = match case {
        "U01" | "U02" | "U08" => vec![config, "launcher\t0", doctor],
        "U03" => vec![config, "lefthook\t1\tinstall", "launcher\t0", doctor],
        "U04" | "U05" => vec![root, "lefthook\t3\trun\t--no-auto-install\tpre-commit"],
        "U06" => vec![
            root,
            secrets,
            "leaks\t1\t--staged",
            "docs\t0",
            "xtask-sources\t0",
            "commit-files\t0",
        ],
        "U07" => vec![root, secrets],
        _ => unreachable!(),
    };
    assert_eq!(result.calls, expected, "{}", result.stderr);
    assert_eq!(
        result.code,
        match case {
            "U05" => 7,
            "U07" | "U08" => 9,
            _ => 0,
        }
    );
    let stdout = result.stdout;
    if matches!(case, "U01" | "U02" | "U08") {
        let line=format!("git hooks: existing path {} retained; repository entry: hooks/pre-commit (delegation not verified)",f.effective.as_ref().unwrap().display());
        assert_eq!(stdout.lines().filter(|s| *s == line).count(), 1);
        for forbidden in ["lefthook install skipped", "--unset", "--remove-section"] {
            assert!(!stdout.contains(forbidden));
        }
        if case == "U02" {
            assert!(!stdout.contains(f.root.join("home/global-hooks").to_str().unwrap()));
        }
    }
    let ready = "Ready. Next: scripts/check.sh";
    if matches!(case, "U01" | "U02" | "U03") {
        assert_eq!(stdout.lines().filter(|s| *s == ready).count(), 1);
    }
    if case == "U08" {
        assert!(!stdout.contains(ready));
    }
    if matches!(case, "U06" | "U07") {
        assert!(!f.root.join("bin/lefthook").exists());
    }
}

#[test]
fn u01_retains_global_route() {
    contract("U01");
}
#[test]
fn u02_local_route_wins() {
    contract("U02");
}
#[test]
fn u03_installs_without_a_route() {
    contract("U03");
}
#[test]
fn u04_delegates_once() {
    contract("U04");
}
#[test]
fn u05_delegation_failure_stops() {
    contract("U05");
}
#[test]
fn u06_fallback_runs_all_checks() {
    contract("U06");
}
#[test]
fn u07_secret_failure_stops() {
    contract("U07");
}
#[test]
fn u08_doctor_failure_skips_ready() {
    contract("U08");
}

#[test]
fn invalid_config_refuses_install() {
    let mut f = Fixture::new("U03");
    let git = ["/bin/git", "/usr/bin/git"]
        .into_iter()
        .map(Path::new)
        .find(|p| p.is_file())
        .unwrap();
    f.script(
        "bin/git",
        &format!("{}exec {} \"$@\"\n", log("git"), quote(git)),
    );
    fs::write(f.root.join("home/gitconfig"), "[invalid\n").unwrap();
    let result = f.measure();
    assert_ne!(result.code, 0);
    assert!(!result
        .calls
        .iter()
        .any(|line| line == "lefthook\t1\tinstall"));
    assert!(result.stderr.to_lowercase().contains("hook"));
}

// Keep both children waitable by this test. Closing stdin releases each cat.
// The peer stays in the original group after its leader has been reaped.
fn peer_after_reap(release_early: bool) {
    let spawn = |group| {
        Command::new("cat")
            .stdin(Stdio::piped())
            .process_group(group)
            .spawn()
            .unwrap()
    };
    let mut leader = spawn(0);
    let group = leader.id() as i32;
    let mut peer = spawn(group);
    assert!(leader.wait().unwrap().success());
    let limit = if release_early { SETTLE } else { STEP * 3 };
    let start = Instant::now();
    let mut probes = 0;
    let result = alive(group, true, limit, &mut |pid| {
        probes += 1;
        if release_early && probes == 2 {
            assert!(peer.wait()?.success());
        }
        probe(pid)
    });
    assert!(peer.wait().unwrap().success());
    assert_eq!(result.unwrap(), !release_early);
    assert!(probes >= 2);
    if !release_early {
        assert!(start.elapsed() >= limit);
    }
}

#[test]
fn peer_leaves_during_settle() {
    peer_after_reap(true);
}

#[test]
fn peer_outlives_settle() {
    peer_after_reap(false);
}

#[test]
fn short_group_eperm_settles() {
    let mut f = Fixture::new("U08");
    let mut answers = [libc::EPERM, libc::EPERM, libc::ESRCH, libc::ESRCH].into_iter();
    f.run(Action::Effective, SETTLE, |_| {
        Err(io::Error::from_raw_os_error(answers.next().unwrap()))
    })
    .unwrap();
    assert!(answers.next().is_none());
}

#[test]
fn lasting_group_eperm_still_blocks() {
    let mut f = Fixture::new("U08");
    let err = f
        .run(Action::Effective, Duration::from_millis(200), |_| {
            Err(io::Error::from_raw_os_error(libc::EPERM))
        })
        .unwrap_err();
    assert!(err.to_string().contains("lifecycle/evidence failed"));
    let record = f.commands.last().unwrap();
    assert_eq!(record["leader_reaped"], true);
    assert!(record["group_absent"].is_null());
    assert_eq!(
        record["errors"],
        json!([
            "group-cleanup:PermissionError",
            "group-absence:PermissionError"
        ])
    );
}

// Run the helper in a new test process so the leader can exit while a peer
// holds its exited child in the original group. The peer then reaps that child.
#[cfg(target_os = "macos")]
#[expect(
    clippy::zombie_processes,
    reason = "the fixture leader must exit before the detached peer reaps its leaf"
)]
fn zombie_member() {
    let marker = Path::new("peer-ready");
    match env::var("HOOK_ZOMBIE_ROLE").as_deref() {
        Ok("leader") => {
            let mut peer = Command::new(env::current_exe().unwrap())
                .args(["--exact", "zombie_only_group_settles_on_macos"])
                .env("HOOK_ZOMBIE_ROLE", "peer")
                .spawn()
                .unwrap();
            let until = Instant::now() + GRACE;
            while !marker.exists() {
                assert!(peer.try_wait().unwrap().is_none());
                if Instant::now() >= until {
                    let _ = peer.kill();
                    peer.wait().unwrap();
                    panic!("peer failed to move sessions");
                }
                sleep(STEP);
            }
        }
        Ok("peer") => {
            let mut leaf = Command::new("/usr/bin/true").spawn().unwrap();
            sleep(Duration::from_millis(200));
            // SAFETY: detach only this disposable peer from the test leader.
            assert!(unsafe { libc::setsid() } > 0);
            fs::write(marker, "ready").unwrap();
            sleep(Duration::from_millis(500));
            assert!(leaf.wait().unwrap().success());
        }
        _ => panic!("unexpected helper role"),
    }
}

#[cfg(target_os = "macos")]
#[test]
fn zombie_only_group_settles_on_macos() {
    if env::var_os("HOOK_ZOMBIE_ROLE").is_some() {
        assert!(Path::new("../.owned-327-portable").is_file());
        zombie_member();
        return;
    }
    let mut f = Fixture::new("U08");
    f.script(
        "bin/git",
        &format!(
            "export HOOK_ZOMBIE_ROLE=leader\nexec {} --exact zombie_only_group_settles_on_macos\n",
            quote(&env::current_exe().unwrap())
        ),
    );
    let mut seen = vec![];
    let result = f
        .run(Action::Init, SETTLE, |pid| {
            let answer = probe(pid);
            seen.push(answer.as_ref().err().and_then(io::Error::raw_os_error));
            answer
        })
        .unwrap();
    assert_eq!(result.code, 0);
    assert!(seen.contains(&Some(libc::EPERM)));
    assert_eq!(seen.last(), Some(&Some(libc::ESRCH)));
}

#[path = "portable_hooks/native.rs"]
mod native;
