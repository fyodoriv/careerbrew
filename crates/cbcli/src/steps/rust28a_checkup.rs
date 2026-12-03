//! Native `careerbrew checkup` (`cli.cmd_checkup`, `checkup.run`,
//! `runs.checkup`, `report.finish`; issue #452).
//!
//! It serves the usual personal-machine run natively: a personal role, no
//! `work/projects.yaml` (no stale source), a clean privacy scan of the
//! checkout, and a promo coverage `promo.assess` reads as Rust does
//! (`rust18::assessment`). It writes `checkup.json`, the `checkup` event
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
//! commands run before this run writes anything, so a refusal never leaves
//! a half run; Python runs them last.
//!
//! Every other run returns None, and `rust28a` hands it over to the
//! checkout's Python as before: a run without `--offline` that has an
//! evidence source to read (see `collect_free`), a corporate role, a
//! projects file, a privacy finding or an unfinished scan, an unknown
//! ladder or level, long-term goals, a `checkup.json` that is not a map
//! with a number or null `coverage`, a coverage that sits on a rounding
//! tie, a venv Python built for another CPU than this binary, a plugin or
//! terms input `careerbrew_setup::redaction` refuses, a plugin step whose
//! command is not found or prints text that is not UTF-8, a sealed home
//! with no key file, and a clock, zone or data root Python could read
//! another way.
//!
//! Without `--offline` the evidence collect runs too (`checkup.collect_step`,
//! `evidence.collect`). It is served when there is nothing to read: a
//! `work/sources.yaml` and `work/connectors.yaml` that list none (or are
//! absent; `careerbrew init` writes `sources: []`), no plugin, no base
//! evidence folder and no work feed. Then `evidence.collect` finds 0 new
//! items and 0 errors: it makes the `work/` and `work/feed/` folders and the
//! evidence lock file, reads the stored evidence ids, and logs a
//! `work.collect` row before the `checkup` row.
use super::super::rust18;
use super::super::rust28c_ready::{finish_checks, pages_on, CheckRow, Checks};
use super::super::unowned::{
    canon_int, emit_fields, repo_root, reports_folder, review_clock_ok, shown_root, summaries,
};
use super::super::Ctx;
use crate::args::Parsed;
use crate::Outcome;
use careerbrew_setup::plugins::Installed;
use careerbrew_setup::redaction;
use careerbrew_setup::serde_json::{json, Value};
use careerbrew_setup::value;
use careerbrew_vault::canon::Canon;
use std::path::{Path, PathBuf};

const TITLE: &str = "careerbrew checkup";
const AGAIN_OFFLINE: &str = "careerbrew checkup --offline";
const AGAIN_ONLINE: &str = "careerbrew checkup";
/// `arch_step`'s fix.
const ARCH_FIX: &str =
    "rm -rf .venv && uv venv --python cpython-3.12-macos-aarch64-none && uv sync";

/// `platform.machine()` as Python names this binary's CPU.
fn own_arch() -> Option<&'static str> {
    match std::env::consts::ARCH {
        "aarch64" if cfg!(target_os = "macos") => Some("arm64"),
        "aarch64" => Some("aarch64"),
        "x86_64" => Some("x86_64"),
        _ => None,
    }
}

/// The CPU a thin Mach-O or ELF executable is built for, in `platform.machine()`
/// names; None for any other file (a fat binary, a script).
fn file_arch(path: &Path) -> Option<&'static str> {
    use std::io::Read;
    let mut head = [0u8; 20];
    std::fs::File::open(path).ok()?.read_exact(&mut head).ok()?;
    if head[..4] == [0xcf, 0xfa, 0xed, 0xfe] {
        return match u32::from_le_bytes([head[4], head[5], head[6], head[7]]) {
            0x0100_000c => Some("arm64"),
            0x0100_0007 => Some("x86_64"),
            _ => None,
        };
    }
    if head[..4] == [0x7f, b'E', b'L', b'F'] && head[5] == 1 {
        return match u16::from_le_bytes([head[18], head[19]]) {
            0x3e => Some("x86_64"),
            0xb7 => Some("aarch64"),
            _ => None,
        };
    }
    None
}

/// `arch_step()`: the venv Python's CPU on this hardware. The venv Python
/// is this binary's CPU; a venv Python known to be built for another CPU
/// refuses.
fn arch_row() -> Option<CheckRow> {
    let py = own_arch()?;
    let built = super::checkout_python();
    if built
        .as_deref()
        .and_then(file_arch)
        .is_some_and(|found| found != py)
    {
        return None;
    }
    let hw = if cfg!(target_os = "macos") {
        match std::process::Command::new("sysctl")
            .args(["-n", "hw.optional.arm64"])
            .output()
        {
            Ok(out) if String::from_utf8_lossy(&out.stdout).trim() == "1" => "arm64",
            Ok(_) => py,
            // No `sysctl` on `PATH`: `arch_step` raises, and `checkup.run`
            // keeps the error's class name as the fix.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Some(row("arch", false, "FileNotFoundError"));
            }
            Err(_) => return None,
        }
    } else {
        py
    };
    let pair = |a: &str| a == "arm64" || a == "aarch64";
    let good = hw == py || (pair(hw) && pair(py));
    Some(row(
        &format!("venv architecture {py} on {hw} hardware"),
        good,
        if good { "" } else { ARCH_FIX },
    ))
}

fn row(label: &str, ok: bool, fix: &str) -> CheckRow {
    CheckRow {
        ok,
        label: label.to_owned(),
        fix: fix.to_owned(),
    }
}

/// `f"{x:.0f}"` without a tie, where Python's and Rust's rounding could
/// be read two ways; None on a tie.
fn whole(x: f64) -> Option<f64> {
    if !x.is_finite() || (x.abs().fract() - 0.5).abs() < 1e-9 {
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
            let program = resolve(&argv[0], &plugin.root)?;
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

/// Runs one plugin step as `subprocess.run(..., capture_output=True,
/// text=True)` does and returns its row; None when its output is not UTF-8
/// (Python raises) or it cannot start.
fn plugin_row(step: &PluginStep) -> Option<CheckRow> {
    use std::os::unix::process::{CommandExt, ExitStatusExt};
    let (name, program, argv, cwd) = match step {
        PluginStep::Skip(name) => {
            return Some(row(
                &format!("{name} (skipped: plugin installed without --allow-exec)"),
                true,
                "",
            ))
        }
        PluginStep::Run {
            name,
            program,
            argv,
            cwd,
        } => (name, program, argv, cwd),
    };
    let out = std::process::Command::new(program)
        .arg0(&argv[0])
        .args(&argv[1..])
        .current_dir(cwd)
        .stdin(std::process::Stdio::inherit())
        .output()
        .ok()?;
    String::from_utf8(out.stdout).ok()?;
    String::from_utf8(out.stderr).ok()?;
    let code = match out.status.code() {
        Some(code) => code,
        None => -out.status.signal()?,
    };
    Some(if code == 0 {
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

/// Runs `checkup` natively; None hands it over to Python.
pub(super) fn run(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let offline = args.flag("offline");
    if !review_clock_ok() {
        return None;
    }
    if careerbrew_setup::machine::role().ok()? == "corporate" {
        return None;
    }
    if ctx.root.join("work").join("projects.yaml").exists() || ctx.root.join("goals.yaml").exists()
    {
        return None;
    }
    let context = careerbrew_vault::transfer::Context::from_env().ok()?;
    let store = context.store();
    if store.encryption_enabled() && !context.key_file.is_file() {
        return None;
    }
    let plugins = redaction::installed()?;
    let terms = redaction::sensitive_terms(&ctx.root, &plugins)?;
    let scan_terms = redaction::plugin_terms(&plugins)?;
    let changed = redaction::verify(&plugins)?
        .iter()
        .filter(|(_, same)| !same)
        .count();
    let steps = plugin_steps(&plugins)?;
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
    let kept = if pages {
        summaries(&reports_folder(ctx))?
    } else {
        Vec::new()
    };
    let root_text = shown_root(ctx)?;
    if !root_text.is_ascii() {
        return None;
    }

    // Every input is read before any write, so a refusal leaves nothing.
    let arch = arch_row()?;
    let repo = repo_root()?;
    if !offline {
        if !collect_free(&store, ctx, &repo, &plugins) {
            return None;
        }
        stored_ids_ok(&store, &ctx.root.join("work").join("evidence.jsonl"))?;
    }
    let web = repo.join("web").join("dist").join("index.html").exists();
    let scan = careerbrew_setup::leak_check::scan_repo(&repo, false, &scan_terms);
    if !scan.findings.is_empty() {
        return None;
    }
    let status = careerbrew_vault::bulk::status(&store).ok()?;
    let plaintext = status.files - status.sealed;
    let sealed_bad = status.enabled && plaintext > 0;
    let asm = rust18::assessment(args, ctx)?;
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
    let pct = whole(asm.overall * 100.0)?;
    let delta = match last {
        None => "first run".to_owned(),
        Some(last) => format!(
            "{:+.0} points since last checkup",
            whole((asm.overall - last) * 100.0)?
        ),
    };

    let mut rows = vec![
        row("project sources fresh (0 stale)", true, ""),
        row("pull-only clone (personal role: not required)", true, ""),
        row(
            "no cloud-synced data or backups (personal role: not required)",
            true,
            "",
        ),
        arch,
        row(
            "web app built (web/dist)",
            web,
            if web {
                ""
            } else {
                "cd web && npm ci && npm run build"
            },
        ),
        row(
            &format!("plugin files unchanged ({changed} changed)"),
            changed == 0,
            if changed == 0 {
                ""
            } else {
                "careerbrew plugin refresh"
            },
        ),
        row(
            "corporate readiness (personal role: not required)",
            true,
            "",
        ),
        row("privacy scan 0 finding(s)", true, ""),
        row(
            &format!("data encryption ({plaintext} file(s) not sealed by data encryption)"),
            !sealed_bad,
            if sealed_bad {
                "careerbrew data encrypt"
            } else {
                ""
            },
        ),
        if offline {
            row("evidence collect (skipped: --offline)", true, "")
        } else {
            row("evidence collect 0 new, 0 source error(s)", true, "")
        },
        row(&format!("promo coverage {pct:.0}% ({delta})"), true, ""),
    ];
    // `checkup.plugin_steps`, run before any write (see the module notes).
    for step in &steps {
        rows.push(plugin_row(step)?);
    }

    if !offline {
        // `evidence.collect` with no source: the folders `paths.sub` makes,
        // the lock file `store.upsert_jsonl` opens, then its row.
        let work = ctx.root.join("work");
        std::fs::create_dir_all(work.join("feed")).ok()?;
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(work.join(".evidence.jsonl.lock"))
            .ok()?;
        emit_fields(
            &ctx.root,
            "work.collect",
            &[
                ("status", Canon::Str("ok".into())),
                ("new", canon_int(0)),
                ("errors", canon_int(0)),
            ],
        );
    }
    // `coverage_step` saves this run's coverage, then `checkup.run` logs.
    store
        .write_json(
            &state,
            &Canon::Map(vec![
                (Canon::Str("at".into()), Canon::Str(asm.at.clone())),
                (Canon::Str("coverage".into()), Canon::Float(asm.overall)),
            ]),
        )
        .ok()?;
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
    };
    finish_checks(ctx, &checks, &rows, pages, &kept, &root_text)
}
