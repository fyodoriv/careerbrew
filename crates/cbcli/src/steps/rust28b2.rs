//! Native CLI handlers owned by `rust-28b2` (see `steps/mod.rs`): the five
//! commands rust-28b wave 1 left on Python because they read git or machine
//! state. Each handler serves only the cases its parity tests pin with a
//! fake `git` on `PATH` (`crates/cbcli/tests/common/mod.rs`, `fake_tools`)
//! or with a settings error Python raises before any git, plugin or write.
//! Every other case refuses (exit 64) and Python runs it.
use super::rust14::{cli_error, event_version_ok, get, inputs_ok, read_yaml};
use super::Ctx;
use crate::args::Parsed;
use crate::Outcome;
use careerbrew_vault::canon::Canon;
use std::path::Path;
use std::process::Command;

/// The route keys this module serves. Each one must be routed `native` in
/// `config/native-routes.txt` and have a parity case in
/// `crates/cbcli/tests/step_rust28b2.rs`.
pub const COMMANDS: &[&str] = &[
    "learn.replay.measure",
    "peer.status",
    "day.run",
    "indie.run",
    "work.collect",
];

/// Runs one of `COMMANDS`; None refuses (exit 64) and Python runs it.
pub fn run(name: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    // Every command prints through `privacy.redact` (or may), and the domain
    // event rows must carry Python's version.
    if !inputs_ok(ctx) || !event_version_ok() {
        return None;
    }
    match name {
        "learn.replay.measure" => replay_measure(args, ctx),
        "peer.status" => peer_status(args, ctx),
        "day.run" => day_run(ctx),
        "indie.run" => indie_run(ctx),
        "work.collect" => work_collect(ctx),
        _ => None,
    }
}

fn absent(path: &Path) -> bool {
    matches!(
        std::fs::symlink_metadata(path),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound
    )
}

fn done(stdout: String, code: i32) -> Option<Outcome> {
    Some(Outcome {
        stdout,
        stderr: String::new(),
        code,
        emit_event: true,
    })
}

fn int(n: usize) -> Canon {
    Canon::Int(n.into())
}

/// Text that Python's `str.splitlines` and `str.strip` read the same way as
/// a split on `\n` and an ASCII trim: printable ASCII and tabs only.
fn plain_lines(text: &str) -> Option<Vec<&str>> {
    if !text
        .chars()
        .all(|c| c == '\n' || c == '\t' || (' '..='~').contains(&c))
    {
        return None;
    }
    let body = text.strip_suffix('\n').unwrap_or(text);
    Some(if body.is_empty() {
        Vec::new()
    } else {
        body.split('\n').collect()
    })
}

/// `git <args>` from `PATH`, as `subprocess.run(["git", ...])`: stdout on
/// exit 0, None on any failure (Python's callers then differ by caller).
fn git(args: &[&str], strip_git_env: bool) -> Option<Result<String, ()>> {
    let mut cmd = Command::new("git");
    cmd.args(args);
    if strip_git_env {
        for (key, _) in std::env::vars_os() {
            if key.to_string_lossy().starts_with("GIT_") {
                cmd.env_remove(key);
            }
        }
    }
    let out = cmd.output().ok()?;
    let text = String::from_utf8(out.stdout).ok()?;
    Some(if out.status.success() {
        Ok(text)
    } else {
        Err(())
    })
}

/// `learn replay measure`: served when `git log` lists no squash-merged PR
/// subject, so no `git show`, clone or test run follows.
fn replay_measure(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let repo = args.text("repo")?;
    if repo.starts_with('~') {
        return None;
    }
    let resolved = std::fs::canonicalize(repo).ok()?;
    let resolved = resolved.to_str()?;
    let log = git(
        &[
            "-C",
            resolved,
            "log",
            "--first-parent",
            "--format=%H%x09%s",
            "HEAD",
        ],
        false,
    )?
    .ok()?;
    // Any subject that could end in `(#N)` is a candidate: Python runs it.
    if plain_lines(&log)?.iter().any(|line| line.contains("(#")) {
        return None;
    }
    let _ = careerbrew_feed::emit(
        &ctx.root,
        "learn.replay",
        vec![
            ("action", Canon::Str("measure".into())),
            ("prs", int(0)),
            ("share", int(0)),
        ],
    );
    let stdout = if args.flag("json") {
        "{\n  \"prs\": 0,\n  \"runnable\": 0,\n  \"share\": null,\n  \"rows\": []\n}\n".to_owned()
    } else {
        "replay coverage: 0/0 small PRs make a runnable task (None)\n".to_owned()
    };
    done(stdout, 0)
}

struct Side {
    name: &'static str,
    skill: &'static str,
    sources: &'static [&'static str],
    persona: &'static str,
    metrics: &'static [&'static str],
}

/// `peers.SIDES`, in its order.
const SIDES: [Side; 2] = [
    Side {
        name: "indie",
        skill: "skills/careerbrew-indie",
        sources: &["commands/indie.md", "skills/careerbrew-indie", "src/careerbrew/indie.py"],
        persona: "the founder: bold, picks the bet that pays back, cuts what does not, counts outcomes per agent-hour",
        metrics: &["hours_per_outcome", "asks_per_outcome", "outcomes_per_week"],
    },
    Side {
        name: "work",
        skill: "skills/careerbrew-work-day",
        sources: &["commands/work.md", "skills/careerbrew-work-day", "src/careerbrew/workday"],
        persona: "the operator: careful, proves each step, keeps every promise, counts failed and blocked steps",
        metrics: &["step_fail_rate", "step_blocked_rate", "step_minutes"],
    },
];

fn side(name: &str) -> Option<&'static Side> {
    SIDES.iter().find(|s| s.name == name)
}

fn peer_of(name: &str) -> &'static Side {
    if name == "indie" {
        &SIDES[1]
    } else {
        &SIDES[0]
    }
}

/// `peers.read_lessons`: (own lesson ids, verdicts by id, marker).
type Lessons = (Vec<String>, Vec<(String, String)>, String);

fn read_lessons(root: &Path, s: &Side) -> Option<Lessons> {
    let path = root.join(s.skill).join("LESSONS.md");
    let text = match std::fs::read(&path) {
        Ok(bytes) => String::from_utf8(bytes).ok()?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(_) => return None,
    };
    let mut own: Vec<String> = Vec::new();
    let mut verdicts: Vec<(String, String)> = Vec::new();
    let mut mark = String::new();
    for raw in plain_lines(&text)? {
        let line = raw.trim_matches(|c: char| c == ' ' || c == '\t');
        if let Some(rest) = line.strip_prefix("Peer source reviewed at: ") {
            let hex = rest.trim_end_matches([' ', '\t']);
            if (7..=40).contains(&hex.len())
                && hex
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            {
                mark = hex.to_owned();
            }
        }
        let Some(rest) = line.strip_prefix("- [L-") else {
            continue;
        };
        let Some((id_tail, after)) = rest.split_once(']') else {
            continue;
        };
        let Some((owner, num)) = id_tail.split_once('-') else {
            continue;
        };
        if !(owner == "indie" || owner == "work")
            || num.is_empty()
            || !num.bytes().all(|b| b.is_ascii_digit())
        {
            continue;
        }
        let id = format!("L-{id_tail}");
        let text = after.trim_start_matches([' ', '\t']);
        if owner == s.name {
            if !own.contains(&id) {
                own.push(id);
            }
        } else {
            let word = text
                .split(':')
                .next()
                .unwrap_or("")
                .trim_matches([' ', '\t'])
                .to_ascii_lowercase();
            if ["adopted", "declined", "trial"].contains(&word.as_str()) {
                match verdicts.iter_mut().find(|(k, _)| *k == id) {
                    Some(entry) => entry.1 = word,
                    None => verdicts.push((id, word)),
                }
            }
        }
    }
    Some((own, verdicts, mark))
}

/// `indie.git_out`: stripped stdout on exit 0, else "". A tool that cannot
/// start refuses (Python also reads it as "", but a fake never fails so).
fn git_out(root: &str, args: &[&str]) -> Option<String> {
    let mut all = vec!["-C", root];
    all.extend_from_slice(args);
    Some(match git(&all, true)? {
        Ok(text) => text.trim().to_owned(),
        Err(()) => String::new(),
    })
}

fn json_list(items: &[String]) -> String {
    let mut out = String::from("[");
    for (i, item) in items.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        crate::render::py_string(item, &mut out);
    }
    out.push(']');
    out
}

fn null_metrics(s: &Side) -> String {
    let parts: Vec<String> = s.metrics.iter().map(|m| format!("\"{m}\": null")).collect();
    format!("{{{}}}", parts.join(", "))
}

/// `peer status`: served when `CAREERBREW_PEER_ROOT` names the lessons, each
/// asked side's marker names a commit (so no clock window applies), and no
/// trial, work-day history or indie record exists (every metric is null).
fn peer_status(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let root = std::env::var("CAREERBREW_PEER_ROOT").ok()?;
    if !root.starts_with('/') {
        return None;
    }
    for rel in ["peer/experiments.jsonl", "day/work-history.json", "indie"] {
        if !absent(&ctx.root.join(rel)) {
            return None;
        }
    }
    let asked: Vec<&Side> = match args.text("side") {
        Some(name) => vec![side(name)?],
        None => SIDES.iter().collect(),
    };
    let mut rows: Vec<String> = Vec::new();
    let mut text = String::new();
    let mut events: Vec<(usize, usize)> = Vec::new();
    for s in asked {
        let peer = peer_of(s.name);
        let (_, verdicts, mark) = read_lessons(Path::new(&root), s)?;
        let (theirs, _, _) = read_lessons(Path::new(&root), peer)?;
        if mark.is_empty() {
            return None;
        }
        let probe = format!("{mark}^{{commit}}");
        for _ in 0..2 {
            // `status` and `_peer_commits` each ask once.
            if git_out(&root, &["rev-parse", "--verify", "--quiet", &probe])?.is_empty() {
                return None;
            }
        }
        let unreviewed: Vec<String> = theirs
            .into_iter()
            .filter(|k| !verdicts.iter().any(|(v, _)| v == k))
            .collect();
        let span = format!("{mark}..HEAD");
        let mut log_args = vec!["log", "--format=%h", span.as_str(), "--"];
        log_args.extend_from_slice(peer.sources);
        let commits: Vec<String> = git_out(&root, &log_args)?
            .split_ascii_whitespace()
            .map(str::to_owned)
            .collect();
        let mut todo: Vec<String> = Vec::new();
        if let Some(first) = unreviewed.first() {
            todo.push(format!(
                "read {first} in {}/LESSONS.md; trial it (careerbrew peer experiment --side {} --start '<change>' --metric <metric> --lesson {first}) or write a declined line with the reason",
                peer.skill, s.name
            ));
        }
        if !commits.is_empty() {
            todo.push(format!(
                "read the {} peer commit(s) (git log {span} -- {}), then move the marker line in {}/LESSONS.md",
                commits.len(),
                peer.sources.join(" "),
                s.skill
            ));
        }
        let count = |word: &str| verdicts.iter().filter(|(_, v)| v == word).count();
        let mut trials: Vec<String> = verdicts
            .iter()
            .filter(|(_, v)| v == "trial")
            .map(|(k, _)| k.clone())
            .collect();
        trials.sort();
        let mut row = String::from("{\"side\": ");
        crate::render::py_string(s.name, &mut row);
        row.push_str(", \"persona\": ");
        crate::render::py_string(s.persona, &mut row);
        row.push_str(", \"peer\": ");
        crate::render::py_string(peer.name, &mut row);
        row.push_str(", \"peer_persona\": ");
        crate::render::py_string(peer.persona, &mut row);
        row.push_str(&format!(
            ", \"unreviewed_lessons\": {}, \"trials\": {}, \"adopted\": {}, \"declined\": {}, \"peer_commits\": {}, \"reviewed_at\": ",
            json_list(&unreviewed),
            json_list(&trials),
            count("adopted"),
            count("declined"),
            json_list(&commits)
        ));
        crate::render::py_string(&mark, &mut row);
        row.push_str(&format!(
            ", \"open_trial\": null, \"metrics\": {}, \"peer_metrics\": {}, \"next\": {}}}",
            null_metrics(s),
            null_metrics(peer),
            json_list(&todo)
        ));
        rows.push(row);
        text.push_str(&format!("{} ({})\n", s.name, s.persona));
        text.push_str(&format!(
            "  from {}: {} lesson(s) to review, {} source commit(s) since the last review; {} adopted, {} declined; trial: none\n",
            peer.name,
            unreviewed.len(),
            commits.len(),
            count("adopted"),
            count("declined")
        ));
        for line in &todo {
            text.push_str(&format!("  next: {line}\n"));
        }
        events.push((unreviewed.len(), commits.len()));
    }
    for (unreviewed, commits) in events {
        let _ = careerbrew_feed::emit(
            &ctx.root,
            "peer.status",
            vec![
                ("unreviewed", int(unreviewed)),
                ("commits", int(commits)),
                ("trials", int(0)),
            ],
        );
    }
    let stdout = if args.flag("json") {
        format!("{{\"sides\": [{}]}}\n", rows.join(", "))
    } else {
        text
    };
    done(stdout, 0)
}

/// `day run`: served only when the `work_steps` setting is neither empty
/// nor a list, so `steps.validate` raises before any checkout, plugin or
/// status read: `_workday_fail` prints the error and exits 2.
fn day_run(ctx: &Ctx) -> Option<Outcome> {
    let settings = read_yaml(&ctx.root, "settings.yaml")?;
    match get(&settings, "work_steps")? {
        Canon::Null | Canon::List(_) => return None,
        Canon::Str(text) if text.is_empty() => return None,
        _ => {}
    }
    done(
        "error: work_steps from settings must be a list of step names (breaks US-94)\n".to_owned(),
        2,
    )
}

/// `indie run`: served when no bet and no indie record exists, every
/// `indie_roots` folder is absent (the scan finds nothing and writes
/// nothing), and `work_session_cap` is a word `int()` refuses: `rank` then
/// raises `ValueError` after the scan's event row.
fn indie_run(ctx: &Ctx) -> Option<Outcome> {
    if !absent(&ctx.root.join("indie")) {
        return None;
    }
    let settings = read_yaml(&ctx.root, "settings.yaml")?;
    let Some(Canon::Str(cap)) = get(&settings, "work_session_cap") else {
        return None;
    };
    if cap.is_empty() || !cap.bytes().all(|b| b.is_ascii_alphabetic()) {
        return None;
    }
    let roots = match get(&settings, "indie_roots") {
        None => "~/apps".to_owned(),
        Some(Canon::Str(text)) => text.clone(),
        Some(_) => return None,
    };
    let home = std::env::var("HOME").ok()?;
    for part in roots.split(',') {
        let part = part.trim_matches(|c: char| c == ' ' || c == '\t');
        if part.is_empty() {
            continue;
        }
        if !part.is_ascii() || part.contains('\n') {
            return None;
        }
        let path = if part == "~" || part.starts_with("~/") {
            format!("{}{}", home.trim_end_matches('/'), &part[1..])
        } else if part.starts_with('/') {
            part.to_owned()
        } else {
            return None;
        };
        if !absent(Path::new(&path)) {
            return None;
        }
    }
    let _ = careerbrew_feed::emit(
        &ctx.root,
        "indie.scan",
        vec![("found", int(0)), ("added", int(0)), ("missing", int(0))],
    );
    Some(cli_error(
        ctx,
        "indie.run",
        "valueerror",
        &format!("invalid literal for int() with base 10: '{cap}'"),
    ))
}

/// `work collect`: served when the first configured source has no `kind`,
/// so `collect` raises `KeyError('kind')` before any source runs or any
/// evidence, page or memory note is written.
fn work_collect(ctx: &Ctx) -> Option<Outcome> {
    for rel in [
        "plugins.lock.json",
        "work/evidence.jsonl",
        "work/connectors.yaml",
    ] {
        if !absent(&ctx.root.join(rel)) {
            return None;
        }
    }
    let sources = read_yaml(&ctx.root, "work/sources.yaml")?;
    let Some(Canon::List(items)) = get(&sources, "sources") else {
        return None;
    };
    if !items.iter().all(|item| matches!(item, Canon::Map(_))) {
        return None;
    }
    if get(items.first()?, "kind").is_some() {
        return None;
    }
    Some(cli_error(ctx, "work.collect", "keyerror", "'kind'"))
}
