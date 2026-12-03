//! The plain `day start` (`workday/start.run` and `cmd_day_start`), owned by
//! step rust28b (rust-28k): build the plan, fast-forward careerbrew's own
//! checkout, check the shell, the work command and the goal hook, settle
//! sign-in, save the day's start record and print the same JSON or text.
//!
//! It serves the plan home `rust15::plan_with` accepts (a plain-text data
//! folder with only settings, day files and locks; a saved start record
//! whose sign-in did not fail), where careerbrew's checkout is the only one
//! the day reads. It refuses (exit 64), before any write but the folders and
//! locks `plan.build` makes too:
//! - a step whose `uses` names a `checkout:`, or whose file lives in another
//!   checkout (a second checkout needs labels);
//! - a primary agent folder (the work command check then asks agentbrew);
//! - on macOS, a Claude or Codex MCP config (the launchd probes stay Python);
//! - a `~/.config/agentbrew/Agentfile.yaml` this reader cannot parse;
//! - a `SHELL` or `CAREERBREW_GOAL_ACTIVE` that is not UTF-8, a `SHELL`
//!   ending in `..`, a bash version that is not ASCII digits;
//! - a redaction input (`say` runs `privacy.redact`).
use super::start::{any_primary_agent, refresh_one, shown, toplevel, NOT_TOUCHED};
use crate::args::Parsed;
use crate::steps::rust14::{event_version_ok, get, inputs_ok};
use crate::steps::rust15::{plan_locks, plan_with, step_source, Opts};
use crate::steps::Ctx;
use crate::Outcome;
use careerbrew_vault::canon::Canon;
use serde_json::Value;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// One JSON value in Python's insertion order.
#[derive(Clone)]
enum J {
    S(String),
    B(bool),
    I(i64),
    L(Vec<J>),
    M(Vec<(&'static str, J)>),
}

fn s(text: impl Into<String>) -> J {
    J::S(text.into())
}

fn names(items: &[String]) -> J {
    J::L(items.iter().map(|n| s(n.clone())).collect())
}

/// `json.dumps(value)`: `", "` and `": "` separators, ASCII escapes.
fn dump(value: &J, out: &mut String) {
    match value {
        J::S(text) => crate::render::py_string(text, out),
        J::B(b) => out.push_str(if *b { "true" } else { "false" }),
        J::I(n) => out.push_str(&n.to_string()),
        J::L(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                dump(item, out);
            }
            out.push(']');
        }
        J::M(pairs) => {
            out.push('{');
            for (i, (key, item)) in pairs.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                crate::render::py_string(key, out);
                out.push_str(": ");
                dump(item, out);
            }
            out.push('}');
        }
    }
}

fn to_value(value: &J) -> Value {
    match value {
        J::S(text) => Value::String(text.clone()),
        J::B(b) => Value::Bool(*b),
        J::I(n) => Value::from(*n),
        J::L(items) => Value::Array(items.iter().map(to_value).collect()),
        J::M(pairs) => {
            let mut map = serde_json::Map::new();
            for (key, item) in pairs {
                map.insert((*key).to_owned(), to_value(item));
            }
            Value::Object(map)
        }
    }
}

/// Characters Python's `str.isspace()` (and `\s`) accepts.
fn py_space(c: char) -> bool {
    c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c)
}

/// `start._run`: (exit code, stripped stdout or else stderr); 127 and ""
/// when the command cannot start or runs past ten seconds.
fn run(argv: &[&str]) -> (i32, String) {
    use std::os::unix::process::ExitStatusExt;
    let Ok(mut child) = Command::new(argv[0])
        .args(&argv[1..])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    else {
        return (127, String::new());
    };
    let reader = |pipe: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            if let Some(mut pipe) = pipe {
                let _ = pipe.read_to_end(&mut bytes);
            }
            bytes
        })
    };
    let out = reader(
        child
            .stdout
            .take()
            .map(|p| Box::new(p) as Box<dyn Read + Send>),
    );
    let err = reader(
        child
            .stderr
            .take()
            .map(|p| Box::new(p) as Box<dyn Read + Send>),
    );
    let deadline = Instant::now() + Duration::from_secs(10);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(5));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };
    let out = out.join().unwrap_or_default();
    let err = err.join().unwrap_or_default();
    let Some(status) = status else {
        return (127, String::new());
    };
    let code = status
        .code()
        .unwrap_or_else(|| -status.signal().unwrap_or(0));
    let chosen = if out.is_empty() { err } else { out };
    let text = String::from_utf8_lossy(&chosen);
    (code, text.trim_matches(py_space).to_owned())
}

/// `Path(text).name`, or None where pathlib and Rust differ (`..`).
fn py_name(text: &str) -> Option<String> {
    if text == ".." || text.ends_with("/..") || text.ends_with("/../") {
        return None;
    }
    Some(
        Path::new(text)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_owned(),
    )
}

fn env_text(key: &str) -> Option<String> {
    match std::env::var(key) {
        Ok(value) => Some(value),
        Err(std::env::VarError::NotPresent) => Some(String::new()),
        Err(_) => None,
    }
}

/// `start.preflight`'s fixed rows: shell, sed, bash, python3, push guard.
fn shell_rows(shell_env: &str) -> Option<Vec<J>> {
    let name = py_name(shell_env)?;
    let shell = if name.is_empty() {
        "unknown".to_owned()
    } else {
        name
    };
    let zsh = shell == "zsh";
    let mut out = vec![J::M(vec![
        ("check", s("shell")),
        ("value", s(shell)),
        ("ok", J::B(true)),
        ("status", s(if zsh { "warn" } else { "ok" })),
        (
            "safe",
            s(if zsh {
                "zsh does not split $F into words: loop over an array, or `${=F}`, or run the line with bash -c"
            } else {
                "quote every \"$var\"; loop over arrays, not split strings"
            }),
        ),
    ])];
    let (rc, text) = run(&["sed", "--version"]);
    let gnu = rc == 0 && text.contains("GNU");
    let (sed_rc, sed_path) = if gnu {
        (0, "sed".to_owned())
    } else {
        run(&["sh", "-c", "command -v sed"])
    };
    let bsd = sed_rc == 0
        && !sed_path.is_empty()
        && rc != 0
        && text.to_lowercase().contains("illegal option");
    let known = gnu || bsd;
    out.push(J::M(vec![
        ("check", s("sed")),
        ("value", s(if gnu { "GNU" } else if bsd { "BSD" } else { "unknown" })),
        ("ok", J::B(known)),
        ("status", s(if known { "warn" } else { "fail" })),
        (
            "safe",
            s(if gnu {
                "GNU sed is first on PATH, so `sed -i ''` fails: edit files with the Edit tool or Python, or `perl -pi -e`"
            } else if bsd {
                "BSD sed needs `sed -i ''`, which GNU sed refuses: edit files with the Edit tool or Python, or `perl -pi -e`"
            } else {
                "check that sed is installed and its version probe works before using it"
            }),
        ),
    ]));
    let (rc, text) = run(&["bash", "-c", "echo ${BASH_VERSINFO[0]}"]);
    if !text.is_ascii() {
        return None; // `str.isdigit` and `int` read other digits
    }
    let major: u64 = if rc == 0 && !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit()) {
        text.parse().ok()?
    } else {
        0
    };
    out.push(J::M(vec![
        ("check", s("bash")),
        (
            "value",
            s(if major > 0 {
                major.to_string()
            } else {
                "missing".to_owned()
            }),
        ),
        ("ok", J::B(major >= 4)),
        (
            "safe",
            s(if major >= 4 {
                "bash 4 or later: `declare -A` and `mapfile` work"
            } else {
                "bash 3 has no `declare -A` or `mapfile`: use a plain list, or Python"
            }),
        ),
    ]));
    let (rc, text) = run(&["sh", "-c", "command -v python3"]);
    let found = rc == 0 && !text.is_empty();
    out.push(J::M(vec![
        ("check", s("python3")),
        ("value", s(if found { shown(&text) } else { "missing".to_owned() })),
        ("ok", J::B(found)),
        ("status", s(if found { "warn" } else { "fail" })),
        (
            "safe",
            s(if found {
                "bare python3 lacks a project's packages: run tests with `uv run python -m unittest` (or pytest), or the project's `.venv/bin/python`"
            } else {
                "python3 is missing: restore it on PATH or use the project's verified interpreter"
            }),
        ),
    ]));
    out.push(J::M(vec![
        ("check", s("push guard")),
        ("value", s("on")),
        ("ok", J::B(true)),
        ("status", s("warn")),
        (
            "safe",
            s("a `$VAR` in a gh or git write is blocked: write the literal value in the command"),
        ),
    ]));
    Some(out)
}

/// `mcp_check.check()` gives no row: not macOS, or neither the Claude nor
/// the Codex config exists. None refuses (a config the launchd probes read).
fn mcp_none(home: &Path) -> Option<()> {
    if !cfg!(target_os = "macos") {
        return Some(());
    }
    for (key, default) in [
        ("CAREERBREW_CLAUDE_CONFIG", home.join(".claude.json")),
        ("CAREERBREW_CODEX_CONFIG", home.join(".codex/config.toml")),
    ] {
        let value = env_text(key)?;
        let path = if value.is_empty() {
            default
        } else if value.starts_with('~') {
            return None;
        } else {
            PathBuf::from(value)
        };
        if path.exists() || path.is_symlink() {
            return None;
        }
    }
    Some(())
}

/// `re.sub(r"(?ms)^\s*(```|~~~).*?^\s*\1[^\n]*$", "", text)`: each fenced
/// block, from its opening line to its first closing line, leaves the text.
/// Only the `~/` paths outside the blocks matter, so the blank lines the
/// pattern also takes are kept.
fn strip_fences(text: &str) -> String {
    let lines: Vec<&str> = text.split('\n').collect();
    let marker = |line: &str| {
        let rest = line.trim_start_matches(py_space);
        if rest.starts_with("```") {
            Some("```")
        } else if rest.starts_with("~~~") {
            Some("~~~")
        } else {
            None
        }
    };
    let mut keep = vec![true; lines.len()];
    let mut i = 0;
    while i < lines.len() {
        if let Some(open) = marker(lines[i]) {
            if let Some(close) = (i + 1..lines.len()).find(|&j| marker(lines[j]) == Some(open)) {
                for k in keep.iter_mut().take(close + 1).skip(i) {
                    *k = false;
                }
                i = close + 1;
                continue;
            }
        }
        i += 1;
    }
    lines
        .iter()
        .zip(&keep)
        .map(|(line, kept)| if *kept { *line } else { "" })
        .collect::<Vec<_>>()
        .join("\n")
}

/// `re.findall(r"~/[^\s`\"'<>),;]+", text)`.
fn home_paths(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let stop = |c: char| py_space(c) || "`\"'<>),;".contains(c);
    let mut out = Vec::new();
    let mut i = 0;
    while i + 1 < chars.len() {
        if chars[i] == '~' && chars[i + 1] == '/' {
            let mut end = i + 2;
            while end < chars.len() && !stop(chars[end]) {
                end += 1;
            }
            if end > i + 2 {
                out.push(chars[i..end].iter().collect());
                i = end;
                continue;
            }
        }
        i += 1;
    }
    out
}

/// `Path(p.rstrip(".:")).expanduser().exists()` for a `~/` path.
fn home_path_exists(raw: &str, home: &Path) -> bool {
    let stripped = raw.trim_end_matches(['.', ':']);
    let expanded = format!("{}{}", home.display(), &stripped[1..]);
    let path: PathBuf = Path::new(&expanded).components().collect();
    path.exists()
}

/// `Path(text).expanduser()` for a step file; None refuses `~user`.
fn expand(text: &str, home: &Path) -> Option<PathBuf> {
    if text == "~" || text.starts_with("~/") {
        Some(PathBuf::from(format!("{}{}", home.display(), &text[1..])))
    } else if text.starts_with('~') {
        None
    } else {
        Some(PathBuf::from(text))
    }
}

/// One Agentfile's legacy `workSteps` lost from the plan (`workflow_check`).
fn lost_steps(path: &Path, planned: &[String], lost: &mut usize) {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return,
        Err(_) => {
            *lost += 1;
            return;
        }
    };
    let Ok(text) = String::from_utf8(bytes) else {
        *lost += 1;
        return;
    };
    let Ok(data) = careerbrew_vault::json_yaml::yaml_read(&text) else {
        *lost += 1;
        return;
    };
    let items = match (&data, get(&data, "workSteps")) {
        (Canon::Map(_), None) => return,
        (Canon::Map(_), Some(Canon::List(items))) => items,
        (Canon::Map(_), Some(_)) => {
            *lost += 1;
            return;
        }
        _ => return,
    };
    for entry in items {
        let name = match entry {
            Canon::Map(_) => get(entry, "step"),
            other => Some(other),
        };
        match name {
            Some(Canon::Str(name)) => {
                let wanted = format!("/{}", name.trim_start_matches('/'));
                if !planned.contains(&wanted) {
                    *lost += 1;
                }
            }
            _ => *lost += 1,
        }
    }
}

/// `workflow_check.check(declared)` with no primary agent folder (so no
/// agentbrew report) and no plugin. None refuses.
fn workflow_rows(repo: &Path, home: &Path, steps: &[Value]) -> Option<Vec<J>> {
    use careerbrew_setup::workflow::Kind;
    let inventory = careerbrew_setup::workflow::repository(repo).ok()?;
    let selected: Vec<&PathBuf> = inventory
        .entries
        .iter()
        .filter(|e| {
            e.kind == Kind::Command
                && e.path.file_name().and_then(|n| n.to_str()) == Some("work.md")
        })
        .map(|e| &e.path)
        .collect();
    let mut unreadable = !inventory.problems.is_empty() || selected.len() != 1;
    let mut want = Vec::new();
    if !unreadable {
        match careerbrew_setup::workflow::read(selected[0], repo, None) {
            Ok(bytes) => want = bytes,
            Err(_) => unreadable = true,
        }
    }
    let ready = !unreadable;
    let text = String::from_utf8_lossy(&want);
    let mut missing: std::collections::BTreeSet<String> = Default::default();
    for p in home_paths(&strip_fences(&text)) {
        if !home_path_exists(&p, home) {
            missing.insert(p);
        }
    }
    let planned: Vec<String> = steps
        .iter()
        .filter_map(|s| s.get("step").and_then(Value::as_str).map(str::to_owned))
        .collect();
    let mut lost = 0;
    for agentfile in [
        repo.join("Agentfile.yaml"),
        home.join(".config/agentbrew/Agentfile.yaml"),
    ] {
        lost_steps(&agentfile, &planned, &mut lost);
    }
    let mut unresolved = 0;
    for step in steps {
        match step.get("path").and_then(Value::as_str) {
            Some(path) if !path.is_empty() => {
                if !expand(path, home)?.is_file() {
                    unresolved += 1;
                }
            }
            _ => unresolved += 1,
        }
    }
    Some(vec![
        J::M(vec![
            ("check", s("installed-command")),
            ("ok", J::B(ready)),
            (
                "value",
                s(if ready {
                    "ready"
                } else {
                    "missing, stale or readiness unavailable"
                }),
            ),
            ("safe", s("preserve and adopt edited /work copies into the source, then run agentbrew sync; never remove an unknown owner edit")),
        ]),
        J::M(vec![
            ("check", s("command-paths")),
            ("ok", J::B(missing.is_empty())),
            ("value", s(format!("{} missing path(s)", missing.len()))),
            ("safe", s("repair the missing ~/ paths in the installed /work source, then agentbrew sync")),
        ]),
        J::M(vec![
            ("check", s("plan-steps")),
            ("ok", J::B(lost == 0)),
            ("value", s(format!("{lost} missing legacy step(s)"))),
            ("safe", s("move Agentfile workSteps into the plugin manifest work_steps, then careerbrew plugin refresh")),
        ]),
        J::M(vec![
            ("check", s("step-files")),
            ("ok", J::B(unresolved == 0)),
            ("value", s(format!("{unresolved} unresolved step(s)"))),
            ("safe", s("repair each source_error in careerbrew day run --json; restore its declared file in its owning source")),
        ]),
    ])
}

/// `cron_check.check(env)` with no saved loop (the plan home has none).
fn cron_row(goal: &str) -> J {
    let active = goal.to_lowercase();
    let known = matches!(active.as_str(), "0" | "1" | "true" | "false");
    let on = matches!(active.as_str(), "1" | "true");
    let state = if on {
        "active"
    } else if known {
        "inactive"
    } else {
        "unknown"
    };
    J::M(vec![
        ("check", s("goal and cron")),
        ("ok", J::B(true)),
        ("value", s(format!("goal hook {state}; 0 active session cron(s)"))),
        ("safe", s("session cron jobs fire only while idle: run careerbrew day loop catch-up at each turn start; the host supplies CAREERBREW_GOAL_ACTIVE=1 only while its goal hook is active")),
    ])
}

/// `start.needs_attention` over a row this module built: (label, row text).
fn attention(row: &J) -> Option<(&'static str, String)> {
    let J::M(pairs) = row else {
        return None;
    };
    let field = |key: &str| pairs.iter().find(|(k, _)| *k == key).map(|(_, v)| v);
    let text = |key: &str| match field(key) {
        Some(J::S(t)) => t.clone(),
        _ => String::new(),
    };
    let warn = text("status") == "warn";
    let ok = matches!(field("ok"), Some(J::B(true)));
    if !warn && ok {
        return None;
    }
    Some((
        if warn { "warn" } else { "trap" },
        format!("{} {}: {}", text("check"), text("value"), text("safe")),
    ))
}

/// The plain `day start`, with or without `--json`.
pub fn day_start(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    if !inputs_ok(ctx) || !event_version_ok() {
        return None;
    }
    let json = args.flag("json");
    let root = ctx.root.as_path();
    let plan = plan_with(
        ctx,
        Opts {
            started: true,
            ..Opts::default()
        },
    )?;
    let repo = crate::steps::unowned::repo_root()?;
    let home = PathBuf::from(std::env::var("HOME").ok()?);
    if !home.is_absolute() {
        return None;
    }

    // Every refusal before the first write.
    let mut sources = Vec::new();
    let mut need_signin = Vec::new();
    for step in &plan.steps {
        let name = step.get("step").and_then(Value::as_str)?.to_owned();
        let from = step.get("from").and_then(Value::as_str)?;
        if !matches!(from, "careerbrew" | "settings") {
            return None;
        }
        let uses: Vec<&str> = match step.get("uses") {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::Array(items)) => items.iter().map(Value::as_str).collect::<Option<_>>()?,
            Some(_) => return None,
        };
        if uses.iter().any(|u| u.starts_with("checkout:")) {
            return None;
        }
        if uses.iter().any(|u| u.starts_with("browser:")) {
            need_signin.push(name.clone());
        }
        if let Some(path) = step.get("path").and_then(Value::as_str) {
            if !path.is_empty() {
                expand(path, &home)?;
            }
        }
        sources.push((name, step_source(root, step)?));
    }
    if any_primary_agent(&home)? {
        return None;
    }
    mcp_none(&home)?;
    let agentfile = home.join(".config/agentbrew/Agentfile.yaml");
    if agentfile.exists() {
        let text = std::fs::read_to_string(&agentfile).ok()?;
        careerbrew_vault::json_yaml::yaml_read(&text).ok()?;
    }
    careerbrew_setup::workflow::repository(&repo).ok()?;
    let shell_env = env_text("SHELL")?;
    py_name(&shell_env)?;
    let goal = env_text("CAREERBREW_GOAL_ACTIVE")?;

    // `start.checkouts(declared)`: careerbrew's own checkout, then each
    // step's source; only careerbrew's own is served.
    let self_top = toplevel(&repo);
    let mut found: Vec<(String, Vec<String>)> = Vec::new();
    let mut add = |top: Option<String>, why: String| {
        let Some(top) = top else { return };
        match found.iter_mut().find(|(t, _)| *t == top) {
            Some((_, reasons)) => {
                if !reasons.contains(&why) {
                    reasons.push(why);
                }
            }
            None => found.push((top, vec![why])),
        }
    };
    add(self_top.clone(), "careerbrew".to_owned());
    for (name, source) in &sources {
        add(source.clone(), format!("step:{name}"));
    }
    if found.iter().any(|(top, _)| Some(top) != self_top.as_ref()) {
        return None; // a second checkout needs labels
    }

    // Writes start here: `pm_promises.reconcile` and `plan.build` take the
    // sent-day lock and the feed lock.
    plan_locks(root, &plan)?;
    let mut refresh = Vec::new();
    for (top, why) in &found {
        refresh.push((refresh_one(top), why.clone()));
    }
    let mut checks = shell_rows(&shell_env)?;
    checks.extend(workflow_rows(&repo, &home, &plan.steps)?);
    checks.push(cron_row(&goal));
    let (status, why) = if need_signin.is_empty() {
        ("none needed", "")
    } else {
        (
            "no probe",
            "set work_signin_probe to check sign-in before stage 1",
        )
    };
    let refresh_rows: Vec<J> = refresh
        .iter()
        .map(|(r, why)| {
            J::M(vec![
                ("path", s(r.path.clone())),
                ("status", s(r.status)),
                ("before", s(r.before.clone())),
                ("after", s(r.after.clone())),
                ("behind", J::I(r.behind)),
                ("for", names(why)),
                ("duplicate_of", s("")),
            ])
        })
        .collect();
    let trap_lines: Vec<(&'static str, String)> = checks.iter().filter_map(attention).collect();
    let mut record = vec![
        ("at", s(careerbrew_workday::stamp())),
        ("refresh", J::L(refresh_rows)),
        ("preflight", J::L(checks)),
        (
            "signin",
            J::M(vec![
                ("status", s(status)),
                ("steps", names(&need_signin)),
                ("why", s(why)),
            ]),
        ),
        (
            "handoff",
            J::M(vec![("from", s("")), ("items", J::L(Vec::new()))]),
        ),
    ];
    let day = careerbrew_workday::today();
    careerbrew_workday::status::save_start(root, &to_value(&J::M(record.clone())), day).ok()?;
    if status == "none needed" {
        careerbrew_workday::questions::close(root, "signin", "no step needs sign-in", day, None)
            .ok()?;
    }
    record.push(("questions", J::L(Vec::new())));
    let moved = refresh
        .iter()
        .filter(|(r, _)| r.status == "fast-forwarded")
        .count();
    let left = refresh
        .iter()
        .filter(|(r, _)| NOT_TOUCHED.contains(&r.status))
        .count();
    careerbrew_workday::emit(
        root,
        "workday.start",
        serde_json::json!({
            "checkouts": refresh.len(),
            "fast_forwarded": moved,
            "not_touched": left,
            "traps": trap_lines.len(),
            "signin": status.replace(' ', "-"),
        }),
    )
    .ok()?;

    let mut stdout = String::new();
    if json {
        dump(&J::M(record), &mut stdout);
        stdout.push('\n');
    } else {
        for (r, _) in &refresh {
            let note = if r.status == "fast-forwarded" {
                format!(
                    "fast-forwarded {} commit(s) {} -> {}",
                    r.behind, r.before, r.after
                )
            } else if NOT_TOUCHED.contains(&r.status) {
                format!("not touched: {}", r.status)
            } else {
                format!("{} at {}", r.status, r.before)
            };
            stdout.push_str(&format!("  {}  {note}\n", r.path));
        }
        for (label, text) in &trap_lines {
            stdout.push_str(&format!("  {label}  {text}\n"));
        }
        let traps =
            careerbrew_setup::resolved(&repo).join("skills/careerbrew-work-day/shell-traps.md");
        stdout.push_str(&format!(
            "  every step reads the shell traps first: {}\n",
            shown(&traps.display().to_string())
        ));
        if status == "no probe" {
            stdout.push_str(&format!(
                "  sign-in: no probe set for {} (careerbrew config set work_signin_probe '<command>')\n",
                need_signin.join(", ")
            ));
        }
        stdout.push_str(&format!(
            "work day start: {} checkout(s), {moved} fast-forwarded, {left} not touched; {} shell trap(s); sign-in {status}; 0 question(s)\n",
            refresh.len(),
            trap_lines.len()
        ));
    }
    Some(Outcome {
        stdout,
        stderr: String::new(),
        code: 0,
        emit_event: true,
    })
}
