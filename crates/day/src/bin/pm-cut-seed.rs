//! Prepare one owned US-59 world, then replace this process with the real app.
use careerbrew_day::{pm_learn, results};
use careerbrew_projects::{priorities, projects};
use serde_json::{json, Value};
use std::{
    env, fs,
    os::unix::{fs::MetadataExt, process::CommandExt},
    path::{Path, PathBuf},
    process::{Command, ExitCode, Stdio},
};

#[path = "../../../../xtask/src/native_program.rs"]
mod native_program;

const DAY: &str = "2026-11-02";
const NOW: &str = "2026-11-02T15:00:00-05:00";
const KEPT: &str = "billing: next: reconcile amber invoices.";
const RAW: &str = "billing: next: reconcile amber invoices.\nOther: reviewed 4 PRs.";
type Result<T> = std::result::Result<T, &'static str>;

fn owned_world() -> Result<PathBuf> {
    let world = PathBuf::from(env::var_os("CAREERBREW_PM_CUT_WORLD").ok_or("missing world")?);
    let marker = world.join(".owner");
    let bad = "unowned or reused world";
    if !world.is_absolute()
        || world.file_name().is_none_or(|n| n != "pm-cut-browser")
        || world.canonicalize().map_err(|_| bad)? != world
        || world.metadata().map_err(|_| bad)?.mode() & 0o777 != 0o700
        || !marker
            .symlink_metadata()
            .is_ok_and(|s| s.is_file() && s.nlink() == 1)
        || fs::read(&marker).map_err(|_| bad)? != b"US-59 isolated PM cut fixture\n"
        || fs::read_dir(&world)
            .map_err(|_| bad)?
            .any(|e| !e.is_ok_and(|e| e.path() == marker))
    {
        return Err(bad);
    }
    Ok(world)
}

// Only this single-threaded fixture process and its children see these settings.
fn isolate(world: &Path) -> Result<()> {
    let token = env::var_os("CAREERBREW_SERVE_TOKEN")
        .filter(|t| !t.is_empty())
        .ok_or("missing token")?;
    // SAFETY: the fixture owns this process and creates only private files.
    unsafe { libc::umask(0o077) };
    for (name, _) in env::vars_os() {
        env::remove_var(name);
    }
    for name in ["data", "userhome", "tmp"] {
        fs::create_dir(world.join(name)).map_err(|_| "world creation")?;
    }
    for (key, relative) in [
        ("HOME", "userhome"),
        ("TMPDIR", "tmp"),
        ("CAREERBREW_HOME", "data"),
        ("CAREERBREW_KEY_FILE", "key"),
        ("CAREERBREW_PAIR_KEY_FILE", "pair"),
        ("CAREERBREW_BACKUP_DIRS", "backups"),
        ("CAREERBREW_PUBLIC_CARDS", "cards"),
        ("CAREERBREW_CODEX_CONFIG", "userhome/no-codex.toml"),
        ("CAREERBREW_CLAUDE_CONFIG", "userhome/no-claude.json"),
        ("CAREERBREW_COMMANDS_DIR", "commands"),
        ("XDG_STATE_HOME", "state"),
        ("XDG_CONFIG_HOME", "config"),
        ("XDG_CACHE_HOME", "cache"),
    ] {
        env::set_var(key, world.join(relative));
    }
    for (key, value) in [
        ("PATH", "/usr/bin:/bin"),
        ("LANG", "C"),
        ("LC_ALL", "C"),
        ("TZ", "America/New_York"),
        ("CAREERBREW_NOW", NOW),
        ("CAREERBREW_TEST_OWNER", "1"),
        ("CAREERBREW_ENCRYPT", "on"),
        ("CAREERBREW_LLM", "off"),
        ("CAREERBREW_NOTIFY", "off"),
        ("CAREERBREW_EVENTS", "off"),
        ("CAREERBREW_POSTHOG_KEY", ""),
        ("CAREERBREW_TELEMETRY_URL", "http://127.0.0.1:9"),
    ] {
        env::set_var(key, value);
    }
    env::set_var("CAREERBREW_PM_CUT_WORLD", world);
    env::set_var("CAREERBREW_SERVE_TOKEN", token);
    Ok(())
}

/// The release program of this checkout (scripts/build-native.sh). Without it,
/// the one built beside this seed: the hosted `xtask` job builds no release.
fn program() -> PathBuf {
    let release = PathBuf::from(native_program::RELEASE);
    match env::current_exe().map(|seed| seed.with_file_name("careerbrew-native")) {
        Ok(beside) if !release.exists() && beside.is_file() => beside,
        _ => release,
    }
}

fn seed(world: &Path) -> Result<()> {
    let root = &world.join("data");
    careerbrew_feed::write_yaml(
        root,
        "settings.yaml",
        &json!({
            "timezone":"America/New_York","first_run_checklist":false,"notify_events":false
        }),
    )
    .map_err(|_| "settings")?;
    let result = json!({
        "id":"synthetic-373-review", "at":"2026-11-02T14:00:00-05:00", "kind":"github",
        "title":"Reviewed 4 pull requests", "source":"synthetic","repo":"","origin":"user"
    });
    if results::append(root, &[result], DAY.parse().unwrap()).map_err(|_| "review")? != 1 {
        return Err("missing review");
    }
    let task = priorities::add(
        root,
        "reconcile amber invoices",
        3,
        3,
        json!(0.05),
        None,
        &[],
    )
    .map_err(|_| "task")?;
    projects::add(root, "billing", Default::default()).map_err(|_| "project")?;
    projects::link_task(root, "billing", task["id"].as_str().ok_or("task id")?)
        .map_err(|_| "link")?;
    for day in ["2026-10-26", "2026-10-27", "2026-10-28"] {
        env::set_var("CAREERBREW_NOW", format!("{day}T15:00:00-04:00"));
        pm_learn::remember(root, day, RAW, RAW).map_err(|_| "draft")?;
        pm_learn::record(root, day, KEPT, "web").map_err(|_| "edit")?;
    }
    env::set_var("CAREERBREW_NOW", NOW);
    let learned = pm_learn::rules(root, None).map_err(|_| "rules")?;
    let lines = RAW.lines().map(str::to_owned).collect::<Vec<_>>();
    if pm_learn::left_out(&lines, &learned) != ["Other"] {
        return Err("unexpected cut");
    }
    // US-59's email preview prints a draft link only. Check what the real app
    // built and remembered from these records without logging the link.
    let preview = Command::new(program())
        .args(["day", "send", "--via", "email"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|_| "preview launch")?;
    if !preview.success() {
        return Err("draft preview");
    }
    let actual = careerbrew_feed::read_json(root, &pm_learn::shown_relative(DAY), Value::Null)
        .map_err(|_| "read preview")?;
    if actual["raw"] != RAW || actual["shown"] != KEPT {
        return Err("draft mismatch");
    }
    let file = fs::File::create_new(world.join("seed.json")).map_err(|_| "seed file")?;
    serde_json::to_writer(file, &json!({"raw":RAW,"kept":KEPT})).map_err(|_| "seed write")
}

fn run() -> Result<()> {
    let [arg]: [String; 1] = env::args()
        .skip(1)
        .collect::<Vec<_>>()
        .try_into()
        .map_err(|_| "expected port or --check")?;
    if arg != "--check" && !arg.parse::<u16>().is_ok_and(|n| n > 0) {
        return Err("invalid port");
    }
    let world = owned_world()?;
    // Before `isolate`: the check needs the caller's tools.
    if let Err(problem) = native_program::check(Path::new("."), &program()) {
        eprintln!("US-59 PM fixture: {problem}");
        return Err("no current program");
    }
    isolate(&world)?;
    seed(&world)?;
    if arg == "--check" {
        return Ok(());
    }
    let error = Command::new(program())
        .args(["serve", "--port", &arg])
        .exec();
    Err(match error.kind() {
        std::io::ErrorKind::NotFound => "missing server executable",
        _ => "server launch",
    })
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(stage) => {
            eprintln!("US-59 PM fixture: {stage}");
            ExitCode::FAILURE
        }
    }
}
