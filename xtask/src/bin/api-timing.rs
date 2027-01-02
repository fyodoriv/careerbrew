//! US-64 API timing. Each invocation owns its server group, token and seed directory.
//! Cache decisions and version changes determine success. Durations are observations.
use careerbrew_xtask::native_program::{check, RELEASE};
use serde_json::{json, Value};
use std::{
    env,
    fs::File,
    io::Read,
    net::TcpListener,
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Child, Command, ExitCode, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};
use wait_timeout::ChildExt;

const LIMIT: Duration = Duration::from_secs(600);
const REQUIRED: [&str; 4] = ["/api/daylog", "/api/week?days=7", "/api/today", "/api/work"];
const FOCUS: [&str; 9] = [
    "now", "today", "week", "month", "quarter", "year", "company", "tomorrow", "stale",
];
const OTHERS: [&str; 14] = [
    "/api/inbox",
    "/api/feed/asks",
    "/api/notifications",
    "/api/jobs",
    "/api/interviews",
    "/api/cards",
    "/api/library",
    "/api/goals",
    "/api/mistakes",
    "/api/exercises",
    "/api/review",
    "/api/overview",
    "/api/config",
    "/api/actions",
];

fn focus() -> impl Iterator<Item = String> {
    FOCUS.map(|name| format!("/api/focus/{name}")).into_iter()
}

fn endpoints() -> Vec<String> {
    REQUIRED
        .into_iter()
        .chain(["/api/focus"])
        .map(str::to_owned)
        .chain(focus())
        .chain(OTHERS.map(str::to_owned))
        .collect()
}

fn warm_views() -> Vec<String> {
    [
        REQUIRED[0],
        REQUIRED[2],
        "/api/feed/asks",
        REQUIRED[1],
        REQUIRED[3],
    ]
    .map(str::to_owned)
    .into_iter()
    .chain(focus())
    .collect()
}

type Result<T> = std::result::Result<T, &'static str>;

// The process signal handler can only request shutdown. The main thread reaps children.
static STOP: AtomicBool = AtomicBool::new(false);
extern "C" fn stop(_: libc::c_int) {
    STOP.store(true, Ordering::Relaxed);
}

fn active() -> Result<()> {
    if STOP.load(Ordering::Relaxed) {
        Err("interrupted")
    } else {
        Ok(())
    }
}

struct Group(Child);
impl Group {
    fn launch(cmd: &mut Command) -> Result<Self> {
        Self::launch_to(cmd, Stdio::null())
    }

    fn launch_to(cmd: &mut Command, stderr: Stdio) -> Result<Self> {
        active()?;
        cmd.process_group(0)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(stderr)
            .spawn()
            .map(Self)
            .map_err(|_| "cannot start seed command")
    }
    fn finish(mut self) -> Result<()> {
        let start = Instant::now();
        while start.elapsed() < LIMIT {
            active()?;
            if let Some(exit) = self
                .0
                .wait_timeout(Duration::from_millis(100))
                .map_err(|_| "cannot wait for seed command")?
            {
                return if exit.success() {
                    Ok(())
                } else {
                    Err("seed command failed")
                };
            }
        }
        Err("seed command timed out")
    }
}

impl Drop for Group {
    fn drop(&mut self) {
        if matches!(self.0.try_wait(), Ok(Some(_))) {
            return;
        }
        let group = self.0.id() as libc::pid_t;
        // SAFETY: launch creates a new process group led by this unreaped child.
        unsafe {
            libc::killpg(group, libc::SIGTERM);
        }
        if !matches!(self.0.wait_timeout(Duration::from_secs(30)), Ok(Some(_))) {
            // SAFETY: the group leader has not been reaped.
            unsafe {
                libc::killpg(group, libc::SIGKILL);
            }
            let _ = self.0.wait();
        }
    }
}

/// The program's own fixed sentences. Other error text can hold a path or the
/// server token, so it is not shown.
fn refusal(text: &str) -> String {
    let fixed = |line: &&str| line.starts_with("refused: ") || line.starts_with("native: ");
    text.lines().filter(fixed).collect::<Vec<_>>().join("\n")
}

struct Seed {
    root: PathBuf,
    port: u16,
    token: String,
    http: ureq::Agent,
    temp: tempfile::TempDir,
}

struct Reply {
    ms: f64,
    status: u16,
    cache: String,
    body: Vec<u8>,
}

impl Seed {
    fn new(port: u16) -> Result<Self> {
        let port = TcpListener::bind(("127.0.0.1", port))
            .and_then(|s| s.local_addr())
            .map_err(|_| "cannot reserve a local seed port")?
            .port();
        let mut bytes = [0; 8];
        File::open("/dev/urandom")
            .and_then(|mut f| f.read_exact(&mut bytes))
            .map_err(|_| "cannot initialize seed token")?;
        let token = format!("timing-{:016x}", u64::from_be_bytes(bytes));
        let http = ureq::AgentBuilder::new()
            .timeout(Duration::from_secs(120))
            .redirects(0)
            .build();
        let temp = tempfile::Builder::new()
            .prefix("careerbrew-timing.")
            .tempdir()
            .map_err(|_| "cannot create scratch directory")?;
        File::create_new(temp.path().join(".records.careerbrew-test-owner"))
            .map_err(|_| "cannot mark scratch directory")?;
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .to_path_buf();
        Ok(Self {
            root,
            port,
            token,
            http,
            temp,
        })
    }

    fn command(&self, program: &str) -> Command {
        let base = self.temp.path();
        let mut cmd = Command::new(self.root.join(program));
        cmd.current_dir(&self.root)
            .env_clear()
            .env("PATH", env::var_os("PATH").unwrap_or_default())
            .env(
                "CAREERBREW_NOW",
                env::var("CAREERBREW_NOW")
                    .ok()
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "2026-10-19T09:00".into()),
            )
            .env("CAREERBREW_LLM", "off")
            .env("CAREERBREW_NOTIFY", "off")
            // Time the planner views the Rust server builds, as on a real machine.
            .env("CAREERBREW_E2E_ALL_KNOWLEDGE", "1")
            .env("CAREERBREW_POSTHOG_KEY", "")
            .env("CAREERBREW_TELEMETRY_URL", "http://127.0.0.1:9")
            .env("CAREERBREW_SERVE_TOKEN", &self.token);
        for key in [
            "TZ",
            "LANG",
            "LC_ALL",
            "CAREERBREW_E2E_WEB_SERVER",
            "CAREERBREW_WEB_BIN",
            "CAREERBREW_WEB_SEED_BIN",
            "CI",
            // `E2E_HANDOVERS` stays out: web-seed fails on a hand-over and notes none.
        ] {
            if let Some(value) = env::var_os(key) {
                cmd.env(key, value);
            }
        }
        for (key, rel) in [
            ("HOME", "client"),
            ("CAREERBREW_CLIENT_HOME", "client"),
            ("CAREERBREW_HOME", "records"),
            ("CAREERBREW_KEY_FILE", "key"),
            ("CAREERBREW_PAIR_KEY_FILE", "pair"),
            ("CAREERBREW_BACKUP_DIRS", "backups"),
            ("CAREERBREW_COMMANDS_DIR", "commands"),
            ("XDG_STATE_HOME", "state"),
        ] {
            cmd.env(key, base.join(rel));
        }
        cmd
    }

    fn cli(&self, args: &[&str]) -> Result<()> {
        let mut cmd = self.command(RELEASE);
        cmd.args(args);
        if args.first() == Some(&"work") {
            cmd.env("CAREERBREW_TEST_OWNER", "1");
        }
        // The refusal names the input, so a failed story needs no second run.
        let log = self.temp.path().join("command.log");
        let file = File::create(&log).map_err(|_| "cannot create the command log")?;
        Group::launch_to(&mut cmd, file.into())?
            .finish()
            .inspect_err(|_| {
                let text = std::fs::read_to_string(&log).unwrap_or_default();
                eprintln!("api-timing: {} failed\n{}", args.join(" "), refusal(&text));
            })
    }

    fn get(&self, path: &str) -> Result<Reply> {
        active()?;
        let url = format!("http://127.0.0.1:{}{path}", self.port);
        let request = self
            .http
            .get(&url)
            .set("X-Careerbrew-Token", &self.token)
            .set("Connection", "close");
        let start = Instant::now();
        let response = request.call().map_err(|_| "local seed request failed")?;
        let status = response.status();
        if !(200..300).contains(&status) {
            return Err("unexpected seed status");
        }
        let cache = response
            .header("X-Careerbrew-Cache")
            .unwrap_or("-")
            .to_owned();
        let mut body = Vec::new();
        response
            .into_reader()
            .read_to_end(&mut body)
            .map_err(|_| "cannot read seed response")?;
        Ok(Reply {
            ms: start.elapsed().as_secs_f64() * 1000.,
            status,
            cache,
            body,
        })
    }

    fn start(&self) -> Result<Group> {
        let mut server = Group::launch(
            self.command("tests/e2e/web-seed-and-serve.sh")
                .arg(self.port.to_string()),
        )?;
        let start = Instant::now();
        while start.elapsed() < LIMIT {
            active()?;
            if server
                .0
                .try_wait()
                .map_err(|_| "cannot wait for server")?
                .is_some()
            {
                return Err("the seed server exited");
            }
            if self.get("/api/config").is_ok() {
                return Ok(server);
            }
            thread::sleep(Duration::from_millis(500));
        }
        Err("the seed server did not start in 600 s")
    }
    fn field(&self, path: &str, key: &str) -> Result<Value> {
        serde_json::from_slice::<Value>(&self.get(path)?.body)
            .ok()
            .and_then(|v| v.get(key).cloned())
            .ok_or("invalid seed response")
    }
    fn wait_warm(&self) -> Result<u128> {
        let start = Instant::now();
        while start.elapsed() < LIMIT {
            if matches!(
                self.field("/api/ping", "warm")?.as_str(),
                Some("done" | "off")
            ) {
                return Ok(start.elapsed().as_millis());
            }
            thread::sleep(Duration::from_millis(50));
        }
        Err("the server did not finish warming")
    }
    fn hits(&self, paths: &[String]) -> Result<Hits> {
        paths
            .iter()
            .map(|p| Ok((p.clone(), self.get(p)?.cache)))
            .collect()
    }
}

type Hits = Vec<(String, String)>;
struct Row {
    path: String,
    status: u16,
    first: f64,
    second: f64,
    bytes: usize,
    cache: String,
}
struct Report {
    rows: Vec<Row>,
    start: u128,
    update: u128,
    first: Hits,
    updated: Hits,
    idle: Hits,
    moved: bool,
    idle_moved: bool,
}

fn measure(seed: &Seed) -> Result<Report> {
    let _server = seed.start()?;
    let start = seed.wait_warm()?;
    let version = || seed.field("/api/changes", "version");
    let mut baseline = version()?;
    let mut moved = false;
    let mut rows = vec![];
    let mut first = vec![];
    let warm = warm_views();
    let mut cached = vec![];
    for path in endpoints() {
        // Review saves an outcome on each GET. Check the read-only views
        // on either side independently so a write cannot hide a regression.
        let saves_review = path == "/api/review";
        if saves_review {
            moved |= version()? != baseline;
        }
        let a = seed.get(&path)?;
        let b = seed.get(&path)?;
        if saves_review {
            let saved = version()?;
            if saved == baseline {
                return Err("saving a review did not move the /api/changes version");
            }
            baseline = saved;
        }
        let cache = format!("{}/{}", a.cache, b.cache);
        if warm.contains(&path) {
            first.push((path.clone(), a.cache));
        }
        if cache != "-/-" {
            cached.push(path.clone());
        }
        rows.push(Row {
            path,
            status: a.status,
            first: a.ms,
            second: b.ms,
            bytes: a.body.len(),
            cache,
        });
    }
    moved |= version()? != baseline;
    let watch = || seed.cli(&["day", "watch", "once"]);
    seed.cli(&[
        "work",
        "note",
        "api-timing: a synthetic note",
        "--tags",
        "delivery",
    ])?;
    watch()?;
    let update = seed.wait_warm()?;
    let updated = seed.hits(&warm)?;
    // A rebuild can write the day log once. Let that write settle before the idle cycle.
    for _ in 0..2 {
        seed.hits(&cached)?;
    }
    let before_idle = version()?;
    watch()?;
    let idle_moved = version()? != before_idle;
    let idle = seed.hits(&cached)?;
    Ok(Report {
        rows,
        start,
        update,
        first,
        updated,
        idle,
        moved,
        idle_moved,
    })
}

fn ratio(hits: &Hits) -> String {
    format!(
        "{}/{}",
        hits.iter().filter(|(_, v)| v == "hit").count(),
        hits.len()
    )
}

impl Report {
    fn problems(&self) -> Vec<String> {
        let mut problems = vec![];
        for row in &self.rows {
            if row.cache != "-/-" && !row.cache.ends_with("/hit") {
                problems.push(format!(
                    "{}: the second request was not answered from memory ({})",
                    row.path, row.cache
                ));
            }
        }
        let mut required = REQUIRED;
        required.sort();
        for path in required {
            if !self.rows.iter().any(|r| r.path == path && r.cache != "-/-") {
                problems.push(format!("{path}: not cached"));
            }
        }
        for (hits, when) in [(&self.first, "the start warm"), (&self.updated, "new data")] {
            for (path, cache) in hits {
                if cache != "hit" {
                    problems.push(format!("{path}: the first open after {when} was not answered from memory ({cache})"));
                }
            }
        }
        if self.moved {
            problems.push("reading views moved the /api/changes version".into());
        }
        if self.idle_moved {
            problems.push("an idle watcher cycle moved the /api/changes version".into());
        }
        for (path, cache) in &self.idle {
            if cache != "hit" {
                problems.push(format!(
                    "{path}: not answered from memory after an idle watcher cycle ({cache})"
                ));
            }
        }
        problems
    }
    fn json(&self) -> Value {
        let ms = |n: f64| (n * 10.).round_ties_even() / 10.;
        let rows=self.rows.iter().map(|r|json!({
            "endpoint":r.path,"status":r.status,"first_ms":ms(r.first),"second_ms":ms(r.second),
            "bytes":r.bytes,"cache":r.cache
        })).collect::<Vec<_>>();
        let map = |hits: &Hits| {
            hits.iter()
                .map(|(k, v)| (k.clone(), json!(v)))
                .collect::<serde_json::Map<_, _>>()
        };
        json!({"rows":rows,"start_warm_ms":self.start,"update_warm_ms":self.update,
            "first_open_cache":map(&self.first),"after_update_cache":map(&self.updated),
            "changes_version_moved":self.moved,"idle_cycle_moved_version":self.idle_moved,
            "idle_cycle_cache":map(&self.idle)})
    }
    fn table(&self) -> String {
        let mut lines = vec![format!(
            "{:<22} {:>9} {:>9} {:>8}  cache",
            "endpoint", "1st ms", "2nd ms", "bytes"
        )];
        for r in &self.rows {
            lines.push(format!(
                "{:<22} {:>9.1} {:>9.1} {:>8}  {}",
                r.path, r.first, r.second, r.bytes, r.cache
            ));
        }
        let yes = |v| if v { "yes" } else { "no" };
        lines.extend([
            format!(
                "start warm: {} ms; warm after new data: {} ms",
                self.start, self.update
            ),
            format!(
                "warm views answered their first open from memory: {}",
                ratio(&self.first)
            ),
            format!(
                "warm views answered the first open after new data from memory: {}",
                ratio(&self.updated)
            ),
            format!(
                "/api/changes version moved during the reads: {}",
                yes(self.moved)
            ),
            format!(
                "/api/changes version moved by an idle watcher cycle: {}",
                yes(self.idle_moved)
            ),
            format!(
                "cached views answered from memory after the idle cycle: {}",
                ratio(&self.idle)
            ),
        ]);
        lines.join("\n")
    }
}

#[derive(Default)]
struct Options {
    json: bool,
    check: bool,
    port: u16,
}
fn parse(mut args: impl Iterator<Item = String>) -> Option<Options> {
    let mut options = Options::default();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--json" => options.json = true,
            "--check" => options.check = true,
            "--port" => options.port = args.next()?.parse().ok()?,
            s if s.starts_with("--port=") => options.port = s[7..].parse().ok()?,
            _ => return None,
        }
    }
    Some(options)
}

fn main() -> ExitCode {
    const HELP: &str = "Usage: api-timing [--json] [--check] [--port N]";
    if env::args().skip(1).any(|s| s == "-h" || s == "--help") {
        println!("{HELP}");
        return ExitCode::SUCCESS;
    }
    let Some(opts) = parse(env::args().skip(1)) else {
        eprintln!("{HELP}");
        return ExitCode::from(2);
    };
    for signal in [libc::SIGTERM, libc::SIGINT] {
        // SAFETY: the handler only sets an atomic flag.
        if unsafe { libc::signal(signal, stop as *const () as libc::sighandler_t) } == libc::SIG_ERR
        {
            return ExitCode::FAILURE;
        }
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    if let Err(problem) = check(&root, Path::new(RELEASE)) {
        eprintln!("api-timing: {problem}");
        return ExitCode::FAILURE;
    }
    let report = match Seed::new(opts.port).and_then(|seed| measure(&seed)) {
        Ok(report) => report,
        Err(problem) => {
            eprintln!("api-timing: {problem}");
            return ExitCode::FAILURE;
        }
    };
    if opts.json {
        println!("{:#}", report.json());
    } else {
        println!("{}", report.table());
    }
    if opts.check {
        let problems = report.problems();
        for p in &problems {
            eprintln!("api-timing: FAIL {p}");
        }
        if !problems.is_empty() {
            return ExitCode::FAILURE;
        }
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;
    use regex::Regex;

    /// The lists match the Python server's while its file exists (#304).
    fn assert_server_lists() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap();
        if careerbrew_xtask::project::python_retired(root) {
            return;
        }
        let source = std::fs::read_to_string(root.join("src/careerbrew/server.py")).unwrap();
        let names = source
            .lines()
            .find(|s| s.starts_with("FOCUS_BLOCKS = "))
            .unwrap();
        let blocks = Regex::new(r#""(\w+)":"#)
            .unwrap()
            .captures_iter(names)
            .map(|c| c[1].to_owned())
            .collect::<Vec<_>>();
        assert_eq!(blocks, FOCUS);
        for line in [
            r#"WARM_WRITERS = ("/api/daylog", "/api/today")"#,
            r#"WARM_READERS = ("/api/feed/asks", "/api/week?days=7", "/api/work", *(f"/api/focus/{b}" for b in FOCUS_BLOCKS))"#,
            "WARM_VIEWS = (*WARM_WRITERS, *WARM_READERS)",
        ] {
            assert!(source.lines().any(|s| s == line));
        }
    }

    #[test]
    fn watcher_runs_the_release_program_after_the_note_and_when_idle() {
        use std::os::unix::fs::PermissionsExt;
        let mut seed = Seed::new(0).unwrap();
        seed.root = seed.temp.path().to_owned();
        let program = seed.root.join(RELEASE);
        std::fs::create_dir_all(program.parent().unwrap()).unwrap();
        std::fs::write(&program, "#!/bin/sh\necho \"$*\" >> calls\n").unwrap();
        std::fs::set_permissions(program, std::fs::Permissions::from_mode(0o755)).unwrap();
        seed.cli(&["work", "note", "fixture"]).unwrap();
        for _ in 0..2 {
            seed.cli(&["day", "watch", "once"]).unwrap();
        }
        assert_eq!(
            std::fs::read_to_string(seed.root.join("calls")).unwrap(),
            "work note fixture\nday watch once\nday watch once\n"
        );
    }

    #[test]
    fn a_failed_command_shows_only_the_fixed_sentences() {
        let text = "panicked at /synthetic/person/file.rs\nrefused: - a reason\n\
                    token timing-canary\nnative: unsupported day.watch\n";
        assert_eq!(
            refusal(text),
            "refused: - a reason\nnative: unsupported day.watch"
        );
    }

    #[test]
    fn server_registry_and_warm_order_agree() {
        assert_server_lists();
        let paths = endpoints();
        let warm = warm_views();
        assert_eq!(paths.len(), 28);
        assert_eq!(warm.len(), 14);
        assert!(warm
            .iter()
            .all(|p| paths.iter().filter(|s| s == &p).count() == 1));
    }

    fn fixture() -> Report {
        let hits: Hits = warm_views()
            .into_iter()
            .map(|s| (s, "hit".into()))
            .collect();
        let rows = endpoints()
            .into_iter()
            .map(|path| Row {
                path,
                status: 200,
                first: 1100.25,
                second: 4000.,
                bytes: 84,
                cache: "hit/hit".into(),
            })
            .collect();
        Report {
            rows,
            start: 1200,
            update: 42,
            first: hits.clone(),
            updated: hits.clone(),
            idle: hits,
            moved: false,
            idle_moved: false,
        }
    }

    #[test]
    fn json_preserves_the_reference_order_and_distinguishes_cache_phases() {
        let mut report = fixture();
        report.first = vec![("/api/daylog".into(), "hit".into())];
        report.updated = vec![("/api/today".into(), "miss".into())];
        report.idle = vec![("/api/work".into(), "hit".into())];
        report.idle_moved = true;
        let paths = "
            daylog week?days=7 today work focus focus/now focus/today focus/week
            focus/month focus/quarter focus/year focus/company focus/tomorrow focus/stale
            inbox feed/asks notifications jobs interviews cards library goals mistakes
            exercises review overview config actions";
        let rows: Vec<_> = paths
            .split_whitespace()
            .map(|path| {
                json!({
                    "endpoint":format!("/api/{path}"), "status":200,
                    "first_ms":1100.2, "second_ms":4000.0, "bytes":84, "cache":"hit/hit"
                })
            })
            .collect();
        assert_eq!(
            report.json(),
            json!({
                "rows":rows, "start_warm_ms":1200, "update_warm_ms":42,
                "first_open_cache":{"/api/daylog":"hit"},
                "after_update_cache":{"/api/today":"miss"},
                "idle_cycle_cache":{"/api/work":"hit"},
                "changes_version_moved":false, "idle_cycle_moved_version":true
            })
        );
    }

    #[test]
    fn timings_are_reported_but_never_gate_success() {
        let r = fixture();
        assert!(r.problems().is_empty());
        let json = r.json();
        assert_eq!(
            json["rows"][0],
            json!({"endpoint":"/api/daylog","status":200,"first_ms":1100.2,"second_ms":4000.0,"bytes":84,"cache":"hit/hit"})
        );
        assert_eq!(json["first_open_cache"].as_object().unwrap().len(), 14);
        assert_eq!(json["after_update_cache"], json["idle_cycle_cache"]);
        assert_eq!(json["changes_version_moved"], false);
        assert_eq!(json["idle_cycle_moved_version"], false);
        let table = r.table();
        for part in [
            "warm views answered their first open from memory: 14/14",
            "warm views answered the first open after new data from memory: 14/14",
            "cached views answered from memory after the idle cycle: 14/14",
            "/api/changes version moved during the reads: no",
            "/api/changes version moved by an idle watcher cycle: no",
        ] {
            assert!(table.contains(part));
        }
    }

    #[test]
    fn every_negative_control_fails_independently() {
        for i in 0..4 {
            let mut r = fixture();
            r.rows[i].cache = "-/-".into();
            assert_eq!(r.problems(), [format!("{}: not cached", r.rows[i].path)]);
        }
        let mut r = fixture();
        r.rows[4].cache = "-/-".into();
        assert!(r.problems().is_empty());
        r.rows[4].cache = "miss/miss".into();
        r.first[0].1 = "miss".into();
        r.updated[1].1 = "miss".into();
        r.idle[2].1 = "miss".into();
        r.moved = true;
        r.idle_moved = true;
        assert_eq!(r.problems(),[
            "/api/focus: the second request was not answered from memory (miss/miss)",
            "/api/daylog: the first open after the start warm was not answered from memory (miss)",
            "/api/today: the first open after new data was not answered from memory (miss)",
            "reading views moved the /api/changes version",
            "an idle watcher cycle moved the /api/changes version",
            "/api/feed/asks: not answered from memory after an idle watcher cycle (miss)",
        ]);
    }

    #[test]
    fn flags_and_port() {
        let opts = parse(
            ["--json", "--port", "0", "--check"]
                .into_iter()
                .map(str::to_owned),
        )
        .unwrap();
        assert!(opts.json && opts.check);
        assert_eq!(opts.port, 0);
        for arg in ["--port", "--port=65536", "--port=bad", "--other"] {
            assert!(parse([arg.to_owned()].into_iter()).is_none());
        }
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        assert!(Seed::new(listener.local_addr().unwrap().port()).is_err());
    }

    #[test]
    fn dropping_group_reaps_the_direct_child() {
        let group = Group::launch(Command::new("sleep").arg("90")).unwrap();
        let pid = group.0.id() as libc::pid_t;
        drop(group);
        // SAFETY: waitpid accepts a null status pointer. WNOHANG never waits for a live child.
        assert_eq!(
            unsafe { libc::waitpid(pid, std::ptr::null_mut(), libc::WNOHANG) },
            -1
        );
        assert_eq!(
            std::io::Error::last_os_error().raw_os_error(),
            Some(libc::ECHILD)
        );
    }
}
