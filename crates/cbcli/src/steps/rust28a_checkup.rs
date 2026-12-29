//! Native `careerbrew checkup` (`cli.cmd_checkup`, `checkup.run`,
//! `runs.checkup`, `report.finish`; issue #452).
//!
//! It serves the usual run natively: either machine role (a corporate one
//! adds the pull-only, cloud-sync and readiness rows), a
//! project refresh `rust28a_refresh` can make, a privacy scan of the
//! checkout, and a promo coverage `promo.assess` reads as Rust does
//! (`rust18::coverage_assessment`). It writes `checkup.json`, the `checkup` event
//! row and the run page as Python does.
//!
//! rust-29a: a `profile.yaml`, a `sensitive-terms.txt` and installed
//! company plugins are served too (`careerbrew_setup::redaction`). Every
//! printed line and page field goes through `privacy.redact` with
//! `privacy.sensitive_terms()`; the repo scan uses the plugins' terms
//! (`machine.plugin_terms()`); the plugin row compares each plugin's files
//! with the lock (`plugins.verify()`); a plugin ladder counts for promo
//! coverage; and each plugin `checkup` step adds its row (skipped without
//! `--allow-exec`, else its command runs in the plugin folder). The plugin
//! commands run last, as in Python. Every hand-over is decided before the
//! first one starts: after that the run is answered natively, so no plugin
//! command runs twice. A step that prints text that is not UTF-8 ends the
//! run as Python's `UnicodeDecodeError` does (`error: ...`, one
//! `cli.error` row, exit 2).
//!
//! Scan findings, including an incomplete scan, add a count and repair
//! to the report. Coverage still runs. A missing key, incompatible CPU
//! or missing plugin command stops setup before a write.
//!
//! Hand-over can still occur before collection for sources the refresh or
//! collector cannot read, unknown ladders or levels, unreadable goals,
//! invalid checkup history or coverage, plugin or redaction inputs the
//! reader refuses, or unsupported saved zones, clocks or data paths.
//!
//! Without `--offline` the evidence collect runs too (`checkup.collect_step`,
//! `evidence.collect`). It is served when there is nothing to read: a
//! `work/sources.yaml` and `work/connectors.yaml` that list none (or are
//! absent; `careerbrew init` writes `sources: []`), no plugin, no base
//! evidence folder and no work feed. Then `evidence.collect` finds 0 new
//! items and 0 errors: it makes the `work/` and `work/feed/` folders and the
//! evidence lock file, reads the stored evidence ids, and logs a
//! `work.collect` row before the `checkup` row.
use super::super::machine_facts;
use super::super::rust18;
use super::super::rust28c_ready::{finish_checks, pages_on, CheckRow, Checks};
use super::super::unowned::{
    canon_int, emit_fields, os_error_name, repo_root, reports_folder, review_clock_ok, shown_root,
    summaries,
};
use super::super::Ctx;
use super::refresh;
use crate::args::Parsed;
use crate::Outcome;
use careerbrew_setup::plugins::Installed;
use careerbrew_setup::redaction;
use careerbrew_setup::serde_json::{json, Value};
use careerbrew_setup::value;
use careerbrew_vault::canon::Canon;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

const TITLE: &str = "careerbrew checkup";
const AGAIN_OFFLINE: &str = "careerbrew checkup --offline";
const AGAIN_ONLINE: &str = "careerbrew checkup";
/// `platform.machine()` as Python names this binary's CPU.
fn own_arch() -> Option<&'static str> {
    match std::env::consts::ARCH {
        "aarch64" if cfg!(target_os = "macos") => Some("arm64"),
        "aarch64" => Some("aarch64"),
        "x86_64" => Some("x86_64"),
        _ => None,
    }
}

const NO_KEY: &str = "The data folder is encrypted and its storage key is missing, so restore the key file and run `careerbrew checkup` again.";
const NO_TOOL: &str = "A plugin checkup command is not found, so install it or remove that step from the plugin, then run `careerbrew checkup` again.";

/// A machine state the checkup cannot work in: say what to do, write nothing.
fn blocked(why: &str) -> Option<Outcome> {
    Some(Outcome {
        stdout: format!("error: {why}\n"),
        stderr: String::new(),
        code: 2,
        emit_event: false,
    })
}

/// Compare the running program with the hardware. Keep the legacy label
/// for matching machines so recorded checkup reports stay comparable.
fn arch_row() -> Option<CheckRow> {
    let cpu = own_arch()?;
    if cfg!(target_os = "macos") {
        match std::process::Command::new("sysctl")
            .args(["-n", "hw.optional.arm64"])
            .output()
        {
            Ok(out) => {
                return Some(mac_arch(
                    cpu,
                    out.status.code(),
                    &String::from_utf8_lossy(&out.stdout),
                    &String::from_utf8_lossy(&out.stderr),
                ))
            }
            // No `sysctl` on `PATH`: `arch_step` raises, and `checkup.run`
            // keeps the error's class name as the fix.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Some(row("arch", false, "FileNotFoundError"));
            }
            Err(_) => return None,
        }
    }
    Some(arch_result(cpu, cpu))
}

fn mac_arch(cpu: &str, exit: Option<i32>, answer: &str, error: &str) -> CheckRow {
    match (exit, answer.trim()) {
        (Some(0), "1") => arch_result("arm64", cpu),
        (Some(0), "0") => arch_result("x86_64", cpu),
        // Intel Macs can lack the optional arm64 key altogether.
        (Some(1), "") if error.contains("unknown oid") => arch_result("x86_64", cpu),
        _ => row(
            "arch",
            false,
            "Could not verify the processor. Check sysctl -n hw.optional.arm64 and retry.",
        ),
    }
}

fn arch_result(hw: &str, cpu: &str) -> CheckRow {
    let arm = |a: &str| a == "arm64" || a == "aarch64";
    if hw == cpu || (arm(hw) && arm(cpu)) {
        row(
            &format!("venv architecture {cpu} on {hw} hardware"),
            true,
            "",
        )
    } else {
        row(
            &format!("careerbrew architecture {cpu} on {hw} hardware"),
            false,
            "Install the careerbrew build for this processor.",
        )
    }
}

fn row(label: &str, ok: bool, fix: &str) -> CheckRow {
    CheckRow {
        ok,
        label: label.to_owned(),
        fix: fix.to_owned(),
    }
}

fn newer_source(dir: &Path, built: SystemTime) -> std::io::Result<bool> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            if newer_source(&entry.path(), built)? {
                return Ok(true);
            }
        } else if entry.path().is_file() && fs::metadata(entry.path())?.modified()? > built {
            return Ok(true);
        }
    }
    Ok(false)
}

fn web_row(web: &Path) -> Option<CheckRow> {
    let label = "web app built (web/dist)";
    let install = "cd web && npm ci && npm run build";
    let build = "cd web && npm run build";
    let bundle = web.join("dist/index.html");
    if !bundle.is_file() {
        return Some(row(label, false, install));
    }
    let built = fs::metadata(bundle).ok()?.modified().ok()?;
    let newer = |name| Some(fs::metadata(web.join(name)).ok()?.modified().ok()? > built);
    let fix = if newer("package-lock.json")? {
        install
    } else if newer("index.html")?
        || newer("package.json")?
        || newer_source(&web.join("src"), built).ok()?
    {
        build
    } else {
        ""
    };
    Some(row(label, fix.is_empty(), fix))
}

/// A number to print with `.0`; None when it is not finite. Python and Rust
/// both format the exact binary value and send a tie to the even digit.
fn whole(x: f64) -> Option<f64> {
    if !x.is_finite() {
        return None;
    }
    Some(x)
}

/// A JSON number or null as Python reads it; None (refuse) for any other value.
fn number(value: Option<&Canon>) -> Option<Option<f64>> {
    match value {
        None | Some(Canon::Null) => Some(None),
        Some(Canon::Float(x)) => Some(Some(*x)),
        Some(Canon::Int(n)) => n.to_string().parse().ok().map(Some),
        Some(_) => None,
    }
}

/// True when nothing is at `path` (a dangling link counts as something).
fn absent(path: &Path) -> bool {
    matches!(std::fs::symlink_metadata(path), Err(e) if e.kind() == std::io::ErrorKind::NotFound)
}

/// True when `evidence.sources_list()` reads no entry under `key` from the
/// YAML file at `path`: no file, a null or empty document, a map without
/// `key`, or `key` holding an empty list. Any other shape (a source to
/// collect, `sources: null` that makes Python raise) returns false.
fn no_entries(store: &careerbrew_vault::store::Store, path: &Path, key: &str) -> bool {
    match store.read_yaml(path, Canon::Map(Vec::new()), true) {
        Ok(Canon::Map(pairs)) => {
            match pairs
                .iter()
                .find(|(k, _)| matches!(k, Canon::Str(name) if name == key))
            {
                None => true,
                Some((_, Canon::List(items))) => items.is_empty(),
                Some(_) => false,
            }
        }
        _ => false,
    }
}

/// True when no plugin evidence file lists a source or connector: each
/// file a plugin provides as `evidence_sources` reads as null or as a map
/// whose `sources` and `connectors` are absent or empty lists.
fn plugin_sources_free(store: &careerbrew_vault::store::Store, plugins: &[Installed]) -> bool {
    let Some(files) = redaction::plugin_resources(plugins, "evidence_sources") else {
        return false;
    };
    files.iter().all(
        |(_, path)| match store.read_yaml(path, Canon::Map(Vec::new()), true) {
            Ok(Canon::Null) => true,
            Ok(Canon::Map(pairs)) => ["sources", "connectors"].iter().all(|key| {
                match pairs
                    .iter()
                    .find(|(k, _)| matches!(k, Canon::Str(name) if name == key))
                {
                    None => true,
                    Some((_, Canon::List(items))) => items.is_empty(),
                    Some(_) => false,
                }
            }),
            _ => false,
        },
    )
}

/// True when `evidence.collect` has no source to read: the user sources
/// and connectors files and the plugin evidence files list none
/// (`careerbrew init` writes `sources: []`), and there is no base evidence
/// folder and no work feed.
fn collect_free(
    store: &careerbrew_vault::store::Store,
    ctx: &Ctx,
    repo: &Path,
    plugins: &[Installed],
) -> bool {
    let work = ctx.root.join("work");
    no_entries(store, &work.join("sources.yaml"), "sources")
        && no_entries(store, &work.join("connectors.yaml"), "connectors")
        && absent(&work.join("feed").join("events.jsonl"))
        && absent(&repo.join("knowledge").join("evidence_sources"))
        && plugin_sources_free(store, plugins)
}

/// One plugin `checkup` step (`checkup.plugin_steps`): skipped for a plugin
/// installed without `--allow-exec`, else its command.
enum PluginStep {
    Skip(String),
    Run {
        name: String,
        program: PathBuf,
        argv: Vec<String>,
        cwd: PathBuf,
    },
    /// An allowed step whose command is not found.
    Missing,
}

/// The file `subprocess.run` would start for `program` with `cwd`: a path
/// with a slash is read from `cwd`, a bare name from `PATH`. None when it
/// finds no file it may run (Python raises), or `PATH` has an entry that
/// is empty or relative.
fn resolve(program: &str, cwd: &Path) -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    let runnable = |path: &Path| {
        std::fs::metadata(path)
            .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
    };
    if program.is_empty() {
        return None;
    }
    if program.contains('/') {
        let path = if program.starts_with('/') {
            PathBuf::from(program)
        } else {
            cwd.join(program)
        };
        if path.starts_with(cwd)
            && path
                .ancestors()
                .take_while(|part| *part != cwd)
                .any(Path::is_symlink)
        {
            return None;
        }
        return runnable(&path).then_some(path);
    }
    let search = std::env::var("PATH").ok()?;
    for dir in search.split(':') {
        if !dir.starts_with('/') {
            return None;
        }
        let path = Path::new(dir).join(program);
        if runnable(&path) {
            return Some(path);
        }
    }
    None
}

/// Every plugin's `checkup` steps in lock order; None for a shape Python
/// reads another way or raises on.
fn plugin_steps(plugins: &[Installed]) -> Option<Vec<PluginStep>> {
    let mut out = Vec::new();
    for plugin in plugins {
        let list = match plugin.manifest.get("checkup") {
            None | Some(Value::Null) | Some(Value::Bool(false)) => continue,
            Some(Value::String(text)) if text.is_empty() => continue,
            Some(Value::Object(map)) if map.is_empty() => continue,
            Some(Value::Array(items)) => items,
            Some(_) => return None,
        };
        let owner = plugin.entry.get("name")?.as_str()?;
        let allowed = redaction::exec_allowed(plugin)?;
        for step in list {
            let step = step.as_object()?;
            let label = match step.get("name") {
                None => "step",
                Some(Value::String(text)) => text.as_str(),
                Some(_) => return None,
            };
            let name = format!("{owner}: {label}");
            if !allowed {
                out.push(PluginStep::Skip(name));
                continue;
            }
            let argv: Vec<String> = match step.get("run") {
                Some(Value::Array(items)) if !items.is_empty() => items
                    .iter()
                    .map(|item| item.as_str().map(str::to_owned))
                    .collect::<Option<_>>()?,
                _ => return None,
            };
            if argv.iter().any(|arg| arg.contains('\0')) {
                return None;
            }
            let Some(program) = resolve(&argv[0], &plugin.root) else {
                out.push(PluginStep::Missing);
                continue;
            };
            out.push(PluginStep::Run {
                name,
                program,
                argv,
                cwd: plugin.root.clone(),
            });
        }
    }
    Some(out)
}

/// The message of the `UnicodeDecodeError` Python's UTF-8 decoder raises
/// for `bytes`, or None when they decode. Rust's `Utf8Error` and CPython
/// both report the maximal invalid subpart.
pub(in crate::steps) fn decode_error(bytes: &[u8]) -> Option<String> {
    let error = std::str::from_utf8(bytes).err()?;
    let start = error.valid_up_to();
    let first = bytes[start];
    let (end, reason) = match error.error_len() {
        None => (bytes.len(), "unexpected end of data"),
        Some(len) if !(0xc2..=0xf4).contains(&first) => (start + len, "invalid start byte"),
        Some(len) => (start + len, "invalid continuation byte"),
    };
    Some(if end == start + 1 {
        format!("'utf-8' codec can't decode byte 0x{first:02x} in position {start}: {reason}")
    } else {
        format!(
            "'utf-8' codec can't decode bytes in position {start}-{}: {reason}",
            end - 1
        )
    })
}

/// Why a plugin step ended the run after its command started: Python
/// raised. The run is then answered natively, never handed over, so no
/// plugin command runs twice.
enum StepFail {
    /// Output that is not UTF-8: `UnicodeDecodeError`, a `ValueError`.
    Decode(String),
    /// The command did not start, though `resolve` found it.
    Start(String),
}

/// Runs one plugin step as `subprocess.run(..., capture_output=True,
/// text=True)` does and returns its row. Python decodes stdout, then
/// stderr, and raises on the first that is not UTF-8.
fn plugin_row(step: &PluginStep) -> Result<CheckRow, StepFail> {
    use std::os::unix::process::{CommandExt, ExitStatusExt};
    let (name, program, argv, cwd) = match step {
        PluginStep::Skip(name) => {
            return Ok(row(
                &format!("{name} (skipped: plugin installed without --allow-exec)"),
                true,
                "",
            ));
        }
        PluginStep::Run {
            name,
            program,
            argv,
            cwd,
        } => (name, program, argv, cwd),
        // `run` stops before any write when a command is missing.
        PluginStep::Missing => return Ok(row("plugin checkup", false, NO_TOOL)),
    };
    let out = std::process::Command::new(program)
        .arg0(&argv[0])
        .args(&argv[1..])
        .current_dir(cwd)
        .stdin(std::process::Stdio::inherit())
        .output()
        .map_err(|error| StepFail::Start(error.to_string()))?;
    if let Some(message) = decode_error(&out.stdout).or_else(|| decode_error(&out.stderr)) {
        return Err(StepFail::Decode(message));
    }
    let code = match out.status.code() {
        Some(code) => code,
        None => -out.status.signal().unwrap_or_default(),
    };
    Ok(if code == 0 {
        row(name, true, "")
    } else {
        row(name, false, &format!("exit {code}"))
    })
}

/// `evidence._existing_ids()`: every stored row must be a JSON object with
/// a text `id`, read line by line as Python's `splitlines` does; None
/// (refuse) for anything else. An id stored twice also refuses:
/// `store.upsert_jsonl` then rewrites the file with one row per id.
fn stored_ids_ok(store: &careerbrew_vault::store::Store, path: &Path) -> Option<()> {
    if absent(path) {
        return Some(());
    }
    let text = store.read_text(path, Some(""), true).ok()??;
    let mut seen = std::collections::HashSet::new();
    for line in text.split('\n') {
        if line.contains([
            '\r', '\u{0b}', '\u{0c}', '\u{1c}', '\u{1d}', '\u{1e}', '\u{85}', '\u{2028}',
            '\u{2029}',
        ]) {
            return None;
        }
        if line.trim().is_empty() {
            continue;
        }
        let row: careerbrew_setup::serde_json::Value =
            careerbrew_setup::serde_json::from_str(line).ok()?;
        let id = row.as_object()?.get("id")?.as_str()?;
        if !seen.insert(id.to_owned()) {
            return None;
        }
    }
    Some(())
}

/// The refresh to write first, and what its row is built from.
struct Planned {
    refresh: refresh::Refresh,
    reading: careerbrew_projects::views::Reading,
    now: chrono::DateTime<chrono::FixedOffset>,
}

fn refresh_note(refreshed: usize, proposed: usize) -> String {
    format!("; refreshed {refreshed}, proposed {proposed} new source(s)")
}

impl Planned {
    /// Write the refresh. The row comes from the records it saved: they hold
    /// what the notes import added. None when they could not be saved.
    fn apply(&self, ctx: &Ctx) -> Option<CheckRow> {
        let (every, refreshed, proposed) = self.refresh.apply(ctx)?;
        project_row(
            ctx,
            &self.reading,
            self.now,
            &every,
            true,
            refresh_note(refreshed, proposed),
        )
    }
}

/// `checkup.projects_step`: the row, and the refresh to write first.
fn projects_step(
    ctx: &Ctx,
    vault: &careerbrew_vault::transfer::Context,
    offline: bool,
) -> Option<(CheckRow, Option<Planned>)> {
    use super::super::rust24::load_projects;
    let store = vault.store();
    let now = rust18::py_now_utc(ctx)?;
    let mut every = load_projects(&store, &ctx.root)?;
    let policy = careerbrew_setup::plugins::effective_policy().ok()?;
    let reading = super::super::rust24::project_reading(ctx, &policy)?;
    let stale = refresh::stale_sources(ctx, &reading, now, &every, false)?;
    let mut done = None;
    let mut found = String::new();
    if !offline && !stale.is_empty() {
        let read_allowed = ctx.terminal()
            || policy
                .get("agent_may_read_business")
                .and_then(serde_json::Value::as_bool)?;
        // The refresh also seals a plaintext file, before the encryption row counts.
        if store.encryption_enabled() && !sealed(&ctx.root.join("work").join("projects.yaml"))? {
            return None;
        }
        // The row reads these records again after the requests.
        project_row(ctx, &reading, now, &every, false, String::new())?;
        let planned = refresh::plan(ctx, vault, &reading, now, read_allowed, every)?;
        found = refresh_note(planned.refreshed, planned.proposed);
        every = planned.every.clone();
        done = Some(planned);
    }
    let sent = done.as_ref().is_some_and(|refresh| refresh.sent);
    let expected = match project_row(ctx, &reading, now, &every, false, found.clone()) {
        Some(expected) => expected,
        None if sent => row("project sources fresh", false, "ValueError"),
        None => return None,
    };
    let planned = done.map(|refresh| Planned {
        refresh,
        reading,
        now,
    });
    Some((expected, planned))
}

/// The "project sources fresh" row of these records.
fn project_row(
    ctx: &Ctx,
    reading: &careerbrew_projects::views::Reading,
    now: chrono::DateTime<chrono::FixedOffset>,
    every: &[(String, Canon)],
    written: bool,
    mut found: String,
) -> Option<CheckRow> {
    use super::super::rust24::{get, plain_map};
    let mut stale = refresh::stale_sources(ctx, reading, now, every, written)?;
    let mut bad_memory = Vec::new();
    for (name, project) in every {
        match get(plain_map(project)?, "memory") {
            Some(Canon::Str(path))
                if Path::new(path)
                    .file_name()
                    .is_some_and(|n| n == "MEMORY.md") =>
            {
                bad_memory.push(name.clone());
            }
            Some(Canon::Str(_) | Canon::Null) | None => (),
            _ => return None,
        }
    }
    let agent = stale.iter().filter(|s| s.agent).count();
    if agent > 0 {
        found.push_str(&format!(
            "; {agent} more the agent reads itself (agent_reads)"
        ));
    }
    stale.retain(|s| !s.agent);
    if let Some(first) = bad_memory.first() {
        let found_row = row(
            &format!(
                "project notes paths ({} point at a MEMORY.md index)",
                bad_memory.join(", ")
            ),
            false,
            &format!("careerbrew work project memory {first} <folder or file>"),
        );
        return Some(found_row);
    }
    let Some(first) = stale.first() else {
        let label = format!("project sources fresh (0 stale{found})");
        return Some(row(&label, true, ""));
    };
    let found_row = row(
        &format!(
            "project sources fresh ({} stale; stalest: {} {} {}{found})",
            stale.len(),
            first.project,
            first.kind,
            first.reference
        ),
        false,
        &format!(
            "read it, then careerbrew work project check {} {}",
            first.project, first.reference
        ),
    );
    Some(found_row)
}

fn sealed(path: &Path) -> Option<bool> {
    Some(fs::read(path).ok()?.starts_with(careerbrew_vault::MAGIC))
}

/// `checkup._pushable`: a URL, a `user@host:path` form, or a folder that
/// exists. None for another user's `~name` folder.
pub(in crate::steps) fn pushable(url: &str) -> Option<bool> {
    let head = url
        .split(|c: char| c == '/' || c.is_whitespace())
        .next()
        .unwrap_or("");
    let account = head
        .char_indices()
        .skip(1)
        .find(|(_, c)| *c == '@')
        .is_some_and(|(at, _)| {
            // Step over one character: the host may start with a wide one.
            let mut host = head[at + 1..].chars();
            host.next().is_some() && host.as_str().contains(':')
        });
    if url.contains("://") || account {
        return Some(true);
    }
    let path = match url.strip_prefix('~') {
        None => PathBuf::from(url),
        Some(rest) if rest.is_empty() || rest.starts_with('/') => {
            PathBuf::from(std::env::var_os("HOME")?).join(rest.trim_start_matches('/'))
        }
        Some(_) => return None,
    };
    Some(path.exists())
}

/// `checkup.pull_only_step` on a corporate machine.
fn pull_only_row(repo: &Path) -> Option<CheckRow> {
    let repo = std::env::var_os("CAREERBREW_REPO_DIR")
        .filter(|folder| !folder.is_empty())
        .map_or_else(|| repo.to_path_buf(), PathBuf::from);
    let out = std::process::Command::new("git")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .arg("-C")
        .arg(repo)
        .args(["remote", "get-url", "--push", "origin"])
        .output()
        .ok()?;
    let url = String::from_utf8(out.stdout).ok()?;
    let url = url.trim();
    let ok = !out.status.success() || url.is_empty() || !pushable(url)?;
    Some(row(
        "pull-only clone (push to origin disabled)",
        ok,
        if ok {
            ""
        } else {
            "git remote set-url --push origin DISABLED"
        },
    ))
}

/// `checkup.cloud_step` on a corporate machine.
fn cloud_row(ctx: &Ctx, context: &careerbrew_vault::transfer::Context) -> Option<CheckRow> {
    let mut found: Vec<String> = context
        .configured_targets()
        .ok()?
        .iter()
        .map(|target| context.cloud_synced(target).to_string())
        .chain([context.cloud_synced(&ctx.root).to_string()])
        .filter(|service| !service.is_empty())
        .collect();
    found.sort();
    found.dedup();
    let names = if found.is_empty() {
        "none found".to_owned()
    } else {
        found.join(", ")
    };
    Some(row(
        &format!("no cloud-synced data or backups ({names})"),
        found.is_empty(),
        if found.is_empty() {
            ""
        } else {
            "careerbrew machine ready"
        },
    ))
}

/// `checkup.ready_step` on a corporate machine: `machine ready`'s counts.
fn ready_row(ctx: &Ctx) -> Option<CheckRow> {
    let facts = machine_facts::readiness(ctx)?;
    let mut rows = careerbrew_setup::machine::readiness_rows(&facts);
    rows.extend(machine_facts::native_problem());
    let mut bad = 0;
    for found in &rows {
        bad += usize::from(!found.get("ok").and_then(Value::as_bool)?);
    }
    Some(row(
        &format!("corporate readiness {}/{}", rows.len() - bad, rows.len()),
        bad == 0,
        if bad == 0 {
            ""
        } else {
            "careerbrew machine ready"
        },
    ))
}

/// The place of the encryption row among the first rows of [`run`].
const ENCRYPTION_ROW: usize = 8;

fn encryption_row(status: &careerbrew_vault::bulk::Status, copies: usize) -> CheckRow {
    // A copy left by a stopped conversion is plain text too (#3296).
    let plaintext = status.files - status.sealed + copies;
    let bad = status.enabled && plaintext > 0;
    row(
        &format!("data encryption ({plaintext} file(s) not sealed by data encryption)"),
        !bad,
        if bad { "careerbrew data encrypt" } else { "" },
    )
}

/// Include both Program and ProgramArguments, but never print either.
fn python_job(job: &plist::Dictionary) -> bool {
    let args = job
        .get("ProgramArguments")
        .and_then(plist::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(plist::Value::as_string);
    let text = job
        .get("Program")
        .and_then(plist::Value::as_string)
        .into_iter()
        .chain(args)
        .collect::<Vec<_>>()
        .join(" ");
    careerbrew_setup::plugins::uses_python_program(&text)
}

/// Read only the user's own regular plist files. No job arguments or parser
/// diagnostics enter the report. Never run or reload a job here.
fn launch_agent_rows(rows: &mut Vec<CheckRow>) {
    let Some(home) = std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
    else {
        return;
    };
    let library = home.join("Library");
    let folder = library.join("LaunchAgents");
    for dir in [&library, &folder] {
        if dir.is_symlink() {
            let name = if dir == &library {
                "Library"
            } else {
                "LaunchAgents"
            };
            rows.push(row(
                &format!("LaunchAgents check not complete: {name} is a link"),
                false,
                "Inspect the linked folder manually",
            ));
            return;
        }
    }
    let entries = match fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return,
        Err(_) => {
            rows.push(row(
                "LaunchAgents check not complete",
                false,
                "Check access to your LaunchAgents folder",
            ));
            return;
        }
    };
    let mut names = Vec::new();
    let mut invalid = Vec::new();
    let mut read = 0;
    for entry in entries {
        let Ok(entry) = entry else {
            invalid.push("unreadable directory entry".to_owned());
            continue;
        };
        let path = entry.path();
        if path.extension().is_none_or(|ext| ext != "plist") {
            continue;
        }
        let file = entry
            .file_name()
            .to_string_lossy()
            .replace(char::is_control, " ");
        if !entry.file_type().is_ok_and(|kind| kind.is_file()) {
            invalid.push(file);
            continue;
        }
        let Ok(plist::Value::Dictionary(job)) = plist::Value::from_file(&path) else {
            invalid.push(file);
            continue;
        };
        if job
            .get("Program")
            .and_then(plist::Value::as_string)
            .is_none()
            && job
                .get("ProgramArguments")
                .and_then(plist::Value::as_array)
                .and_then(|args| args.first())
                .and_then(plist::Value::as_string)
                .is_none()
        {
            invalid.push(file);
            continue;
        }
        read += 1;
        if python_job(&job) {
            let label = job
                .get("Label")
                .and_then(plist::Value::as_string)
                .filter(|s| !s.is_empty())
                .unwrap_or(&file);
            names.push(label.replace(char::is_control, " "));
        }
    }
    if names.is_empty() && invalid.is_empty() {
        rows.push(row(&format!("LaunchAgents: {read} files read"), true, ""));
    }
    names.sort();
    for name in names {
        rows.push(row(
            &format!("LaunchAgent {name} uses the Python package"),
            false,
            "Use the installed careerbrew launcher instead of Python or uv, then reload the job",
        ));
    }
    invalid.sort();
    for file in invalid {
        rows.push(row(
            &format!("LaunchAgents check not complete: {file}"),
            false,
            "Check for linked, unreadable or invalid job files",
        ));
    }
}

/// Runs `checkup` natively; None hands it over to Python.
pub(super) fn run(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let mut jobs = Vec::new();
    launch_agent_rows(&mut jobs);
    let result = run_checks(args, ctx, &mut jobs);
    // A handoff replaces this process. Print the rows first, and never
    // expose names if the ordinary redaction sources are unavailable.
    if result.is_none() && !jobs.is_empty() {
        if let Ok(terms) = redaction::terms_for_print(&ctx.root) {
            for job in jobs {
                let mark = if job.ok { "pass" } else { "FAIL" };
                let line = format!("{mark}  {} {}", job.label, job.fix);
                eprintln!(
                    "{}",
                    careerbrew_policy::outputs::redact_union(line.trim_end(), &terms)
                );
            }
        } else {
            eprintln!("FAIL  LaunchAgents check cannot show results safely; check redaction terms");
        }
    }
    result
}

fn run_checks(args: &Parsed, ctx: &Ctx, jobs: &mut Vec<CheckRow>) -> Option<Outcome> {
    let offline = args.flag("offline");
    if !offline {
        if let Some((name, wrong, fix)) = careerbrew_sources::transport::checkup_proxy_error() {
            let message = careerbrew_vault::damaged::message("proxy settings", &name, wrong, fix);
            return Some(Outcome {
                stdout: String::new(),
                stderr: format!("{message}\n"),
                code: 1,
                emit_event: false,
            });
        }
    }
    if !review_clock_ok() {
        return None;
    }
    let corporate = careerbrew_setup::machine::role().ok()? == "corporate";
    let context = careerbrew_vault::transfer::Context::from_env().ok()?;
    let store = context.store();
    // As in Python, a home with nothing sealed yet gets its key on first write.
    if store.encryption_enabled()
        && !context.key_file.is_file()
        && careerbrew_vault::keyfile::has_sealed_data(&ctx.root)
    {
        return blocked(NO_KEY);
    }
    let plugins = redaction::installed()?;
    let terms = redaction::sensitive_terms(&ctx.root, &plugins)?;
    let scan_terms = redaction::plugin_terms(&plugins, 1)?;
    let python = careerbrew_setup::plugins::python_form(&plugins);
    // The parity verifier declines links and non-UTF-8 names. The normal
    // plugin verifier hashes regular files without following links.
    let verified = redaction::verify(&plugins).or_else(|| careerbrew_setup::plugins::verify().ok());
    let integrity = match &verified {
        Some(entries) => {
            let changed = entries.iter().filter(|(_, same)| !same).count();
            row(
                &format!("plugin files unchanged ({changed} changed)"),
                changed == 0,
                if changed == 0 {
                    ""
                } else {
                    "careerbrew plugin refresh"
                },
            )
        }
        None if !python.skipped.is_empty() => row(
            "plugin files could not be verified",
            false,
            "careerbrew plugin verify",
        ),
        None => return None,
    };
    let repo = repo_root()?;
    let (pull_only, cloud, ready) = if corporate {
        (
            pull_only_row(&repo)?,
            cloud_row(ctx, &context)?,
            ready_row(ctx)?,
        )
    } else {
        (
            row("pull-only clone (personal role: not required)", true, ""),
            row(
                "no cloud-synced data or backups (personal role: not required)",
                true,
                "",
            ),
            row(
                "corporate readiness (personal role: not required)",
                true,
                "",
            ),
        )
    };
    if !absent(&ctx.root.join("goals.yaml")) {
        super::super::rust21::goals_readable(&context)?;
        let goals = rust18::peek_map_yaml(&ctx.root.join("goals.yaml"))?;
        if let Some(items) = goals.get("long_term") {
            for item in items.as_array()? {
                if item
                    .as_object()?
                    .get("text")
                    .is_some_and(|text| !text.is_string())
                {
                    return None;
                }
            }
        }
    }
    let steps = plugin_steps(&plugins)?;
    if steps.iter().any(|step| matches!(step, PluginStep::Missing)) {
        return blocked(NO_TOOL);
    }
    let settings = match store
        .read_yaml(
            &ctx.root.join("settings.yaml"),
            Canon::Map(Vec::new()),
            false,
        )
        .ok()?
    {
        Canon::Null => json!({}),
        value @ Canon::Map(_) => value::from_canon(&value),
        _ => return None,
    };
    let pages = pages_on(&settings)?;
    if pages {
        summaries(&reports_folder(ctx))?;
    }
    let root_text = shown_root(ctx)?;

    // Every input is read before any write, so a refusal leaves nothing.
    let arch = arch_row()?;
    let collecting = !offline && !collect_free(&store, ctx, &repo, &plugins);
    if !offline && !collecting {
        stored_ids_ok(&store, &ctx.root.join("work").join("evidence.jsonl"))?;
    }
    let web = web_row(&repo.join("web"))?;
    let scan = careerbrew_setup::leak_check::scan_repo(&repo, false, &scan_terms);
    let findings = scan.findings.len();
    let status = careerbrew_vault::bulk::status(&store).ok()?;
    let copies = careerbrew_vault::bulk::interrupted_copies(&store)
        .ok()?
        .len();
    let problem = rust18::target_problem(ctx, args);
    let mut asm = if problem.is_none() {
        Some(rust18::coverage_assessment(args, ctx)?)
    } else {
        None
    };
    let state = ctx.root.join("checkup.json");
    let last = match store.read_json(&state, Canon::Map(Vec::new()), true).ok()? {
        Canon::Map(pairs) => number(
            pairs
                .iter()
                .find(|(k, _)| matches!(k, Canon::Str(key) if key == "coverage"))
                .map(|(_, v)| v),
        )?,
        _ => return None,
    };
    let change = |overall: f64| -> Option<(f64, String)> {
        let delta = match last {
            None => "first run".to_owned(),
            Some(last) => format!(
                "{:+.0} points since last checkup",
                whole((overall - last) * 100.0)?
            ),
        };
        Some((whole(overall * 100.0)?, delta))
    };
    let (mut pct, mut delta) = change(asm.as_ref().map_or(0.0, |a| a.overall))?;
    if collecting {
        super::super::rust28b2_collect::collect_ready(ctx)?;
    }
    // The refresh sends requests, and Python would send them again after a
    // hand-over. So this step comes after every check above.
    let (projects, planned) = projects_step(ctx, &context, offline)?;

    let mut rows = vec![
        projects,
        pull_only,
        cloud,
        arch,
        web,
        integrity,
        ready,
        row(
            &format!("privacy scan {findings} finding(s)"),
            findings == 0,
            if findings == 0 {
                ""
            } else {
                "careerbrew privacy scan"
            },
        ),
        encryption_row(&status, copies),
    ];
    // Python catches errors per step. Once collection starts a hand-over
    // would repeat the event or the write.
    // `research.refresh` is Python's first write. With a collect it runs
    // once the collect can no longer hand over.
    let mut marked = None;
    // The error `coverage_step` would raise on a row this run collected.
    let mut raised = None;
    // Python counts the files after its refresh and before the collect.
    let mut after_refresh = None;
    let mut mark = || {
        if let Some(planned) = planned.as_ref().filter(|_| marked.is_none()) {
            marked = Some(planned.apply(ctx));
            after_refresh = careerbrew_vault::bulk::status(&store).ok();
        }
    };
    if offline {
        rows.push(row("evidence collect (skipped: --offline)", true, ""));
    } else if collecting {
        // The first write of this run: its refusal still hands over.
        let sent = planned.as_ref().is_some_and(|p| p.refresh.sent);
        let collected = super::super::rust28b2_collect::collect_step(ctx, sent, &mut mark)?;
        mark();
        match collected {
            Some((new, errors)) => {
                rows.push(row(
                    &format!("evidence collect {new} new, {errors} source error(s)"),
                    errors == 0,
                    if errors == 0 {
                        ""
                    } else {
                        "careerbrew work collect"
                    },
                ));
                // The new evidence counts in this run's coverage.
                match rust18::coverage_after_collect(args, ctx) {
                    Ok(after) => match change(after.overall) {
                        Some(found) => {
                            (pct, delta) = found;
                            asm = Some(after);
                        }
                        None => raised = Some("ValueError"),
                    },
                    Err(error) => raised = Some(error),
                }
            }
            None => rows.push(row("collect", false, "OSError")),
        }
    } else {
        mark();
        let work = ctx.root.join("work");
        let lock = fs::create_dir_all(work.join("feed")).and_then(|()| {
            fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(work.join(".evidence.jsonl.lock"))
        });
        match lock {
            Err(error) => rows.push(row("collect", false, os_error_name(&error))),
            Ok(_) => {
                emit_fields(
                    &ctx.root,
                    "work.collect",
                    &[
                        ("status", Canon::Str("ok".into())),
                        ("new", canon_int(0)),
                        ("errors", canon_int(0)),
                    ],
                );
                rows.push(row("evidence collect 0 new, 0 source error(s)", true, ""));
            }
        }
    }
    match marked {
        Some(None) => return Some(not_finished(ctx, "could not save the source states")),
        // The first row is the projects one.
        Some(Some(saved)) => rows[0] = saved,
        None => (),
    }
    if let Some(status) = after_refresh {
        rows[ENCRYPTION_ROW] = encryption_row(&status, copies);
    }
    // `coverage_step` saves this run's coverage, then `checkup.run` logs.
    // A step that raised saves nothing: the old coverage stays.
    if let Some(error) = problem {
        rows.push(row("promo coverage", false, &error));
    } else if let Some(error) = raised {
        rows.push(row("coverage", false, error));
    } else if let Some(asm) = asm {
        match store.write_json(
            &state,
            &Canon::Map(vec![
                (Canon::Str("at".into()), Canon::Str(asm.at.clone())),
                (Canon::Str("coverage".into()), Canon::Float(asm.overall)),
            ]),
        ) {
            Ok(()) => rows.push(row(
                &format!("promo coverage {pct:.0}% ({delta})"),
                true,
                "",
            )),
            Err(careerbrew_vault::atomic::StoreError::Io(error)) => {
                rows.push(row("coverage", false, os_error_name(&error)))
            }
            Err(_) => return Some(not_finished(ctx, "could not save checkup coverage")),
        }
    }
    // `checkup.plugin_steps` runs after the other steps, as in Python. From
    // the first command on, a failure is answered here (see `StepFail`).
    for step in &steps {
        match plugin_row(step) {
            Ok(found) => rows.push(found),
            Err(StepFail::Decode(message)) => {
                let message = careerbrew_policy::outputs::redact(&message, &terms);
                return Some(super::super::rust14::cli_error(
                    ctx,
                    "checkup",
                    "unicodedecodeerror",
                    &message,
                ));
            }
            Err(StepFail::Start(message)) => return Some(not_finished(ctx, &message)),
        }
    }
    if !python.skipped.is_empty() {
        rows.push(row(
            &format!(
                "Python inventory not complete ({} skipped): {}",
                python.skipped.len(),
                python.examples().join(", ")
            ),
            false,
            "careerbrew plugin list",
        ));
    }
    if !python.uses.is_empty() {
        let files: Vec<String> = python
            .uses
            .iter()
            .map(|(file, replacement)| format!("{file} (use `{replacement}`)"))
            .collect();
        rows.push(row(
            &format!(
                "{} plugin file(s) use the Python form, which stops when Python goes: {}",
                files.len(),
                files.join(", ")
            ),
            false,
            "careerbrew plugin list",
        ));
    }
    rows.append(jobs);
    let bad = rows.iter().filter(|r| !r.ok).count();
    emit_fields(
        &ctx.root,
        "checkup",
        &[
            ("failed", canon_int(bad)),
            (
                "status",
                Canon::Str(if bad == 0 { "ok" } else { "fail" }.into()),
            ),
        ],
    );
    let total = rows.len();
    let checks = Checks {
        run: "checkup",
        title: TITLE,
        again: if offline { AGAIN_OFFLINE } else { AGAIN_ONLINE },
        pass: "pass",
        headline: format!("checkup: {}/{total} passed", total - bad),
        terms: &terms,
        utf8: true,
    };
    // Coverage and the checkup event are already saved, even without
    // plugin commands. A retry would compute the delta against this run.
    const MESSAGE: &str = "the run page could not be written";
    Some(
        match finish_checks(ctx, &checks, &rows, pages, &root_text) {
            Ok(Some(page)) => page,
            Ok(None) => not_finished(ctx, MESSAGE),
            Err(error) => not_finished(ctx, &format!("{MESSAGE}: {error}")),
        },
    )
}

/// A plugin launch or report write failed after the run changed the home.
/// Report one error and exit 1 without retrying or printing a traceback.
fn not_finished(ctx: &Ctx, message: &str) -> Outcome {
    let _ = careerbrew_feed::emit(
        &ctx.root,
        "cli.error",
        vec![
            ("command", Canon::Str("checkup".into())),
            ("error", Canon::Str("oserror".into())),
            ("via", Canon::Str(ctx.env.caps.via.into())),
        ],
    );
    Outcome {
        stdout: String::new(),
        stderr: format!("error: {message}\n"),
        code: 1,
        emit_event: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, UNIX_EPOCH};

    #[test]
    fn a_failed_mac_probe_cannot_confirm_a_translated_program() {
        let intel = "sysctl: unknown oid 'hw.optional.arm64'\n";
        assert!(mac_arch("x86_64", Some(1), "", intel).ok);
        assert!(!mac_arch("x86_64", Some(2), "", intel).ok);
        for (exit, answer) in [(1, ""), (1, "1"), (0, ""), (0, "?")] {
            let check = mac_arch("x86_64", Some(exit), answer, "");
            assert!(!check.ok);
            assert!(check.fix.contains("processor"));
        }
        assert!(mac_arch("x86_64", Some(0), "0\n", "").ok);
        assert!(!mac_arch("x86_64", Some(0), "1\n", "").ok);
    }

    #[test]
    fn a_translated_program_never_recommends_rebuilding_python() {
        for (hw, py, ok) in [
            ("arm64", "x86_64", false),
            ("arm64", "arm64", true),
            ("aarch64", "arm64", true),
        ] {
            let found = arch_result(hw, py);
            assert_eq!(found.ok, ok, "{hw} {py}");
            assert!(!found.fix.contains(".venv"));
            assert_eq!(found.fix.is_empty(), ok);
        }
    }

    #[test]
    fn a_missing_web_build_names_the_command() {
        let dir = tempfile::tempdir().unwrap();
        let row = web_row(dir.path()).unwrap();
        assert!(!row.ok);
        assert!(row.fix.contains("npm run build"), "{}", row.fix);
    }

    #[test]
    fn stale_web_inputs_fail_until_rebuilt() {
        let dir = tempfile::tempdir().unwrap();
        let web = dir.path();
        fs::create_dir_all(web.join("src/views")).unwrap();
        fs::create_dir(web.join("dist")).unwrap();
        let inputs = [
            "index.html",
            "package.json",
            "src/views/app.tsx",
            "package-lock.json",
        ];
        let stamp = |name: &str, seconds| {
            fs::File::create(web.join(name))
                .unwrap()
                .set_modified(UNIX_EPOCH + Duration::from_secs(seconds))
                .unwrap();
        };
        for input in inputs {
            stamp(input, 10);
        }
        for input in inputs {
            stamp("dist/index.html", 20);
            stamp(input, 30);
            let stale = web_row(web).unwrap();
            assert!(!stale.ok, "{input}");
            let expected = if input == "package-lock.json" {
                "cd web && npm ci && npm run build"
            } else {
                "cd web && npm run build"
            };
            assert_eq!(stale.fix, expected, "{input}");
            stamp("dist/index.html", 30);
            let rebuilt = web_row(web).unwrap();
            assert!(rebuilt.ok, "{input}");
            assert!(rebuilt.fix.is_empty(), "{input}: {}", rebuilt.fix);
            stamp(input, 10);
        }
    }
}
