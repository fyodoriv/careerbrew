//! Native bare `careerbrew` start (`cli.cmd_start`, step `rust-28h`, #452)
//! for `--no-watch --no-web --no-refresh`.
//!
//! It serves a home that holds only what `careerbrew init` writes (each file
//! still the same text as its example, or missing), today's log and plan,
//! the planner's own task list (`work/tasks.yaml`, plain tasks only), the
//! event log and earlier run pages. In that home the handoff, the inbox,
//! the promises and the stale sources are empty, the example profile adds
//! no redaction term, run pages are on, and the step lines go to the page.
//! So the run is: `cmd_init` when `profile.yaml` is missing, `daylog.save()`
//! (`rust28c::prepare_save`), then the `runs.start` page and its two lines.
//!
//! Every other run returns None, and `rust28a` hands it over to Python:
//! a watcher, the web app or a refresh, a terminal stdout (the telemetry
//! question, the sign-in link), any other file in the data folder, an
//! example file that was edited, another checkout, a clock or an earlier
//! run page this port could read differently.
use crate::args::Parsed;
use crate::registry::Json;
use crate::steps::unowned::{
    canon_int, clean_text, emit_fields, html_esc, json_int, printable, review_clock_ok, shown_root,
    summaries, PAGE_CSS,
};
use crate::steps::Ctx;
use crate::Outcome;
use careerbrew_vault::canon::Canon;
use std::path::{Path, PathBuf};

const RUN: &str = "start";
const TITLE: &str = "careerbrew: what matters now";
const KEEP_PER_RUN: usize = 20;

/// One `report.Item`.
struct Item {
    id: String,
    label: String,
    detail: String,
    evidence: String,
    why: String,
    command: String,
}

impl Item {
    fn new(id: &str, label: &str, command: &str) -> Self {
        Item {
            id: id.into(),
            label: label.into(),
            detail: String::new(),
            evidence: String::new(),
            why: String::new(),
            command: command.into(),
        }
    }
}

/// The example files `cmd_init` copies, as (relative path, text).
fn examples() -> Option<Vec<(String, String)>> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../profile/examples");
    let mut rels = Vec::new();
    walk(&dir, &dir, &mut rels)?;
    rels.sort();
    let mut out = Vec::new();
    for rel in rels {
        let text = std::fs::read_to_string(dir.join(&rel)).ok()?;
        out.push((rel, text));
    }
    Some(out)
}

fn walk(root: &Path, dir: &Path, out: &mut Vec<String>) -> Option<()> {
    for entry in std::fs::read_dir(dir).ok()? {
        let path = entry.ok()?.path();
        let meta = std::fs::symlink_metadata(&path).ok()?;
        if meta.is_dir() {
            walk(root, &path, out)?;
        } else if meta.is_file() {
            out.push(path.strip_prefix(root).ok()?.to_str()?.to_string());
        } else {
            return None;
        }
    }
    Some(())
}

/// A run page file: `out/reports/<name>` with no deeper folder.
fn report_file(rel: &str) -> bool {
    rel.strip_prefix("out/reports/")
        .is_some_and(|name| !name.is_empty() && !name.contains('/'))
}

/// `report._words` for one ISO day: "Tue Dec 1".
fn words(day: &str) -> Option<String> {
    let d = chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d").ok()?;
    Some(format!("{} {}", d.format("%a %b"), d.format("%-d")))
}

fn item_html(it: &Item, kind: &str) -> String {
    let mut out = format!("<li>{}", html_esc(&it.label));
    if !it.detail.is_empty() {
        out.push_str(&format!(
            "<div class=\"detail\">{}</div>",
            html_esc(&it.detail)
        ));
    }
    if !it.evidence.is_empty() {
        out.push_str(&format!(
            "<div class=\"muted small\">{}</div>",
            html_esc(&it.evidence)
        ));
    }
    if !it.why.is_empty() {
        out.push_str(&format!(
            "<div><span class=\"muted\">Why:</span> {}</div>",
            html_esc(&it.why)
        ));
    }
    if !it.command.is_empty() {
        let label = match kind {
            "done" => "Ran",
            "blockers" => "Fix",
            _ => "Run",
        };
        out.push_str(&format!(
            "<div class=\"fix\"><b>{label}:</b> <code>{}</code></div>",
            html_esc(&it.command)
        ));
    }
    out.push_str("</li>");
    out
}

fn section_html(title: &str, kind: &str, items: &[Item], empty: &str) -> String {
    let tag = if kind == "next" { "ol" } else { "ul" };
    let body = if items.is_empty() {
        format!("<p class=\"empty\">{}</p>", html_esc(empty))
    } else {
        let inner: String = items.iter().map(|it| item_html(it, kind)).collect();
        format!("<{tag} class=\"items\">{inner}</{tag}>")
    };
    format!(
        "<section class=\"{kind}\" aria-labelledby=\"h-{kind}\"><h2 id=\"h-{kind}\">{} <span class=\"count\">({})</span></h2>{body}</section>",
        html_esc(title),
        items.len()
    )
}

struct Run {
    at: String,
    id: String,
    headline: String,
    /// The headline as the page shows it (`report._words`).
    headline_words: String,
    counts: Vec<(&'static str, usize)>,
    done: Vec<Item>,
    blockers: Vec<Item>,
    next: Vec<Item>,
}

impl Run {
    fn status(&self) -> &'static str {
        if self.blockers.is_empty() {
            "ok"
        } else {
            "blocked"
        }
    }
}

/// `report.render` for `runs.start`.
fn page(run: &Run, when: &str) -> String {
    let verdict = if run.blockers.is_empty() {
        "OK: nothing blocks"
    } else {
        "Blocked: fix the blockers first"
    };
    let kpis: String = run
        .counts
        .iter()
        .map(|(k, v)| format!("<li><b>{v}</b>{}</li>", html_esc(&k.replace('_', " "))))
        .collect();
    let mut out = String::new();
    out.push_str("<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">");
    out.push_str(&format!(
        "<title>{TITLE}</title><style>{PAGE_CSS}</style></head><body><main>"
    ));
    out.push_str(&format!(
        "<h1>{TITLE}</h1><p class=\"muted small\">{} \u{b7} run <code>{}</code></p>",
        html_esc(when),
        html_esc(&run.id)
    ));
    out.push_str(&format!(
        "<p class=\"status status-{}\" role=\"status\"><strong>Verdict:</strong> {verdict}</p>",
        run.status()
    ));
    out.push_str(&format!(
        "<p class=\"headline\">{}</p>",
        html_esc(&run.headline_words)
    ));
    out.push_str(&format!(
        "<p class=\"small jump\"><a href=\"#h-blockers\">Blockers ({})</a> \u{b7} <a href=\"#h-next\">Next ({})</a> \u{b7} <a href=\"#h-done\">Done ({})</a></p>",
        run.blockers.len(),
        run.next.len(),
        run.done.len()
    ));
    out.push_str(&format!("<ul class=\"kpis\">{kpis}</ul>"));
    out.push_str(&section_html(
        "Blockers",
        "blockers",
        &run.blockers,
        "No blockers.",
    ));
    out.push_str(&section_html(
        "Next",
        "next",
        &run.next,
        "Nothing to do next.",
    ));
    out.push_str(&section_html(
        "Done",
        "done",
        &run.done,
        "Nothing finished in this run.",
    ));
    out.push_str("<section class=\"commands\" aria-labelledby=\"h-commands\"><h2 id=\"h-commands\">Commands run</h2><ul class=\"items\"><li><code>careerbrew</code></li></ul></section>");
    out.push_str(&format!(
        "<footer><p>Holds your own data. It stays on this machine: open it with <code>careerbrew open --report latest</code>; do not publish it.</p><p>Agents: <code>careerbrew report latest --json</code> gives the counts, ids, statuses, and commands, with no page text. careerbrew {}.</p></footer>",
        html_esc(crate::events::version())
    ));
    out.push_str("</main></body></html>");
    out
}

/// `{f: _clean(item.f) for f in fields}` with the keys sorted.
fn item_json(it: &Item, kind: &str) -> Json {
    let mut pairs = vec![("command".to_owned(), clean_text(&it.command))];
    if kind == "done" {
        pairs.push(("evidence".to_owned(), clean_text(&it.evidence)));
    }
    pairs.push(("id".to_owned(), clean_text(&it.id)));
    pairs.push(("label".to_owned(), clean_text(&it.label)));
    if kind == "blockers" {
        pairs.push(("why".to_owned(), clean_text(&it.why)));
    }
    Json::Object(pairs)
}

/// `json.dumps({**summary(r, page), "seq": seq}, indent=1, sort_keys=True)`.
fn summary(run: &Run, page: &str, seq: i64) -> String {
    let mut counts: Vec<(String, Json)> = run
        .counts
        .iter()
        .map(|(k, v)| ((*k).to_owned(), json_int(*v)))
        .collect();
    counts.sort_by(|a, b| a.0.cmp(&b.0));
    let list = |items: &[Item], kind: &str| {
        Json::Array(items.iter().map(|it| item_json(it, kind)).collect())
    };
    crate::render::py_dumps(&Json::Object(vec![
        ("at".into(), Json::Str(run.at.clone())),
        ("blockers".into(), list(&run.blockers, "blockers")),
        (
            "commands".into(),
            Json::Array(vec![clean_text("careerbrew")]),
        ),
        ("counts".into(), Json::Object(counts)),
        ("done".into(), list(&run.done, "done")),
        ("headline".into(), clean_text(&run.headline)),
        ("id".into(), Json::Str(run.id.clone())),
        ("next".into(), list(&run.next, "next")),
        ("page".into(), Json::Str(page.into())),
        ("personal".into(), Json::Bool(true)),
        ("run".into(), Json::Str(RUN.into())),
        ("seq".into(), Json::Number(seq.to_string())),
        ("status".into(), Json::Str(run.status().into())),
        ("title".into(), clean_text(TITLE)),
    ]))
}

/// Serves the start, or None (nothing written) for `rust28a` to hand over.
pub(super) fn start(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    if !(args.flag("no_watch") && args.flag("no_web") && args.flag("no_refresh")) {
        return None;
    }
    if ctx.env.stdout_is_terminal || !super::super::rust18::same_repo() || !review_clock_ok() {
        return None;
    }
    let root: PathBuf = ctx.root.clone();
    let examples = examples()?;
    let vault = careerbrew_vault::transfer::Context::from_env().ok()?;
    let store = vault.store();
    // Each example file the home holds is still its example's text, so
    // settings, profile and terms read as the defaults.
    let mut missing = Vec::new();
    for (rel, text) in &examples {
        let path = root.join(rel);
        if std::fs::symlink_metadata(&path).is_err() {
            missing.push((rel.clone(), text.clone()));
            continue;
        }
        if store.read_text(&path, None, false).ok()?.as_deref() != Some(text.as_str()) {
            return None;
        }
    }
    let init = std::fs::symlink_metadata(root.join("profile.yaml")).is_err();
    let known: Vec<&str> = examples.iter().map(|(rel, _)| rel.as_str()).collect();
    let extra = |rel: &str| rel == ".plaintext" || known.contains(&rel) || report_file(rel);
    let saved = super::super::rust28c::prepare_save(ctx, &extra)?;
    let reports = root.join("out").join("reports");
    let kept = summaries(&reports)?;
    let root_text = shown_root(ctx)?;

    // `runs.start`.
    let tomorrow = saved.tomorrow().to_owned();
    let planned = saved.planned();
    let overdue = saved.overdue();
    let mut done = Vec::new();
    if init {
        done.push(Item::new(
            "init",
            "Created the data folder from the examples",
            "careerbrew init",
        ));
    }
    let mut log_item = Item::new("day-log", "Rebuilt today's log", "careerbrew day log");
    log_item.evidence = format!(
        "0 done today, {planned} planned for {tomorrow}, {} blocker(s), {} due soon",
        overdue.len(),
        saved.risks()
    );
    done.push(log_item);
    let blockers: Vec<Item> = overdue
        .iter()
        .map(|(task, due, title)| Item {
            id: format!("overdue-{task}"),
            label: format!("Task {task} is overdue"),
            detail: title.clone(),
            evidence: String::new(),
            why: format!("it was due {due} and is still open"),
            command: format!("careerbrew work done {task} <hours>"),
        })
        .collect();
    let next = vec![Item::new(
        "day-next",
        "See what to work on right now, and why",
        "careerbrew day next",
    )];
    let headline = format!(
        "for you: 0 proposal(s), 0 question(s); 0 task(s) done today, {planned} planned for {tomorrow}"
    );
    let headline_words = format!(
        "for you: 0 proposal(s), 0 question(s); 0 task(s) done today, {planned} planned for {}",
        words(&tomorrow)?
    );

    // `report.write`: the id, the write number and the page path.
    let now = careerbrew_feed::now();
    let at = now.format("%Y-%m-%dT%H:%M:%S%:z").to_string();
    let digits: String = at.get(..19)?.chars().filter(char::is_ascii_digit).collect();
    if digits.len() != 14 {
        return None;
    }
    let seq = 1 + kept.iter().map(|s| s.seq).max().unwrap_or(0).max(0);
    let base = format!("{RUN}-{}-{}", &digits[..8], &digits[8..14]);
    let prefix = format!("{base}-");
    let same = kept.iter().any(|s| {
        s.get("id")
            .and_then(Json::as_str)
            .is_some_and(|id| id == base || id.starts_with(&prefix))
    });
    let id = if same || reports.join(format!("{base}.html")).exists() {
        format!("{base}-{seq}")
    } else {
        base
    };
    let page_path = format!("{root_text}/out/reports/{id}.html");
    let run = Run {
        at,
        id,
        headline,
        headline_words,
        counts: vec![
            ("done_today", 0),
            ("planned", planned),
            ("overdue", blockers.len()),
            ("proposals", 0),
            ("questions", 0),
            ("stale_sources", 0),
        ],
        done,
        blockers,
        next,
    };
    let stdout = printable(format!(
        "page: {page_path}\n{RUN}: {}: {}; {} done, {} blocker(s), {} next action(s); next: {} (agents: careerbrew report latest --json)\n",
        run.status(),
        run.headline,
        run.done.len(),
        run.blockers.len(),
        run.next.len(),
        run.next[0].command
    ))?;
    let when = format!(
        "{} {}, {}",
        now.format("%a %b"),
        now.format("%-d"),
        now.format("%H:%M")
    );
    let html = page(&run, &when);
    let data = summary(&run, &page_path, seq);

    // The writes, in Python's order: `cmd_init`, `daylog.save()`, the page.
    // `cmd_init` runs only when `profile.yaml` is missing.
    if init {
        for (rel, text) in &missing {
            store.write_text(&root.join(rel), text).ok()?;
        }
    }
    let _ = std::fs::create_dir_all(&root);
    let _ = std::fs::set_permissions(&root, std::os::unix::fs::PermissionsExt::from_mode(0o700));
    saved.write(ctx)?;
    std::fs::create_dir_all(&reports).ok()?;
    std::fs::write(reports.join(format!("{}.html", run.id)), &html).ok()?;
    std::fs::write(reports.join(format!("{}.json", run.id)), &data).ok()?;
    std::fs::write(reports.join("latest.html"), &html).ok()?;
    std::fs::write(reports.join("latest.json"), &data).ok()?;
    for old in kept
        .iter()
        .filter(|s| s.get("run").and_then(Json::as_str) == Some(RUN))
        .skip(KEEP_PER_RUN - 1)
    {
        if let Some(old_id) = old.get("id").and_then(Json::as_str) {
            let _ = std::fs::remove_file(reports.join(format!("{old_id}.json")));
            let _ = std::fs::remove_file(reports.join(format!("{old_id}.html")));
        }
    }
    emit_fields(
        &root,
        "report.write",
        &[
            ("command", Canon::Str(RUN.into())),
            ("status", Canon::Str(run.status().into())),
            ("done", canon_int(run.done.len())),
            ("blockers", canon_int(run.blockers.len())),
            ("next", canon_int(run.next.len())),
        ],
    );
    Some(Outcome {
        stdout,
        stderr: String::new(),
        code: 0,
        emit_event: true,
    })
}
