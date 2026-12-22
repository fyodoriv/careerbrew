//! US-113. Only plain process rules with verified trial results can leave
//! a work home. Other shapes go to Python before output or mutation.
use super::{rust16::out, unowned::repo_root, Ctx};
use crate::{args::Parsed, Outcome};
use careerbrew_policy::{allow, names_private_path, scrub, Rules};
use careerbrew_vault::{atomic, canon::Canon, json_yaml::python_json_float, transfer::Context};
use std::{
    collections::HashSet,
    fs,
    io::Write,
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};

pub const STEP: super::Step = super::Step {
    id: "peer-transfer",
    commands: &["peer.export", "peer.import"],
    run,
};
type Entry = (String, String);

fn run(name: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    // Check lessons against the installed plugins' terms before transfer.
    let terms = ctx.say_terms()?;
    let root = match std::env::var_os("CAREERBREW_PEER_ROOT") {
        Some(p) if !p.is_empty() => PathBuf::from(p),
        _ => repo_root()?,
    };
    if !root.is_absolute() {
        return None;
    }
    let target = root.join("skills/careerbrew-work-day/LESSONS.md");
    if name == "peer.export" {
        let original = fs::read_to_string(&target).ok()?;
        let lines = pending(&original, trials(ctx)?)?;
        checked(&lines, &terms)?;
        let text = lines.into_iter().map(|line| line + "\n").collect();
        return Some(out(text, 0));
    }
    if careerbrew_setup::machine::role().ok()? != "personal" {
        return None;
    }
    let source = Path::new(args.text("file")?);
    let file = match std::fs::metadata(source) {
        Ok(meta) => meta.is_file(),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
        Err(_) => return None,
    };
    if !file
        || source
            .canonicalize()
            .ok()?
            .starts_with(ctx.root.canonicalize().ok()?)
    {
        return Some(rejected(
            "choose a plain lesson file outside the data folder",
        ));
    }
    let text = fs::read_to_string(source).ok()?;
    let not_a_lesson = text
        .lines()
        .next()
        .is_some_and(|line| !line.starts_with("- [L-"));
    if not_a_lesson && Rules::python().find_leaks(&text, &terms).is_empty() {
        return Some(rejected("expected a closed work trial lesson line"));
    }
    let entries = checked(&text.lines().map(str::to_owned).collect::<Vec<_>>(), &terms)?;
    let directory = fs::File::open(target.parent()?).ok()?;
    directory.lock().ok()?;
    let mut original = fs::read_to_string(&target).ok()?;
    if original.contains('\r') {
        return None;
    }
    let lines = pending(&original, entries)?;
    if !lines.is_empty() {
        if !original.ends_with('\n') {
            original.push('\n');
        }
        original.push_str(&lines.join("\n"));
        original.push('\n');
        replace(&target, &original)?;
    }
    Some(out(
        super::say_text(&format!("imported {} lesson line(s)", lines.len()), &terms),
        0,
    ))
}

/// `cmd_peer` on a `PeerError`: the message alone on stderr, exit 2.
fn rejected(message: &str) -> Outcome {
    Outcome {
        stdout: String::new(),
        stderr: format!("{message}\n"),
        code: 2,
        emit_event: true,
    }
}

// Preserve the checkout's mode and keep the temporary file private until
// the complete, checked text is ready. Rename is the last fallible action.
fn replace(target: &Path, text: &str) -> Option<()> {
    let info = target.symlink_metadata().ok()?;
    if !info.is_file() {
        return None;
    }
    let temp = atomic::tmp_for(target);
    let mut f = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&temp)
        .ok()?;
    let result = f
        .write_all(text.as_bytes())
        .and_then(|_| f.set_permissions(info.permissions()))
        .and_then(|_| fs::rename(&temp, target));
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result.ok()
}

fn number(value: &Canon) -> Option<String> {
    match value {
        Canon::Int(n) => Some(n.to_string()),
        Canon::Float(n) => Some(python_json_float(*n)),
        _ => None,
    }
}

fn trials(ctx: &Ctx) -> Option<Vec<Entry>> {
    use super::rust14::{get, string};
    let vault = Context::from_env().ok()?;
    let rows = vault
        .store()
        .read_jsonl(&ctx.root.join("peer/experiments.jsonl"), false)
        .ok()?;
    let mut entries = vec![];
    for r in rows {
        if string(&r, "side")? != "work" || !get(&r, "closed").is_some_and(super::rust24::truthy) {
            continue;
        }
        let verdict = string(&r, "verdict")?;
        if verdict == "NO-DATA" {
            continue;
        }
        let id = string(&r, "lesson")?;
        let prefix = match (id.is_empty(), verdict) {
            (true, "KEEP") => "",
            (true, _) => continue,
            (false, "KEEP") => "adopted: ",
            (false, _) => "declined: ",
        };
        let change = string(&r, "change")?;
        let metric = string(&r, "metric")?;
        let before = number(get(&r, "baseline")?)?;
        let after = number(get(&r, "value")?)?;
        entries.push((
            id.to_owned(),
            format!("{prefix}{change} (metric {metric}: {before} -> {after}, {verdict})"),
        ));
    }
    Some(entries)
}

fn pending(original: &str, entries: Vec<Entry>) -> Option<Vec<String>> {
    let mut existing = HashSet::new();
    let mut bodies = HashSet::new();
    let mut highest = 0u64;
    for line in original.lines() {
        existing.insert(line.to_owned());
        if let Some(rest) = line.trim().strip_prefix("- [L-work-") {
            let (number, body) = rest.split_once(']')?;
            if !digits(number) {
                return None;
            }
            highest = highest.max(number.parse().ok()?);
            bodies.insert(body.trim_start().to_owned());
        }
    }
    let mut lines = vec![];
    for (mut id, body) in entries {
        if id.is_empty() || id.starts_with("L-work-") {
            if !bodies.insert(body.clone()) {
                continue;
            }
            highest = highest.checked_add(1)?;
            id = format!("L-work-{highest}");
        }
        let line = format!("- [{id}] {body}");
        if existing.insert(line.clone()) {
            lines.push(line);
        }
    }
    Some(lines)
}

fn digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}
fn decimal(s: &str) -> bool {
    s.split_once('.')
        .map_or_else(|| digits(s), |(a, b)| digits(a) && digits(b))
}

fn checked(lines: &[String], terms: &[String]) -> Option<Vec<Entry>> {
    let rules = Rules::python();
    // Scan the whole transfer, including the metric and verdict.
    if !rules.find_leaks(&lines.join("\n"), terms).is_empty() {
        return None;
    }
    let mut entries = vec![];
    for line in lines {
        // This subset cannot name the data root, a home path or an URL.
        if !line.is_ascii()
            || line.contains(['/', '\\'])
            || line.chars().any(char::is_control)
            || names_private_path(line)
        {
            return None;
        }
        let (id, body) = line.strip_prefix("- [")?.split_once("] ")?;
        let (side, n) = id.strip_prefix("L-")?.split_once('-')?;
        if !digits(n) || n.starts_with('0') {
            return None;
        }
        let (rule, result) = body.strip_suffix(')')?.rsplit_once(" (metric ")?;
        let (metric, result) = result.split_once(": ")?;
        let (values, verdict) = result.split_once(", ")?;
        let (before, after) = values.split_once(" -> ")?;
        if !matches!(
            metric,
            "step_fail_rate" | "step_blocked_rate" | "step_minutes"
        ) || !decimal(before)
            || !decimal(after)
        {
            return None;
        }
        let rule = match (side, verdict) {
            ("indie", "KEEP") => rule.strip_prefix("adopted: ")?,
            ("indie", "REVERT" | "NEUTRAL") => rule.strip_prefix("declined: ")?,
            ("work", "KEEP") => rule,
            _ => return None,
        };
        if !(8..=300).contains(&rule.len())
            || scrub::scrub_public(&rules, rule, terms, scrub::REPLACEMENT).ok()? != rule
            || !allow::public_suspects(rule).is_empty()
        {
            return None;
        }
        entries.push((id.to_owned(), body.to_owned()));
    }
    Some(entries)
}
