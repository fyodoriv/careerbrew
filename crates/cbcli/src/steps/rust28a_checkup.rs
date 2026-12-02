//! Native `careerbrew checkup --offline` (`cli.cmd_checkup`, `checkup.run`,
//! `runs.checkup`, `report.finish`; issue #452).
//!
//! It serves the usual personal-machine run natively: a personal role, no
//! redaction input (so no plugin: no plugin steps and no changed plugin
//! files), no `work/projects.yaml` (no stale source), a clean privacy scan
//! of the checkout with no terms, and a promo coverage `promo.assess` reads
//! as Rust does (`rust18::assessment`). It writes `checkup.json`, the
//! `checkup` event row and the run page as Python does.
//!
//! Every other run returns None, and `rust28a` hands it over to the
//! checkout's Python as before: a run without `--offline` (the network
//! evidence collect), a corporate role, a plugin or profile, a projects
//! file, a privacy finding or an unfinished scan, an unknown ladder or
//! level, long-term goals, a `checkup.json` that is not a map with a number
//! or null `coverage`, a coverage that sits on a rounding tie, a venv
//! Python built for another CPU than this binary, and a clock, zone or data
//! root Python could read another way.
use super::super::rust18;
use super::super::rust28c_ready::{finish_checks, pages_on, CheckRow, Checks};
use super::super::unowned::{
    canon_int, emit_fields, repo_root, reports_folder, review_clock_ok, shown_root, summaries,
};
use super::super::Ctx;
use crate::args::Parsed;
use crate::Outcome;
use careerbrew_setup::serde_json::json;
use careerbrew_setup::value;
use careerbrew_vault::canon::Canon;
use std::path::Path;

const TITLE: &str = "careerbrew checkup";
const AGAIN: &str = "careerbrew checkup --offline";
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

/// Runs `checkup --offline` natively; None hands it over to Python.
pub(super) fn run(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    if !args.flag("offline") || ctx.redact_inputs_present() || !review_clock_ok() {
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
    let web = repo.join("web").join("dist").join("index.html").exists();
    let scan = careerbrew_setup::leak_check::scan_repo(&repo, false, &[]);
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

    let rows = vec![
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
        row("plugin files unchanged (0 changed)", true, ""),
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
        row("evidence collect (skipped: --offline)", true, ""),
        row(&format!("promo coverage {pct:.0}% ({delta})"), true, ""),
    ];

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
        again: AGAIN,
        pass: "pass",
        headline: format!("checkup: {}/{total} passed", total - bad),
        terms: &[],
    };
    finish_checks(ctx, &checks, &rows, pages, &kept, &root_text)
}
