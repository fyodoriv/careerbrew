//! Local job-search reads and career-ops commands. An install maps npm
//! errors to CLI errors. A run exposes raw script exits, including 64,
//! so Python still runs scripts to avoid a second invocation.
use super::rust16::out;
use super::rust18::{peek_map_yaml, same_repo, zone_file_name};
use super::rust28b::start::which;
use super::Ctx;
use crate::{args::Parsed, Outcome};
use careerbrew_setup::value::{from_canon, to_canon, yaml_read};
use careerbrew_vault::{
    canon::Canon,
    json_yaml::{json_line, json_write},
    transfer::Context,
};
use serde_json::{json, Value};
use std::{
    collections::BTreeSet,
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

pub const STEP: super::Step = super::Step {
    id: "rust-19ops",
    commands: &[
        "jobs.levels",
        "ops.coverage",
        "ops.mode",
        "ops.status",
        "ops.install",
        "ops.run",
    ],
    run,
};

fn run(name: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    // cmd_ops guards the jobs group but logs the actual ops command.
    let machine = peek_map_yaml(&ctx.root.join("machine.yaml"))?;
    if let Some(role) = machine.get("role") {
        if let Some(message) = careerbrew_setup::machine::guard_decision("jobs", role.as_str()?) {
            return ctx.python_error(name, "roleerror", &message);
        }
    }
    let terms = ctx.say_terms()?;
    if name == "jobs.levels" {
        return levels(args, ctx, &terms);
    }
    let result = dispatch(name, args, ctx, &terms)?;
    if result.code == 2 {
        return super::said(result, &terms, super::Said::One);
    }
    // Mode prints the path verbatim. The ops commands use print for JSON.
    if name == "ops.mode" || args.flag("json") {
        return Some(result);
    }
    super::said(result, &terms, super::Said::Lines)
}

fn dispatch(name: &str, args: &Parsed, ctx: &Ctx, terms: &[String]) -> Option<Outcome> {
    if !same_repo() {
        return None;
    }
    let config = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../config");
    let manifest = yaml_read(&fs::read_to_string(config.join("career-ops.yaml")).ok()?).ok()?;
    let features = manifest["features"].as_object()?;
    if name == "ops.coverage" {
        return coverage(args, &config, features);
    }
    let tag = manifest["tag"].as_str()?;
    let pin = manifest["commit"].as_str()?;
    let short = pin.get(..12)?;
    let home = checkout(tag, short)?;
    let installed = home.join("package.json").is_file();
    let data = ctx.root.join("career-ops");
    let marker = home.join(".career-ops-data");
    let points_here =
        || fs::read_to_string(&marker).is_ok_and(|s| s.trim() == data.to_str().unwrap_or_default());
    let missing = "career-ops is not installed; run `careerbrew ops install`";
    let mark = || {
        if !points_here() {
            if marker.symlink_metadata().is_ok() {
                return None;
            }
            use std::io::Write;
            let mut file = fs::OpenOptions::new()
                .create_new(true)
                .write(true)
                .open(&marker)
                .ok()?;
            if writeln!(file, "{}", data.display()).is_err() {
                return Some(false);
            }
        }
        Some(true)
    };
    let status = |scan: bool| {
        let installed = home.join("package.json").is_file();
        let matches = installed && home.join(".git").exists() && git_head(&home)? == pin;
        let (node, ok) = node_version();
        let marked = installed && points_here();
        let code = i32::from(scan && !(matches && ok));
        let text = if args.flag("json") {
            let mut result = json!({
                "tag": tag, "commit": pin, "installed": installed, "head_matches": matches,
                "home": home.to_str()?, "data_root": data.to_str()?, "data_marker": marked,
                "node": node, "node_ok": ok
            });
            if scan {
                result["daily_scan"] = json!({
                    "on": false, "last": null, "ok_days": 0, "failed_days": 0,
                    "lag": {"postings": 0, "median_days": null}
                });
            }
            json_line(&to_canon(&result)).ok()?
        } else {
            let state = if !installed {
                "not installed"
            } else if matches {
                "installed"
            } else {
                "installed, NOT at the pinned commit"
            };
            let notice = if installed && !marked {
                " (the checkout does not point here yet: run careerbrew ops install)"
            } else {
                ""
            };
            let needs = if ok {
                String::new()
            } else {
                format!(" (needs {REQUIREMENT})")
            };
            let next = if installed {
                ""
            } else {
                "next: careerbrew ops install\n"
            };
            let daily = if scan {
                "  daily scan: off (turn on: careerbrew config set jobs_scan_daily true)\n  last 7 days: 0 ok, 0 failed; no dated postings yet\n"
            } else {
                ""
            };
            format!("career-ops {tag} ({short}): {state}\n  code: {}\n  data: {}{notice}\n  node: {}{needs}\n{daily}{next}",home.display(),data.display(),node.as_deref().unwrap_or("missing"))
        };
        Some(out(text, code))
    };
    match name {
        "ops.run" => {
            let script = args.text("script")?;
            let Some(entry) = features.get(&format!("script:{script}")) else {
                return error(&format!("`{script}` is not a career-ops script in config/career-ops.yaml; see `careerbrew ops coverage`"));
            };
            if entry["via"] == "skip" {
                return error(&format!(
                    "careerbrew does not run `{script}`: {}",
                    entry["why"].as_str()?
                ));
            }
            if !installed {
                return error(missing);
            }
            None
        }
        "ops.mode" => {
            let mode = args.text("name")?;
            let hint = format!("run it with the career-ops checkout as the working folder; its .career-ops-data file sends every write to {}", data.display());
            if features
                .get(&format!("lang:{mode}"))
                .is_some_and(|v| v["via"] == "mode")
            {
                if !installed {
                    return error(missing);
                }
                if !mark()? {
                    return error("could not write the career-ops data marker");
                }
                let directory = home.join("modes").join(mode);
                let mut prompts = Vec::new();
                prompt_files(&directory, &mut prompts)?;
                prompts.sort();
                if prompts.is_empty() {
                    return error(&format!(
                        "{} has no prompts; run `careerbrew ops install`",
                        directory.display()
                    ));
                }
                let list = prompts
                    .iter()
                    .map(|p| p.to_str().map(|p| format!("{p}\n")))
                    .collect::<Option<String>>()?;
                return Some(out(format!("{list}{}\n", super::say_text(&hint, terms)), 0));
            }
            if features
                .get(&format!("mode:{mode}"))
                .and_then(|v| v["via"].as_str())
                != Some("mode")
            {
                return bad_mode(mode);
            }
            if !installed {
                return error(missing);
            }
            let modes = home.join("modes");
            let regional = modes.join("regional").join(format!("{mode}.md"));
            let path = if mode == "onboarding" {
                modes.join("_onboarding.md")
            } else if regional.is_file() {
                regional
            } else {
                modes.join(format!("{mode}.md"))
            };
            if !path.is_file() {
                return None;
            }
            if !mark()? {
                return error("could not write the career-ops data marker");
            }
            Some(out(
                format!("{}\n{}", path.display(), super::say_text(&hint, terms)),
                0,
            ))
        }
        "ops.install" => {
            for (tool, package) in [("git", "git"), ("npm", "node")] {
                if which(tool).is_none() {
                    return error(&format!("career-ops needs {tool}. Run `brew install {package}`, then `careerbrew ops install` again"));
                }
            }
            let (node, ok) = node_version();
            if !ok {
                return error(&format!("career-ops needs {REQUIREMENT}; found {}. Install it (brew install node) and run `careerbrew ops install` again",node.as_deref().unwrap_or("None")));
            }
            if !installed {
                return None;
            }
            let head = git_head(&home)?;
            if head == pin {
                if !mark()? {
                    return error("could not write the career-ops data marker");
                }
                // From the first write onward no exit may trigger a replay.
                if let Err(message) = install_dependencies(&home, &data) {
                    return error(&message);
                }
                return status(false).or_else(|| error("could not read the installed status"));
            }
            let found = if head.is_empty() {
                "no commit"
            } else {
                head.get(..head.len().min(12))?
            };
            error(&format!("{} is at {found}, not the pinned {short} ({tag}); remove that folder and run `careerbrew ops install` again",home.display()))
        }
        "ops.status" => {
            // The daily scan history and custom scan policy belong to the scan reader.
            if ctx.root.join("jobs/daily-scan.json").exists()
                || data.join("data/scan-history.tsv").is_file()
                || peek_map_yaml(&ctx.root.join("settings.yaml"))?.contains_key("jobs_scan_daily")
            {
                return None;
            }
            // Python stops on a time zone it does not know.
            zone_file_name(ctx)?;
            let result = status(true)?;
            fs::create_dir_all(ctx.root.join("jobs")).ok()?;
            Some(result)
        }
        _ => None,
    }
}

/// The prompts of a language folder: `rglob("*.md")` without the README and
/// the `_` files. A missing folder has none.
fn prompt_files(folder: &Path, out: &mut Vec<PathBuf>) -> Option<()> {
    let Ok(entries) = fs::read_dir(folder) else {
        return (!folder.exists()).then_some(());
    };
    for entry in entries {
        let entry = entry.ok()?;
        let path = entry.path();
        if entry.file_type().ok()?.is_dir() {
            prompt_files(&path, out)?;
        }
        let name = entry.file_name();
        let name = name.to_str()?;
        if name.ends_with(".md") && name != "README.md" && !name.starts_with('_') && path.is_file()
        {
            out.push(path);
        }
    }
    Some(())
}

fn install_dependencies(home: &Path, data: &Path) -> Result<(), String> {
    use std::os::unix::process::ExitStatusExt;
    let exit = Command::new("npm")
        .args(["install", "--no-audit", "--no-fund", "--loglevel=error"])
        .env("CAREER_OPS_ROOT", data)
        .current_dir(home)
        .status()
        .map_err(|_| "could not run npm install")?;
    if !exit.success() {
        let code = exit.code().unwrap_or_else(|| -exit.signal().unwrap_or(1));
        return Err(format!("npm install failed with exit {code}"));
    }
    let asks = data.join("data/.community-asks");
    let disable = || -> std::io::Result<()> {
        fs::create_dir_all(&asks)?;
        let file = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(asks.join("off"))?;
        file.set_modified(std::time::SystemTime::now())
    };
    disable().map_err(|_| "could not disable community prompts".to_owned())
}

fn error(message: &str) -> Option<Outcome> {
    Some(out(format!("error: {message} (breaks US-126)\n"), 2))
}
fn bad_mode(mode: &str) -> Option<Outcome> {
    error(&format!(
        "`{mode}` is not a career-ops mode careerbrew runs; see `careerbrew ops coverage`"
    ))
}

fn checkout(tag: &str, short: &str) -> Option<PathBuf> {
    let path = |key| {
        env::var_os(key)
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
    };
    let home = if let Some(h) = path("CAREERBREW_CAREER_OPS_DIR") {
        h
    } else {
        let base = path("XDG_DATA_HOME").or_else(|| Some(path("HOME")?.join(".local/share")))?;
        base.join("careerbrew/career-ops")
            .join(format!("{tag}-{short}"))
    };
    let text = home.to_str()?;
    (home.is_absolute()
        && !text.contains("//")
        && !text.contains("/./")
        && !text.ends_with('/')
        && !text.ends_with("/."))
    .then_some(home)
}

fn git_head(home: &Path) -> Option<String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(home)
        .args(["rev-parse", "HEAD"])
        .output()
        .ok()?;
    Some(String::from_utf8(output.stdout).ok()?.trim().to_owned())
}

const REQUIREMENT: &str = "Node 22.13+ on 22.x, or 23.4+";
fn node_version() -> (Option<String>, bool) {
    let parse = || {
        let output = Command::new("node").arg("--version").output().ok()?;
        if !output.status.success() {
            return None;
        }
        let stdout = String::from_utf8(output.stdout).ok()?;
        let version = stdout.trim();
        let mut parts = version.strip_prefix('v').unwrap_or(version).split('.');
        let major = parts.next()?.parse::<u32>().ok()?;
        let minor = parts.next()?.parse::<u32>().ok()?;
        parts.next()?.parse::<u32>().ok()?;
        parts.next().is_none().then_some((major, minor))
    };
    match parse() {
        Some((a, b)) => (
            Some(format!("{a}.{b}")),
            a == 22 && b >= 13 || (a, b) >= (23, 4),
        ),
        None => (None, false),
    }
}

fn coverage(
    args: &Parsed,
    config: &Path,
    mapping: &serde_json::Map<String, Value>,
) -> Option<Outcome> {
    if args.text("checkout").is_some() {
        return None;
    }
    if args.flag("write_lock") {
        return Some(out("error: --write-lock needs --checkout\n".into(), 2));
    }
    let file = fs::read_to_string(config.join("career-ops-features.txt")).ok()?;
    let features: Vec<_> = file
        .lines()
        .filter(|s| !s.starts_with('#'))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    let have: BTreeSet<_> = features.iter().copied().collect();
    let known: BTreeSet<_> = mapping.keys().map(String::as_str).collect();
    let unmapped = have.difference(&known).copied().collect::<Vec<_>>();
    let stale = known.difference(&have).copied().collect::<Vec<_>>();
    let reachable = features
        .iter()
        .filter(|&&key| {
            matches!(
                mapping.get(key).and_then(|v| v["via"].as_str()),
                Some("run" | "mode")
            )
        })
        .count();
    let invalid = known
        .iter()
        .copied()
        .filter(|&key| {
            let entry = &mapping[key];
            match entry["via"].as_str() {
                Some("run" | "mode") => false,
                Some("skip") => !careerbrew_career::truthy(entry.get("why")),
                _ => true,
            }
        })
        .collect::<Vec<_>>();
    let total = features.len();
    let mapped = total - unmapped.len();
    let code = i32::from(!(unmapped.is_empty() && stale.is_empty() && invalid.is_empty()));
    let text = if args.flag("json") {
        json_line(&to_canon(&json!({"total":total,"mapped":mapped,"reachable":reachable,"unmapped":unmapped,"stale":stale,"invalid":invalid}))).ok()?
    } else {
        let mut text = String::new();
        for (key, items) in [
            ("unmapped", &unmapped),
            ("stale", &stale),
            ("invalid", &invalid),
        ] {
            for item in items {
                text.push_str(&format!("  {key:<9} {item}\n"));
            }
        }
        text.push_str(&format!("career-ops coverage: {mapped} of {total} features mapped, {reachable} reachable through careerbrew, {} unmapped\n",unmapped.len()));
        text
    };
    Some(out(text, code))
}

fn levels(args: &Parsed, ctx: &Ctx, terms: &[String]) -> Option<Outcome> {
    if !args.list("company").is_empty() {
        return None;
    }
    let dir = ctx.root.join("jobs");
    fs::create_dir_all(&dir).ok()?;
    let vault = Context::from_env().ok()?;
    let data = vault
        .store()
        .read_json(&dir.join("pay-bands.json"), Canon::Map(vec![]), false)
        .ok()?;
    let mut pairs = match data {
        Canon::Map(items) => items,
        _ => vec![],
    };
    pairs.retain(|(_, v)| matches!(v, Canon::Map(_)));
    let bands = Canon::Map(pairs);
    if args.flag("json") {
        return Some(out(super::say_text(&json_write(&bands).ok()?, terms), 0));
    }
    let value = from_canon(&bands);
    let rows = value.as_object()?;
    let count = rows.len();
    // cmd_jobs_levels calls say once per row, even with a newline inside a field.
    let mut text = String::new();
    let mut say = |row: &str| text.push_str(&super::say_text(row, terms));
    say(&format!(
        "{count} compan{} with levels.fyi pay bands",
        if count == 1 { "y" } else { "ies" }
    ));
    let mut keys = rows.keys().collect::<Vec<_>>();
    keys.sort();
    for key in keys {
        let row = &rows[key];
        say(&format!(
            "{key} ({}, {})",
            row["location"].as_str()?,
            row["family"].as_str()?
        ));
        for item in row["levels"].as_array()? {
            let number = item["median"].as_f64()?;
            if !(0.0..1e15).contains(&number) {
                return None;
            }
            let mut pay = format!("{number:.0}");
            let mut pos = pay.len();
            while pos > 3 {
                pos -= 3;
                pay.insert(pos, ',');
            }
            let level = item.get("level").map_or(Some(""), Value::as_str)?;
            let name = match &item["name"] {
                Value::Null => "",
                v => v.as_str()?,
            };
            let label = format!("  {level} {name}");
            say(&format!(
                "{}: {pay} USD a year (median total pay)",
                label.trim_end()
            ));
        }
    }
    Some(out(text, 0))
}
