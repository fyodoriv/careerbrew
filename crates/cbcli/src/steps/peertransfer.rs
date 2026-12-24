//! US-113. Only plain process rules with verified trial results can leave
//! a work home, checked as `peers._checked_entries` checks them. A file that
//! cannot be read is refused before output or mutation.
use super::{rust16::out, unowned::repo_root, Ctx};
use crate::{args::Parsed, Outcome};
use careerbrew_policy::{
    allow, canary::leak_spans, outputs::names_private_path, scrub, text as pytext, Rules,
};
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

pub const NO_ROOT: &str =
    "CAREERBREW_PEER_ROOT is not a full path, so set it to a full path or unset it.";
pub const NO_LESSONS: &str =
    "The work-day lessons file cannot be read, so restore it in the checkout.";
pub const BAD_TRIALS: &str =
    "The peer trial records cannot be read, so repair them with careerbrew data edit peer/experiments.jsonl.";
pub const BAD_SOURCE: &str = "The lesson file cannot be read as text, so export it again.";
pub const WINDOWS_LINES: &str =
    "The lessons file has Windows line endings, so convert it to Unix line endings.";

fn run(name: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    // Check lessons against the installed plugins' terms before transfer.
    let terms = ctx.say_terms()?;
    let root = match std::env::var_os("CAREERBREW_PEER_ROOT") {
        Some(p) if !p.is_empty() => PathBuf::from(p),
        _ => repo_root()?,
    };
    if !root.is_absolute() {
        return Some(rejected(NO_ROOT));
    }
    let target = root.join("skills/careerbrew-work-day/LESSONS.md");
    if name == "peer.export" {
        let Ok(original) = fs::read_to_string(&target) else {
            return Some(rejected(NO_LESSONS));
        };
        let Some(lines) = trials(ctx).and_then(|entries| pending(&original, entries)) else {
            return Some(rejected(BAD_TRIALS));
        };
        if let Err(message) = checked(ctx, &lines, &terms)? {
            return Some(rejected(message));
        }
        let text = lines.into_iter().map(|line| line + "\n").collect();
        return Some(out(text, 0));
    }
    if careerbrew_setup::machine::role().ok()? != "personal" {
        return Some(rejected("import lessons on a personal machine"));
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
    let Ok(text) = fs::read_to_string(source) else {
        return Some(rejected(BAD_SOURCE));
    };
    let lines: Vec<String> = pytext::splitlines(&text)
        .into_iter()
        .map(str::to_owned)
        .collect();
    let entries = match checked(ctx, &lines, &terms)? {
        Ok(entries) => entries,
        Err(message) => return Some(rejected(message)),
    };
    let directory = fs::File::open(target.parent()?).ok()?;
    directory.lock().ok()?;
    let Ok(mut original) = fs::read_to_string(&target) else {
        return Some(rejected(NO_LESSONS));
    };
    if original.contains('\r') {
        return Some(rejected(WINDOWS_LINES));
    }
    let Some(lines) = pending(&original, entries) else {
        return Some(rejected(NO_LESSONS));
    };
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
    for line in pytext::splitlines(original) {
        existing.insert(line.to_owned());
        let marked = pytext::strip(line)
            .strip_prefix("- [L-work-")
            .and_then(|rest| rest.split_once(']'))
            .filter(|(number, _)| digits(number));
        if let Some((number, body)) = marked {
            highest = highest.max(number.parse().ok()?);
            bodies.insert(body.trim_start_matches(pytext::is_space).to_owned());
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

/// `_NUMBER`: digits, an optional fraction and an optional exponent.
fn measured(s: &str) -> bool {
    let (mantissa, exponent) = match s.split_once('e') {
        Some((mantissa, exponent)) => (mantissa, Some(exponent)),
        None => (s, None),
    };
    let exponent_ok = exponent.is_none_or(|e| digits(e.strip_prefix(['+', '-']).unwrap_or(e)));
    let mantissa_ok = mantissa
        .split_once('.')
        .map_or_else(|| digits(mantissa), |(a, b)| digits(a) && digits(b));
    mantissa_ok && exponent_ok
}

/// `_CARRY`: the lesson id, its side, the rule, the verdict and the body.
fn carried(line: &str) -> Option<(&str, &str, &str, &str, &str)> {
    let (id, body) = line.strip_prefix("- [")?.split_once("] ")?;
    let (side, n) = id.strip_prefix("L-")?.split_once('-')?;
    if !matches!(side, "work" | "indie") || !digits(n) || n.starts_with('0') {
        return None;
    }
    let (rule, result) = body.strip_suffix(')')?.rsplit_once(" (metric ")?;
    let (metric, result) = result.split_once(": ")?;
    let (values, verdict) = result.split_once(", ")?;
    let (before, after) = values.split_once(" -> ")?;
    let known = matches!(
        metric,
        "step_fail_rate" | "step_blocked_rate" | "step_minutes"
    ) && matches!(verdict, "KEEP" | "REVERT" | "NEUTRAL");
    (known && !rule.is_empty() && measured(before) && measured(after))
        .then_some((id, side, rule, verdict, body))
}

/// `privacy.scan_draft_text`: a term, a private path or the data folder.
fn private(ctx: &Ctx, text: &str, terms: &[String]) -> Option<bool> {
    let text = pytext::normalize(text);
    let home = std::env::var("HOME").ok()?;
    let mut roots = vec![ctx.root.canonicalize().ok()?, ctx.root.clone()]
        .into_iter()
        .map(|root| root.into_os_string().into_string().ok())
        .collect::<Option<Vec<_>>>()?;
    let tilde: Vec<String> = roots
        .iter()
        .filter_map(|root| root.strip_prefix(&format!("{home}/")))
        .map(|rest| format!("~/{rest}"))
        .collect();
    roots.extend(tilde);
    Some(
        !leak_spans(&text, terms).is_empty()
            || names_private_path(&text)
            || roots.iter().any(|root| text.contains(root.as_str())),
    )
}

/// `peers._checked_entries`: the entries, or Python's refusal. The outer None
/// decides nothing.
fn checked(
    ctx: &Ctx,
    lines: &[String],
    terms: &[String],
) -> Option<Result<Vec<Entry>, &'static str>> {
    // Scan the whole transfer, including the metric and verdict.
    if private(ctx, &lines.join("\n"), terms)? {
        return Some(Err("lesson transfer blocked by the privacy scan"));
    }
    let rules = Rules::python();
    let mut entries = vec![];
    for line in lines {
        let Some((id, side, rule, verdict, body)) =
            carried(line).filter(|_| line.chars().all(pytext::is_printable))
        else {
            return Some(Err("expected a closed work trial lesson line"));
        };
        let rule = if side == "indie" {
            let prefix = if verdict == "KEEP" {
                "adopted: "
            } else {
                "declined: "
            };
            let Some(rule) = rule.strip_prefix(prefix) else {
                return Some(Err("expected a work verdict on an indie lesson"));
            };
            rule
        } else if verdict == "KEEP" {
            rule
        } else {
            return Some(Err("a new work lesson needs a kept trial"));
        };
        if !(8..=300).contains(&rule.chars().count())
            || scrub::scrub_public(&rules, rule, terms, scrub::REPLACEMENT).ok()? != rule
            || !allow::public_suspects(rule).is_empty()
        {
            return Some(Err("lesson transfer needs a plain process rule"));
        }
        entries.push((id.to_owned(), body.to_owned()));
    }
    Some(Ok(entries))
}
