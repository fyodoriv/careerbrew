//! Invocation evidence for the synthetic PM browser proof. The runner owns
//! the output directory. Playwright owns the servers and browser processes.
use regex::Regex;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    env,
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
    process::ExitCode,
};

type Result<T> = std::result::Result<T, &'static str>;
const MANIFEST: &str = "tests/safety/issue373-sources.txt";
const SOURCES: &str = include_str!("../../../tests/safety/issue373-sources.txt");

fn scenarios(mode: &str) -> Result<&'static [&'static str]> {
    match mode {
        "primary" => Ok(&["ascii"]),
        "dates" => Ok(&[
            "ascii",
            "unicode",
            "legacy-missing",
            "legacy-invalid",
            "legacy-naive",
            "legacy-unavailable",
        ]),
        "comfort" | "geometry" | "paint" | "proof-before" | "proof-after" => Ok(&["crowded"]),
        _ => Err("invalid owned metadata root"),
    }
}

fn monotonic_ns() -> Result<u64> {
    // Python's monotonic clock uses mach_absolute_time on macOS.
    #[cfg(target_os = "macos")]
    let clock = libc::CLOCK_UPTIME_RAW;
    #[cfg(not(target_os = "macos"))]
    let clock = libc::CLOCK_MONOTONIC;
    let mut ts = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: clock_gettime writes one initialized timespec.
    if unsafe { libc::clock_gettime(clock, &mut ts) } != 0 {
        return Err("OSError");
    }
    Ok(ts.tv_sec as u64 * 1_000_000_000 + ts.tv_nsec as u64)
}

fn io_error(e: io::Error) -> &'static str {
    match e.kind() {
        io::ErrorKind::NotFound => "FileNotFoundError",
        io::ErrorKind::AlreadyExists => "FileExistsError",
        io::ErrorKind::PermissionDenied => "PermissionError",
        io::ErrorKind::InvalidData => "UnicodeDecodeError",
        _ => "OSError",
    }
}

fn text(path: impl AsRef<Path>) -> Result<String> {
    fs::read_to_string(path).map_err(io_error)
}
fn read_json(path: PathBuf) -> Result<Value> {
    serde_json::from_str(&text(path)?).map_err(|_| "JSONDecodeError")
}
fn field<'a>(obj: &'a Value, key: &str) -> Result<&'a Value> {
    obj.get(key).ok_or("KeyError")
}
fn digest(path: impl AsRef<Path>) -> Result<String> {
    let mut hash = Sha256::new();
    io::copy(&mut File::open(path).map_err(io_error)?, &mut hash).map_err(io_error)?;
    Ok(format!("{:x}", hash.finalize()))
}
fn write(path: PathBuf, value: Value) -> Result<()> {
    let mut bytes = serde_json::to_vec_pretty(&value).map_err(|_| "ValueError")?;
    bytes.push(b'\n');
    let mut out = File::create_new(path).map_err(io_error)?;
    out.write_all(&bytes).map_err(io_error)?;
    out.sync_all().map_err(io_error)
}

fn visit(dir: &Path, add: &mut impl FnMut(PathBuf) -> Result<()>) -> Result<()> {
    if dir.is_symlink() {
        return Err("public-source-path-escape");
    }
    for entry in fs::read_dir(dir).map_err(io_error)? {
        let entry = entry.map_err(io_error)?;
        if entry.file_type().map_err(io_error)?.is_dir() {
            visit(&entry.path(), add)?;
        } else {
            add(entry.path())?;
        }
    }
    Ok(())
}

// Both uv and the standard library record the interpreter version. Use the
// corresponding installed path, never the first site-packages directory.
fn site_file(config: &str) -> Result<String> {
    for line in config.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        if !matches!(key.trim(), "version_info" | "version") {
            continue;
        }
        let mut parts = value.trim().split('.');
        let mut number = || {
            parts
                .next()
                .and_then(|s| s.parse::<u16>().ok())
                .ok_or("ValueError")
        };
        return Ok(format!(
            ".venv/lib/python{}.{}/site-packages/careerbrew.pth",
            number()?,
            number()?
        ));
    }
    Err("ValueError")
}

fn source_hashes(root: &Path) -> Result<Value> {
    if text(root.join(MANIFEST))? != SOURCES {
        return Err("stale source manifest");
    }
    let mut names: BTreeSet<PathBuf> = SOURCES.lines().map(PathBuf::from).collect();
    names.insert(site_file(&text(root.join(".venv/pyvenv.cfg"))?)?.into());
    for (folder, extensions) in [
        ("src/careerbrew", &["py"][..]),
        ("web/src", &["ts", "tsx", "css"][..]),
    ] {
        let base = root.join(folder);
        visit(&base, &mut |path| {
            if path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| extensions.contains(&e))
            {
                if path.is_symlink() || !path.canonicalize().map_err(io_error)?.starts_with(&base) {
                    return Err("public-source-path-escape");
                }
                names.insert(path.strip_prefix(root).unwrap().to_path_buf());
            }
            Ok(())
        })?;
    }
    let mut hashes = BTreeMap::new();
    for name in names {
        let hash = digest(root.join(&name))?;
        hashes.insert(name, hash);
    }
    Ok(json!(hashes))
}

fn variable(name: &str) -> Result<String> {
    env::var(name).map_err(|_| "missing proof environment")
}
struct Run {
    root: PathBuf,
    dir: PathBuf,
    mode: String,
    cases: &'static [&'static str],
}

impl Run {
    fn owned() -> Result<Self> {
        let root = env::current_dir().map_err(io_error)?;
        let mode = variable("ISSUE373_MODE")?;
        let cases = scenarios(&mode)?;
        let dir = PathBuf::from(variable("ISSUE373_RUN")?);
        if dir.is_symlink()
            || !dir
                .canonicalize()
                .map_err(io_error)?
                .starts_with(root.join(".metrics/issue373/ui-runs"))
            || text(dir.join(".owned-issue373-ui"))? != "registered373\n"
        {
            return Err("invalid owned metadata root");
        }
        Ok(Self {
            root,
            dir,
            mode,
            cases,
        })
    }

    fn entry(&self) -> Result<()> {
        let node = fs::canonicalize(variable("ISSUE373_NODE")?).map_err(io_error)?;
        let browser = fs::canonicalize(variable("ISSUE373_BROWSER")?).map_err(io_error)?;
        let python = self.root.join(".venv/bin/python");
        if Path::new(&variable("ISSUE373_PYTHON")?) != python {
            return Err("invalid proof interpreter");
        }
        let start = monotonic_ns()?;
        // SAFETY: these calls return identifiers for this metadata process only.
        let (ppid, pgid, sid) = unsafe { (libc::getppid(), libc::getpgid(0), libc::getsid(0)) };
        let keys = env::vars_os()
            .filter_map(|(key, _)| key.into_string().ok())
            .collect::<BTreeSet<_>>();
        let servers = self
            .cases
            .iter()
            .map(|case| {
                json!([
                    python,
                    "-I",
                    "-B",
                    self.root.join("tests/safety/issue373_server.py"),
                    case,
                    self.dir
                ])
            })
            .collect::<Vec<_>>();
        write(
            self.dir.join("launch-header.json"),
            json!({
                "schema":1, "stage":"before-build-and-app-import","mode":self.mode,
                "started_monotonic_ns":start,
                "metadata_process_identity":{"pid":std::process::id(),"ppid":ppid,"pgid":pgid,"sid":sid},
                "source_basis":"observed-current","source_sha256":source_hashes(&self.root)?,
                "environment_keys":keys,"scenarios":self.cases,
                "node":{"resolved":node,"sha256":digest(&node)?},
                "browser":{"path":browser,"sha256":digest(&browser)?},
                "python":{"path":python,"sha256":digest(&python)?},
                "argv":{
                    "playwright":[node,"node_modules/playwright/cli.js","test","--config","playwright.issue373.config.ts"],
                    "build":[node,"node_modules/vite/bin/vite.js","build","--config","vite.issue373.config.ts","--configLoader","runner"],
                    "servers":servers
                },
                "bounds":{"whole_Playwright_including_build_startup_ms":600000,"server_build_startup_ms":180000,"test_ms":90000,"expect_ms":15000,"server_SIGINT_grace_ms":3000},
                "ownership":"maintained Playwright webServer and browser processLauncher; no new signal target/cleanup adapter",
                "execution_result":null
            }),
        )
    }

    fn verify(&self, status: &mut Status) -> Result<()> {
        let header = read_json(self.dir.join("launch-header.json"))?;
        let start = field(&header, "started_monotonic_ns")?
            .as_i64()
            .ok_or("TypeError")?;
        if i128::from(monotonic_ns()?) - i128::from(start) > 600_000_000_000 {
            status
                .errors
                .push("whole-invocation-budget-exceeded".into());
        }
        let preserved = source_hashes(&self.root)? == *field(&header, "source_sha256")?;
        status.preserved = Some(preserved);
        if !preserved {
            status.errors.push("source-drift".into());
        }
        status.code = text(self.dir.join("playwright.exit"))?
            .trim()
            .parse()
            .map_err(|_| "ValueError")?;
        for &case in self.cases {
            let dir = self.dir.join(case);
            let ready = read_json(dir.join("ready.json"))?;
            let terminal = read_json(dir.join("terminal.json"))?;
            let identity = field(&ready, "identity")?;
            if identity != field(&terminal, "identity")?
                || field(&terminal, "server_closed")? != true
                || *field(&terminal, "forbidden_attempts")? != json!([])
                || field(&terminal, "outcome")? != "owned-Playwright-SIGINT"
            {
                status
                    .errors
                    .push(format!("server-boundary-or-close:{case}"));
            }
            status.servers.insert(case,json!({"identity":identity,"port":field(&ready,"port")?,"terminal":terminal,"ready_sha256":digest(dir.join("ready.json"))?}));
        }
        let log = text(self.dir.join("playwright.stderr"))?;
        let ids = |expr: &str| {
            Regex::new(expr)
                .unwrap()
                .captures_iter(&log)
                .map(|caps| caps[1].to_owned())
                .collect::<BTreeSet<_>>()
        };
        let launched = ids(r"<launched> pid=(\d+)");
        if launched.is_empty() || launched != ids(r"\[pid=(\d+)\] <process did exit:") {
            status
                .errors
                .push("Playwright-processLauncher-launch-exit-correspondence".into());
        }
        let mut proofs = vec![];
        let folder = self.dir.join("playwright");
        if folder.exists() {
            visit(&folder, &mut |path| {
                if path
                    .file_name()
                    .is_some_and(|n| n == "boundary-terminal.json")
                {
                    proofs.push(path);
                }
                Ok(())
            })?;
        }
        proofs.sort();
        let expected = match self.mode.as_str() {
            "geometry" => 8,
            "primary" | "dates" => 1,
            _ => 4,
        };
        if proofs.len() != expected {
            status.errors.push("missing-case-boundary-record".into());
        }
        for path in proofs {
            let record = read_json(path)?;
            if *field(&record, "attempts")? != json!([]) || *field(&record, "errors")? != json!([])
            {
                status.errors.push("browser-boundary".into());
            }
        }
        Ok(())
    }

    fn terminal(&self) -> Result<u8> {
        let mut status = Status {
            code: 2,
            ..Default::default()
        };
        if let Err(e) = self.verify(&mut status) {
            status.errors.push(e.into());
        }
        let exit = if status.errors.is_empty() {
            status.code
        } else {
            2
        };
        write(
            self.dir.join("terminal.json"),
            json!({
                "schema":1,"mode":self.mode,"actual_Playwright_exit":status.code,
                "runner_exit":exit,"source_preserved":status.preserved,"errors":status.errors,"servers":status.servers,
                "scope":"retained owned server/browser exit evidence; no retrospective process census/group-absence claim"
            }),
        )?;
        Ok(exit)
    }
}

#[derive(Default)]
struct Status {
    code: u8,
    preserved: Option<bool>,
    errors: Vec<String>,
    servers: BTreeMap<&'static str, Value>,
}

fn dispatch() -> Result<u8> {
    let start = monotonic_ns()?;
    let args = env::args().skip(1).collect::<Vec<_>>();
    match args.as_slice() {
        [phase] if phase == "entry" => {
            Run::owned()?.entry()?;
            Ok(0)
        }
        [phase] if phase == "terminal" => Run::owned()?.terminal(),
        [phase, scenario, dir, pid] if phase == "startup" => {
            let run = Run::owned()?;
            if run.dir != Path::new(dir) || !run.cases.contains(&scenario.as_str()) {
                return Err("unknown startup timing scenario");
            }
            let pid = pid.parse::<u32>().map_err(|_| "invalid server pid")?;
            write(
                run.dir.join(format!("startup-{scenario}.json")),
                json!({
                    "run":dir,"mode":run.mode,"scenario":scenario,"pid":pid,"started_ns":start
                }),
            )?;
            Ok(0)
        }
        _ => Err("fixed metadata phase required"),
    }
}

fn main() -> ExitCode {
    match dispatch() {
        Ok(code) => ExitCode::from(code),
        Err(error) => {
            eprintln!("BLOCKED: {error}");
            ExitCode::FAILURE
        }
    }
}
