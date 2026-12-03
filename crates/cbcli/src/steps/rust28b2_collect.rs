//! rust-28: the usual `work collect` run (`cmd_work_collect` with
//! `evidence.collect`, `runs.work_collect` and `report.finish`). Served in a
//! plain-text or sealed home whose sources are `kind: gh` maps (other kinds
//! that `collect` skips are skipped here too), with no plugin, no connector
//! file and no work feed. It runs `gh search prs` as `collect_gh` does,
//! stores the rows with `store.upsert_jsonl` (the vault store's port of it),
//! records a failing or missing `gh` as a source error, and ends with the run
//! page (or, with `run_pages` off, the evidence and source error lines).
//!
//! It refuses (exit 64, Python runs it) for a `git`, `command` or connector
//! source, a `gh` answer this port does not read or spell the same way, a
//! stored row Python could compare or write back differently, and project
//! memory notes that could be written (a terminal with
//! `project_memory_sync` on and a projects file).
use super::rust14::{get, read_yaml};
use super::rust16::pin_clock;
use super::rust28b2::absent;
use super::rust28c::{emit, F};
use super::unowned::{summaries, Summary};
use super::Ctx;
use crate::registry::Json;
use crate::Outcome;
use careerbrew_vault::canon::Canon;
use serde_json::Value;
use std::path::Path;
use std::process::Command;

const RUN: &str = "work-collect";
const TITLE: &str = "Evidence collect";
const COMMAND: &str = "careerbrew work collect";
const KEEP_PER_RUN: usize = 20;

/// `evidence.VERSION_FIELDS`.
const VERSION_FIELDS: &[&str] = &[
    "kind",
    "title",
    "draft",
    "state",
    "merged_at",
    "feed_source",
];

/// `connectors.KINDS` and the other kinds `collect` runs.
const RUN_KINDS: &[&str] = &[
    "git",
    "command",
    "github",
    "jira",
    "slack",
    "gdocs",
    "zoom",
    "outlook",
    "pagerduty",
];

/// `evidence.KIND_TAGS`.
const KIND_TAGS: &[(&str, &[&str])] = &[
    ("fix", &["quality"]),
    ("feat", &["delivery"]),
    ("perf", &["quality", "impact"]),
    ("refactor", &["quality"]),
    ("docs", &["communication"]),
    ("test", &["quality"]),
    ("ci", &["tooling"]),
    ("chore", &[]),
];

/// The words `tags_for` looks for, and the tag each adds.
const WORD_TAGS: &[(&str, &str)] = &[
    ("incident", "ownership"),
    ("mentor", "leadership"),
    ("design", "design"),
    ("rfc", "design"),
    ("migrat", "impact"),
    ("latency", "impact"),
    ("review", "collaboration"),
];

/// `evidence.tags_for`.
fn tags_for(title: &str) -> Vec<String> {
    let low = title.to_lowercase();
    let head = low
        .split(':')
        .next()
        .unwrap_or("")
        .split('(')
        .next()
        .unwrap_or("")
        .trim();
    let mut tags: Vec<String> = KIND_TAGS
        .iter()
        .find(|(kind, _)| *kind == head)
        .map(|(_, tags)| tags.iter().map(|t| (*t).to_owned()).collect())
        .unwrap_or_default();
    for (word, tag) in WORD_TAGS {
        if low.contains(word) {
            tags.push((*tag).to_owned());
        }
    }
    tags.sort();
    tags.dedup();
    tags
}

/// Characters where Python's `str.splitlines` or `str.strip` and the Rust
/// line split or trim used here could disagree.
fn odd_text(text: &str) -> bool {
    text.contains([
        '\r', '\u{0b}', '\u{0c}', '\u{1c}', '\u{1d}', '\u{1e}', '\u{1f}', '\u{85}', '\u{2028}',
        '\u{2029}',
    ])
}

/// A data root Python's `Path` prints the same way.
fn plain_root(root: &Path) -> bool {
    let Some(text) = root.to_str() else {
        return false;
    };
    root.is_absolute()
        && text.len() > 1
        && !text.ends_with('/')
        && !text.contains("//")
        && !text.contains("/./")
        && !text.ends_with("/.")
}

/// The inputs this run may read beyond those `rust14::inputs_ok` allows: a
/// `profile.yaml` or `sensitive-terms.txt` that gives `privacy.redact` no
/// term, so every printed line and page text stays as it is.
pub(super) fn own_inputs_ok(ctx: &Ctx) -> bool {
    let Ok(context) = careerbrew_vault::transfer::Context::from_env() else {
        return false;
    };
    if !super::rust14::event_version_ok()
        || !super::rust14::pinned_clock_ok()
        || !super::rust14::zone_ok(&ctx.root)
        || !absent(&ctx.root.join("plugins.lock.json"))
    {
        return false;
    }
    let store = context.store();
    type Check = fn(&str) -> bool;
    let checks: [(&str, Check); 2] = [
        ("sensitive-terms.txt", super::rust07::no_terms_in_list),
        ("profile.yaml", super::rust07::no_terms_in_profile),
    ];
    for (name, check) in checks {
        let path = ctx.root.join(name);
        match std::fs::symlink_metadata(&path) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Ok(meta) if meta.is_file() => {}
            _ => return false,
        }
        let Ok(Some(text)) = store.read_text(&path, None, false) else {
            return false;
        };
        if odd_text(&text) || !check(&text) {
            return false;
        }
    }
    true
}

/// One `gh` source: its `--author`, `--limit` and `GH_HOST` values.
struct Source {
    author: String,
    limit: String,
    host: Option<String>,
}

fn source(item: &Canon) -> Option<Source> {
    let author = match get(item, "author") {
        None => "@me".to_owned(),
        Some(Canon::Str(text)) => text.clone(),
        Some(_) => return None,
    };
    let limit = match get(item, "limit") {
        None => "200".to_owned(),
        Some(Canon::Int(n)) => n.to_string(),
        Some(Canon::Str(text)) => text.clone(),
        Some(_) => return None,
    };
    let host = match get(item, "host") {
        None | Some(Canon::Null) | Some(Canon::Bool(false)) => None,
        Some(Canon::Str(text)) if text.is_empty() => None,
        Some(Canon::Str(text)) => Some(text.clone()),
        Some(_) => return None,
    };
    if author.contains('\0')
        || limit.contains('\0')
        || host.as_ref().is_some_and(|h| h.contains('\0'))
    {
        return None;
    }
    Some(Source {
        author,
        limit,
        host,
    })
}

/// A string field of a pull request as Python stores it; None for a value
/// this port does not carry the same way.
fn text_of(value: Option<&Value>) -> Option<String> {
    match value? {
        Value::String(text) => Some(text.clone()),
        _ => None,
    }
}

/// `collect_gh` for one source: Ok(rows), or Err(the error text Python
/// records) for a failing or missing `gh`. None refuses.
fn collect_gh(src: &Source) -> Option<Result<Vec<Canon>, String>> {
    let mut cmd = Command::new("gh");
    cmd.args([
        "search",
        "prs",
        "--author",
        src.author.as_str(),
        "--limit",
        src.limit.as_str(),
        "--json",
        "number,title,url,createdAt,closedAt,state,repository,isDraft",
    ])
    .stdin(std::process::Stdio::inherit());
    if let Some(host) = &src.host {
        cmd.env("GH_HOST", host);
    }
    let output = match cmd.output() {
        Ok(output) => output,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Some(Err("[Errno 2] No such file or directory: 'gh'".to_owned()));
        }
        Err(_) => return None,
    };
    let stdout = String::from_utf8(output.stdout).ok()?;
    let stderr = String::from_utf8(output.stderr).ok()?;
    // `text=True` turns `\r` into `\n`, and `strip` also drops U+001C..U+001F.
    if odd_text(&stdout) || odd_text(&stderr) {
        return None;
    }
    if !output.status.success() {
        output.status.code()?;
        let tail: String = stderr.trim().chars().take(160).collect();
        return Some(Err(format!(
            "gh failed (fix: run `gh auth status`): {tail}"
        )));
    }
    let parsed: Value = if stdout.is_empty() {
        Value::Array(Vec::new())
    } else {
        serde_json::from_str(&stdout).ok()?
    };
    let mut rows = Vec::new();
    for pr in parsed.as_array()? {
        let pr = pr.as_object()?;
        let repo = match pr.get("repository") {
            None | Some(Value::Null) | Some(Value::Bool(false)) => String::new(),
            Some(Value::String(s)) if s.is_empty() => String::new(),
            Some(Value::Array(a)) if a.is_empty() => String::new(),
            Some(Value::Object(o)) => match o.get("nameWithOwner") {
                None => String::new(),
                Some(Value::String(s)) => s.clone(),
                Some(_) => return None,
            },
            Some(_) => return None,
        };
        let number = pr.get("number")?.as_i64()?;
        let title = text_of(pr.get("title"))?;
        // Python's `strip` also drops U+001C..U+001F; `trim` keeps them.
        if title.chars().any(|c| ('\u{1c}'..='\u{1f}').contains(&c)) {
            return None;
        }
        let url = text_of(pr.get("url"))?;
        let at = text_of(pr.get("createdAt"))?;
        let state = match pr.get("state") {
            None | Some(Value::Null) => Canon::Null,
            Some(Value::String(s)) => Canon::Str(s.clone()),
            Some(_) => return None,
        };
        let draft = matches!(pr.get("isDraft"), Some(Value::Bool(true)));
        let tags = tags_for(&title).into_iter().map(Canon::Str).collect();
        let pairs = vec![
            ("id", Canon::Str(format!("pr:{repo}#{number}"))),
            ("kind", Canon::Str("pr".to_owned())),
            ("repo", Canon::Str(repo)),
            ("title", Canon::Str(title)),
            ("url", Canon::Str(url)),
            ("at", Canon::Str(at)),
            ("state", state),
            ("draft", Canon::Bool(draft)),
            ("tags", Canon::List(tags)),
            ("origin", Canon::Str("user".to_owned())),
        ];
        rows.push(Canon::Map(
            pairs
                .into_iter()
                .map(|(k, v)| (Canon::Str(k.to_owned()), v))
                .collect(),
        ));
    }
    Some(Ok(rows))
}

/// True when a value holds a float anywhere (its spelling could differ when
/// the store writes the file back).
fn has_float(value: &Canon) -> bool {
    match value {
        Canon::Float(_) => true,
        Canon::List(items) => items.iter().any(has_float),
        Canon::Map(pairs) => pairs.iter().any(|(k, v)| has_float(k) || has_float(v)),
        _ => false,
    }
}

/// The stored rows' ids, or None when a row is one this port does not read
/// or write back the same way, or an id is stored twice.
fn stored(store: &careerbrew_vault::store::Store<'_>, path: &Path) -> Option<Vec<(String, Canon)>> {
    match std::fs::symlink_metadata(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Some(Vec::new()),
        Ok(meta) if meta.is_file() => {}
        _ => return None,
    }
    let text = store.read_text(path, None, false).ok()??;
    if odd_text(&text) {
        return None;
    }
    let mut rows: Vec<(String, Canon)> = Vec::new();
    for line in text.split('\n') {
        if line.trim().is_empty() {
            continue;
        }
        let row = careerbrew_vault::json_yaml::json_read(line).ok()?;
        if !matches!(row, Canon::Map(_)) || has_float(&row) {
            return None;
        }
        let Some(Canon::Str(id)) = get(&row, "id") else {
            return None;
        };
        let id = id.clone();
        // Python's `==` reads 1 and True (or 1 and 1.0) as equal.
        for field in VERSION_FIELDS {
            if matches!(get(&row, field), Some(Canon::Int(_) | Canon::Float(_))) {
                return None;
            }
        }
        if rows.iter().any(|(have, _)| *have == id) {
            return None;
        }
        rows.push((id, row));
    }
    Some(rows)
}

/// The usual `work collect`; None refuses.
pub(super) fn work_collect(ctx: &Ctx) -> Option<Outcome> {
    let started = std::time::Instant::now();
    let root = ctx.root.as_path();
    let context = careerbrew_vault::transfer::Context::from_env().ok()?;
    if context.root.as_path() != root || !plain_root(root) {
        return None;
    }
    let store = context.store();
    if store.encryption_enabled() && !context.key_file.is_file() {
        return None;
    }
    for rel in [
        "plugins.lock.json",
        "work/connectors.yaml",
        "work/feed/events.jsonl",
    ] {
        if !absent(&root.join(rel)) {
            return None;
        }
    }
    let sources = read_yaml(root, "work/sources.yaml")?;
    let items: &[Canon] = match get(&sources, "sources") {
        None => &[],
        Some(Canon::List(items)) => items,
        Some(_) => return None,
    };
    let mut wanted = Vec::new();
    for item in items {
        if !matches!(item, Canon::Map(_)) {
            return None;
        }
        let Some(Canon::Str(kind)) = get(item, "kind") else {
            return None;
        };
        if kind == "gh" {
            wanted.push(source(item)?);
        } else if RUN_KINDS.contains(&kind.as_str()) {
            return None;
        }
    }
    let settings = pin_clock(root)?;
    let settings = match &settings {
        Value::Null => serde_json::Map::new(),
        Value::Object(map) => map.clone(),
        _ => return None,
    };
    let flag = |key: &str| match settings.get(key) {
        None => Some(true),
        Some(Value::Bool(b)) => Some(*b),
        Some(_) => None,
    };
    let pages = flag("run_pages")?;
    let memory_sync = flag("project_memory_sync")?;
    // `_memory_notes` may write notes only when business text may show.
    if memory_sync && ctx.env.stdout_is_terminal && !absent(&root.join("work/projects.yaml")) {
        return None;
    }

    let path = root.join("work").join("evidence.jsonl");
    let have = stored(&store, &path)?;
    let mut found: Vec<Canon> = Vec::new();
    let mut reasons: Vec<String> = Vec::new();
    for src in &wanted {
        match collect_gh(src)? {
            Ok(rows) => found.extend(rows),
            Err(text) => reasons.push(format!(
                "gh: {}",
                text.chars().take(200).collect::<String>()
            )),
        }
    }
    let at = careerbrew_feed::now_utc()
        .format("%Y-%m-%dT%H:%M:%S+00:00")
        .to_string();
    for row in &mut found {
        if let Canon::Map(pairs) = row {
            pairs.push((
                Canon::Str("collected_at".to_owned()),
                Canon::Str(at.clone()),
            ));
        }
    }

    // Everything is read: now the writes and events, in Python's order.
    for _ in &reasons {
        emit(
            ctx,
            "work.collect.error",
            &[("source_kind", F::S("gh")), ("story", F::S("us-08"))],
        );
    }
    let (added, _replaced) = store.upsert_jsonl(&path, &found, VERSION_FIELDS).ok()?;
    let new = i64::try_from(added).ok()?;
    let total = i64::try_from(have.len()).ok()? + new;
    let errors = i64::try_from(reasons.len()).ok()?;
    emit(
        ctx,
        "work.collect",
        &[
            ("errors", F::I(errors)),
            ("new", F::I(new)),
            ("status", F::S("ok")),
        ],
    );
    let line = format!("evidence: {new} new, {total} total, {errors} source error(s)");
    let stdout = if pages {
        let page = page(new, total, &reasons);
        finish(ctx, &page)?
    } else {
        let mut out = format!("{line}\n");
        for reason in &reasons {
            out.push_str(&format!("  source error {reason}\n"));
        }
        out
    };
    let code = i32::from(errors > 0);
    // `cli.main` adds `saves` for this command (time_saved.COMMAND_ACTION).
    let ms = i64::try_from(started.elapsed().as_millis()).unwrap_or(0);
    emit(
        ctx,
        "cli.run",
        &[
            ("command", F::S("work.collect")),
            ("ms", F::I(ms)),
            ("saves", F::S("evidence")),
            ("status", F::S(if code == 0 { "ok" } else { "fail" })),
            ("via", F::S(ctx.env.caps.via)),
        ],
    );
    Some(Outcome {
        stdout,
        stderr: String::new(),
        code,
        emit_event: false,
    })
}

#[derive(Default)]
struct Item {
    label: String,
    id: String,
    evidence: String,
    why: String,
    command: String,
}

struct Page {
    done: Vec<Item>,
    blockers: Vec<Item>,
    next: Vec<Item>,
    counts: [(&'static str, i64); 5],
    headline: String,
}

impl Page {
    fn status(&self) -> &'static str {
        if self.blockers.is_empty() {
            "ok"
        } else {
            "blocked"
        }
    }
}

/// `runs.command_in`: the first backticked text, else the text after
/// `fix:` (an optional `run `) up to a parenthesis, else "".
fn command_in(text: &str) -> String {
    if let Some(start) = text.find('`') {
        let rest = &text[start + 1..];
        if let Some(end) = rest.find('`') {
            if end > 0 {
                return rest[..end].trim().to_owned();
            }
        }
    }
    String::new()
}

/// `runs.work_collect` with no memory notes.
fn page(new: i64, total: i64, reasons: &[String]) -> Page {
    let errors = i64::try_from(reasons.len()).unwrap_or(0);
    let evidence = format!("{new} new, {total} total, {errors} source error(s)");
    let headline = format!("evidence: {evidence}");
    let done = vec![Item {
        label: "Collected work evidence".into(),
        id: "collect".into(),
        evidence,
        command: COMMAND.into(),
        ..Item::default()
    }];
    let mut blockers = Vec::new();
    for (n, reason) in reasons.iter().enumerate() {
        let (kind, why) = match reason.split_once(": ") {
            Some((kind, why)) => (kind, why),
            None => (reason.as_str(), ""),
        };
        let why = if why.is_empty() { reason.as_str() } else { why };
        let command = match command_in(why) {
            found if found.is_empty() => "careerbrew connectors list".to_owned(),
            found => found,
        };
        blockers.push(Item {
            label: format!("Source {kind} failed"),
            id: format!("source-{}", n + 1),
            why: why.to_owned(),
            command,
            ..Item::default()
        });
    }
    let mut next = Vec::new();
    if !blockers.is_empty() {
        next.push(Item {
            label: "Fix the failing source(s), then collect again".into(),
            id: "again".into(),
            command: COMMAND.into(),
            ..Item::default()
        });
    }
    if new > 0 {
        next.push(Item {
            label: format!("Update the promotion case with {new} new item(s)"),
            id: "promo".into(),
            command: "careerbrew work promo".into(),
            ..Item::default()
        });
    }
    next.push(Item {
        label: "See what is still missing, by priority".into(),
        id: "gaps".into(),
        command: "careerbrew work gaps".into(),
        ..Item::default()
    });
    Page {
        done,
        blockers,
        next,
        counts: [
            ("new", new),
            ("total", total),
            ("source_errors", errors),
            ("memory_notes", 0),
            ("memory_removed", 0),
        ],
        headline,
    }
}

/// `report.finish`: writes the page and its summary, prunes old pages, and
/// returns the two lines it prints.
fn finish(ctx: &Ctx, page: &Page) -> Option<String> {
    let folder = ctx.root.join("out").join("reports");
    std::fs::create_dir_all(&folder).ok()?;
    let kept = summaries(&folder)?;
    let stamp = careerbrew_feed::now_iso();
    let stamp = stamp.get(..25).filter(|_| stamp.len() == 25)?.to_owned();
    let seq = 1 + kept.iter().map(|s| s.seq).max().unwrap_or(0).max(0);
    let id = new_id(&kept, &folder, &stamp, seq)?;
    let path = folder.join(format!("{id}.html"));
    let html = render(page, &id);
    let data = summary_json(page, &stamp, &id, &path.display().to_string(), seq);
    std::fs::write(&path, &html).ok()?;
    std::fs::write(folder.join(format!("{id}.json")), &data).ok()?;
    std::fs::write(folder.join("latest.html"), &html).ok()?;
    std::fs::write(folder.join("latest.json"), &data).ok()?;
    let mine: Vec<&Summary> = kept
        .iter()
        .filter(|s| s.get("run").and_then(Json::as_str) == Some(RUN))
        .collect();
    for old in mine.iter().skip(KEEP_PER_RUN - 1) {
        let Some(old_id) = old.get("id").and_then(Json::as_str) else {
            continue;
        };
        let _ = std::fs::remove_file(folder.join(format!("{old_id}.json")));
        let _ = std::fs::remove_file(folder.join(format!("{old_id}.html")));
    }
    let count = |n: usize| i64::try_from(n).unwrap_or(0);
    emit(
        ctx,
        "report.write",
        &[
            ("blockers", F::I(count(page.blockers.len()))),
            ("command", F::S(RUN)),
            ("done", F::I(count(page.done.len()))),
            ("next", F::I(count(page.next.len()))),
            ("status", F::S(page.status())),
        ],
    );
    let first = page
        .next
        .first()
        .filter(|n| !n.command.is_empty())
        .map(|n| format!("; next: {}", n.command))
        .unwrap_or_default();
    Some(format!(
        "page: {}\n{RUN}: {}: {}; {} done, {} blocker(s), {} next action(s){first} (agents: careerbrew report latest --json)\n",
        path.display(),
        page.status(),
        page.headline,
        page.done.len(),
        page.blockers.len(),
        page.next.len()
    ))
}

/// `html.escape(str(x))`.
fn esc(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#x27;"),
            _ => out.push(c),
        }
    }
    out
}

/// `report._when` of the run's own time: "Fri Nov 20, 09:00".
fn when() -> String {
    let t = careerbrew_feed::now();
    format!(
        "{} {}, {}",
        t.format("%a %b"),
        t.format("%-d"),
        t.format("%H:%M")
    )
}

/// `report._item_html`.
fn item_html(it: &Item, label: &str) -> String {
    let mut out = format!("<li>{}", esc(&it.label));
    if !it.evidence.is_empty() {
        out.push_str(&format!(
            "<div class=\"muted small\">{}</div>",
            esc(&it.evidence)
        ));
    }
    if !it.why.is_empty() {
        out.push_str(&format!(
            "<div><span class=\"muted\">Why:</span> {}</div>",
            esc(&it.why)
        ));
    }
    if !it.command.is_empty() {
        out.push_str(&format!(
            "<div class=\"fix\"><b>{label}:</b> <code>{}</code></div>",
            esc(&it.command)
        ));
    }
    out.push_str("</li>");
    out
}

/// `report._section`.
fn section(title: &str, kind: &str, items: &[Item], empty: &str) -> String {
    let body = if items.is_empty() {
        format!("<p class=\"empty\">{}</p>", esc(empty))
    } else {
        let (tag, label) = match kind {
            "next" => ("ol", "Run"),
            "done" => ("ul", "Ran"),
            _ => ("ul", "Fix"),
        };
        let lis: String = items.iter().map(|it| item_html(it, label)).collect();
        format!("<{tag} class=\"items\">{lis}</{tag}>")
    };
    format!(
        "<section class=\"{kind}\" aria-labelledby=\"h-{kind}\"><h2 id=\"h-{kind}\">{} <span class=\"count\">({})</span></h2>{body}</section>",
        esc(title),
        items.len()
    )
}

/// `report.render` of a run with no table or log.
fn render(page: &Page, id: &str) -> String {
    let kpis: String = page
        .counts
        .iter()
        .map(|(k, v)| format!("<li><b>{v}</b>{}</li>", esc(&k.replace('_', " "))))
        .collect();
    let jump = format!(
        "<a href=\"#h-blockers\">Blockers ({})</a> · <a href=\"#h-next\">Next ({})</a> · <a href=\"#h-done\">Done ({})</a>",
        page.blockers.len(),
        page.next.len(),
        page.done.len()
    );
    let verdict = if page.blockers.is_empty() {
        "OK: nothing blocks"
    } else {
        "Blocked: fix the blockers first"
    };
    let title = esc(TITLE);
    let mut html = String::new();
    html.push_str("<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">");
    html.push_str(&format!(
        "<title>{title}</title><style>{}</style></head><body><main>",
        super::rust28e2::CSS
    ));
    html.push_str(&format!(
        "<h1>{title}</h1><p class=\"muted small\">{} · run <code>{}</code></p>",
        esc(&when()),
        esc(id)
    ));
    html.push_str(&format!(
        "<p class=\"status status-{}\" role=\"status\"><strong>Verdict:</strong> {verdict}</p>",
        page.status()
    ));
    html.push_str(&format!(
        "<p class=\"headline\">{}</p>",
        esc(&page.headline)
    ));
    html.push_str(&format!("<p class=\"small jump\">{jump}</p>"));
    html.push_str(&format!("<ul class=\"kpis\">{kpis}</ul>"));
    html.push_str(&section(
        "Blockers",
        "blockers",
        &page.blockers,
        "No blockers.",
    ));
    html.push_str(&section("Next", "next", &page.next, "Nothing to do next."));
    html.push_str(&section(
        "Done",
        "done",
        &page.done,
        "Nothing finished in this run.",
    ));
    html.push_str(&format!(
        "<section class=\"commands\" aria-labelledby=\"h-commands\"><h2 id=\"h-commands\">Commands run</h2><ul class=\"items\"><li><code>{}</code></li></ul></section>",
        esc(COMMAND)
    ));
    html.push_str(&format!(
        "<footer><p>Holds your own data. It stays on this machine: open it with <code>careerbrew open --report latest</code>; do not publish it.</p><p>Agents: <code>careerbrew report latest --json</code> gives the counts, ids, statuses, and commands, with no page text. careerbrew {}.</p></footer>",
        esc(crate::events::version())
    ));
    html.push_str("</main></body></html>");
    html
}

fn s(text: &str) -> Json {
    Json::Str(clean(text))
}

/// `report._clean` with no redaction terms.
fn clean(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(300)
        .collect()
}

fn items(list: &[Item], fields: &[&str]) -> Json {
    Json::Array(
        list.iter()
            .map(|it| {
                Json::Object(
                    fields
                        .iter()
                        .map(|f| {
                            let value = match *f {
                                "command" => &it.command,
                                "evidence" => &it.evidence,
                                "id" => &it.id,
                                "label" => &it.label,
                                _ => &it.why,
                            };
                            ((*f).to_owned(), s(value))
                        })
                        .collect(),
                )
            })
            .collect(),
    )
}

/// `json.dumps({**summary(r, page), "seq": seq}, indent=1, sort_keys=True)`.
fn summary_json(page: &Page, at: &str, id: &str, path: &str, seq: i64) -> String {
    let mut counts: Vec<(String, Json)> = page
        .counts
        .iter()
        .map(|(k, v)| ((*k).to_owned(), Json::Number(v.to_string())))
        .collect();
    counts.sort_by(|a, b| a.0.cmp(&b.0));
    let pairs = vec![
        ("at".to_owned(), Json::Str(at.to_owned())),
        (
            "blockers".to_owned(),
            items(&page.blockers, &["command", "id", "label", "why"]),
        ),
        ("commands".to_owned(), Json::Array(vec![s(COMMAND)])),
        ("counts".to_owned(), Json::Object(counts)),
        (
            "done".to_owned(),
            items(&page.done, &["command", "evidence", "id", "label"]),
        ),
        ("headline".to_owned(), s(&page.headline)),
        ("id".to_owned(), Json::Str(id.to_owned())),
        (
            "next".to_owned(),
            items(&page.next, &["command", "id", "label"]),
        ),
        ("page".to_owned(), Json::Str(path.to_owned())),
        ("personal".to_owned(), Json::Bool(true)),
        ("run".to_owned(), Json::Str(RUN.to_owned())),
        ("seq".to_owned(), Json::Number(seq.to_string())),
        ("status".to_owned(), Json::Str(page.status().to_owned())),
        ("title".to_owned(), s(TITLE)),
    ];
    crate::render::py_dumps(&Json::Object(pairs))
}

/// `report._new_id`.
fn new_id(kept: &[Summary], folder: &Path, at: &str, seq: i64) -> Option<String> {
    let digits: String = at.chars().take(19).filter(char::is_ascii_digit).collect();
    if digits.len() != 14 {
        return None;
    }
    let base = format!("{RUN}-{}-{}", &digits[..8], &digits[8..14]);
    let prefix = format!("{base}-");
    let same = kept.iter().any(|s| {
        s.get("id")
            .and_then(Json::as_str)
            .is_some_and(|id| id == base || id.starts_with(&prefix))
    });
    Some(if same || folder.join(format!("{base}.html")).exists() {
        format!("{base}-{seq}")
    } else {
        base
    })
}
