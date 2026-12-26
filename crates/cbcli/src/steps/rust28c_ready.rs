//! Native `machine ready` (`cli.cmd_machine_ready`, step `rust-28c_ready`,
//! issue #388).
//!
//! The command gathers the readiness facts (`machine.readiness`), prints the
//! rows (`machine.readiness_rows`) and ends with a run page
//! (`runs.machine_ready`, `report.finish`). Its last check runs the repo
//! privacy scan over the installed plugins' terms; the native scan is the
//! shared engine of `cargo xtask leak-check`
//! (`careerbrew_setup::leak_check`).
//!
//! The readiness checks read the installed plugins and their terms.
//! Rust refuses (exit 64, Python runs it) when:
//! - a value could print or compare differently (a non-text `ladder` or
//!   `target_level`, a non-text level, a level Python's `repr` quotes
//!   differently, a settings file that is not a map);
//! - a symlink sits in a job-hunt folder (Python's `rglob` walk differs);
//! - an earlier run page reads differently natively (`unowned::summaries`),
//!   or the clock or zone could differ from Python's;
//! - stdout may not be UTF-8 for non-ASCII output.
use super::machine_facts;
use super::unowned::{
    canon_int, emit_fields, html_esc, json_int, ok, reports_folder, review_clock_ok, shown_root,
    summaries, PAGE_CSS,
};
use super::Ctx;
use crate::args::Parsed;
use crate::registry::Json;
use crate::Outcome;
use careerbrew_setup::serde_json::{json, Value};
use careerbrew_setup::value;
use careerbrew_vault::canon::Canon;

/// The route keys this module serves. Each one must be routed `native` in
/// `config/native-routes.txt` and have a parity case in
/// `crates/cbcli/tests/step_rust28c_ready.rs`.
pub const COMMANDS: &[&str] = &["machine.ready"];

/// This module's entry in `super::STEPS`, collected by `build.rs`.
pub const STEP: super::Step = super::Step {
    id: "rust-28c_ready",
    commands: COMMANDS,
    run,
};

/// Runs one of `COMMANDS`; None refuses (exit 64) and Python runs it.
pub fn run(name: &str, _args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    if name != "machine.ready" {
        return None;
    }
    machine_ready(ctx)
}

const KEEP_PER_RUN: usize = 20;

/// `report._clean`: whitespace folded, redacted, cut to 300 characters.
fn clean_text(text: &str, terms: &[String]) -> Json {
    // Python's `str.split()`: its whitespace, not only the ASCII one.
    let joined = text
        .split(careerbrew_policy::text::is_space)
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let red = careerbrew_policy::outputs::redact(&joined, terms);
    Json::Str(red.chars().take(300).collect())
}

const AGAIN: &str = "careerbrew machine ready";
const TITLE: &str = "Corporate readiness";

/// Python's `repr` of a list of plain strings, or None when a string needs
/// escapes `repr` would add.
fn py_list(items: &[String]) -> Option<String> {
    let mut out = Vec::new();
    for item in items {
        if item.contains('\'')
            || item.contains('\\')
            || item.chars().any(|c| !(' '..='~').contains(&c))
        {
            return None;
        }
        out.push(format!("'{item}'"));
    }
    Some(format!("[{}]", out.join(", ")))
}

/// `settings.yaml`'s `run_pages` (default on) and a `timezone` Python and
/// the crates read alike; None refuses.
pub(super) fn pages_on(settings: &Value) -> Option<bool> {
    let pages = match settings.get("run_pages") {
        None => true,
        Some(Value::Bool(on)) => *on,
        Some(_) => return None,
    };
    match settings.get("timezone") {
        None | Some(Value::Null) => {}
        Some(Value::String(name)) => {
            if !name.is_empty() && careerbrew_feed::local_zone().name() != name {
                return None;
            }
        }
        Some(_) => return None,
    }
    Some(pages)
}

/// One `report.Item` of a checks run.
struct Item {
    id: String,
    label: String,
    why: &'static str,
    command: String,
}

fn item_html(item: &Item, kind: &str) -> String {
    let mut out = format!("<li>{}", html_esc(&item.label));
    if !item.why.is_empty() {
        out.push_str(&format!(
            "<div><span class=\"muted\">Why:</span> {}</div>",
            html_esc(item.why)
        ));
    }
    if !item.command.is_empty() {
        let label = match kind {
            "done" => "Ran",
            "blockers" => "Fix",
            _ => "Run",
        };
        out.push_str(&format!(
            "<div class=\"fix\"><b>{label}:</b> <code>{}</code></div>",
            html_esc(&item.command)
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
    counts: [(&'static str, usize); 3],
    done: Vec<Item>,
    blockers: Vec<Item>,
    next: Vec<Item>,
}

/// `report.render` for a checks run (`runs._checks`).
fn page(run: &Run, when: &str, checks: &Checks) -> String {
    let title = html_esc(checks.title);
    let blocked = !run.blockers.is_empty();
    let (status, verdict) = if blocked {
        ("blocked", "Blocked: fix the blockers first")
    } else {
        ("ok", "OK: nothing blocks")
    };
    let kpis: String = run
        .counts
        .iter()
        .map(|(k, v)| format!("<li><b>{v}</b>{}</li>", html_esc(k)))
        .collect();
    let mut out = String::new();
    out.push_str("<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">");
    out.push_str(&format!(
        "<title>{title}</title><style>{PAGE_CSS}</style></head><body><main>"
    ));
    out.push_str(&format!(
        "<h1>{title}</h1><p class=\"muted small\">{} \u{b7} run <code>{}</code></p>",
        html_esc(when),
        html_esc(&run.id)
    ));
    out.push_str(&format!(
        "<p class=\"status status-{status}\" role=\"status\"><strong>Verdict:</strong> {verdict}</p>"
    ));
    out.push_str(&format!(
        "<p class=\"headline\">{}</p>",
        html_esc(&run.headline)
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
    out.push_str(&format!("<section class=\"commands\" aria-labelledby=\"h-commands\"><h2 id=\"h-commands\">Commands run</h2><ul class=\"items\"><li><code>{}</code></li></ul></section>",
        html_esc(checks.again)
    ));
    out.push_str(&format!(
        "<footer><p>Holds your own data. It stays on this machine: open it with <code>careerbrew open --report latest</code>; do not publish it.</p><p>Agents: <code>careerbrew report latest --json</code> gives the counts, ids, statuses, and commands, with no page text. careerbrew {}.</p></footer>",
        html_esc(crate::events::version())
    ));
    out.push_str("</main></body></html>");
    out
}

/// `{f: _clean(item.f) for f in fields}` with the keys sorted.
fn item_json(item: &Item, kind: &str, terms: &[String]) -> Json {
    let mut pairs = vec![("command".to_owned(), clean_text(&item.command, terms))];
    if kind == "done" {
        pairs.push(("evidence".to_owned(), clean_text("", terms)));
    }
    pairs.push(("id".to_owned(), clean_text(&item.id, terms)));
    pairs.push(("label".to_owned(), clean_text(&item.label, terms)));
    if kind == "blockers" {
        pairs.push(("why".to_owned(), clean_text(item.why, terms)));
    }
    Json::Object(pairs)
}

/// `json.dumps({**summary(r, page), "seq": seq}, indent=1, sort_keys=True)`.
fn summary(run: &Run, page: &str, seq: i64, checks: &Checks) -> String {
    let terms = checks.terms;
    let mut counts: Vec<(String, Json)> = run
        .counts
        .iter()
        .map(|(k, v)| ((*k).to_owned(), json_int(*v)))
        .collect();
    counts.sort_by(|a, b| a.0.cmp(&b.0));
    let list = |items: &[Item], kind: &str| {
        Json::Array(items.iter().map(|it| item_json(it, kind, terms)).collect())
    };
    let status = if run.blockers.is_empty() {
        "ok"
    } else {
        "blocked"
    };
    crate::render::py_dumps(&Json::Object(vec![
        ("at".into(), Json::Str(run.at.clone())),
        ("blockers".into(), list(&run.blockers, "blockers")),
        (
            "commands".into(),
            Json::Array(vec![clean_text(checks.again, terms)]),
        ),
        ("counts".into(), Json::Object(counts)),
        ("done".into(), list(&run.done, "done")),
        ("headline".into(), clean_text(&run.headline, terms)),
        ("id".into(), Json::Str(run.id.clone())),
        ("next".into(), list(&run.next, "next")),
        ("page".into(), Json::Str(page.into())),
        ("personal".into(), Json::Bool(true)),
        ("run".into(), Json::Str(checks.run.into())),
        ("seq".into(), Json::Number(seq.to_string())),
        ("status".into(), Json::Str(status.into())),
        ("title".into(), clean_text(checks.title, terms)),
    ]))
}

fn machine_ready(ctx: &Ctx) -> Option<Outcome> {
    if !review_clock_ok() {
        return None;
    }
    let context = careerbrew_vault::transfer::Context::from_env().ok()?;
    let settings = match context
        .store()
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
    let reports = reports_folder(ctx);
    // `report.all_summaries()`: earlier pages set the write number and the
    // id suffix, and the oldest pages of this run past twenty are pruned.
    let kept = if pages {
        summaries(&reports)?
    } else {
        Vec::new()
    };
    let root_text = shown_root(ctx)?;
    let facts = machine_facts::readiness(ctx)?;
    let plugins = machine_facts::plugins()?;
    let terms = machine_facts::terms_for(ctx, &plugins)?;
    let mut rows = careerbrew_setup::machine::readiness_rows(&facts);
    // The level row's fix prints the levels as Python's list `repr`.
    let levels = value::strings(facts.get("active_levels"));
    let levels_text = py_list(&levels)?;
    for row in &mut rows {
        let check = row.get("check").and_then(Value::as_str).unwrap_or("");
        if check.starts_with("target_level '") && row.get("fix").and_then(Value::as_str) != Some("")
        {
            row["fix"] = Value::String(format!(
                "set target_level with `careerbrew data edit settings.yaml` to one of {levels_text}"
            ));
        }
    }

    rows.extend(machine_facts::native_problem());

    let mut checks_rows = Vec::new();
    for row in &rows {
        checks_rows.push(CheckRow {
            ok: row.get("ok").and_then(Value::as_bool)?,
            label: row.get("check").and_then(Value::as_str)?.to_owned(),
            fix: row.get("fix").and_then(Value::as_str)?.to_owned(),
        });
    }
    let total = checks_rows.len();
    let bad = checks_rows.iter().filter(|r| !r.ok).count();
    let checks = Checks {
        run: "machine-ready",
        title: TITLE,
        again: AGAIN,
        pass: "ok  ",
        headline: format!("corporate readiness: {}/{total}", total - bad),
        terms: &terms,
        output: None,
    };
    finish_checks(ctx, &checks, &checks_rows, pages, &kept, &root_text)
        .ok()
        .flatten()
}

/// One row of a checks run: its label, whether it passed, and its fix.
pub(super) struct CheckRow {
    pub ok: bool,
    pub label: String,
    pub fix: String,
}

/// What differs between the checks runs (`runs._checks`): the run name,
/// the page title, the command to run again, the word a passed line starts
/// with, and the headline.
pub(super) struct Checks<'a> {
    pub run: &'a str,
    pub title: &'a str,
    pub again: &'a str,
    pub pass: &'a str,
    pub headline: String,
    pub terms: &'a [String],
    pub output: Option<&'a crate::checkup_output::Output>,
}

impl Checks<'_> {
    // Preserve print boundaries even when a saved reference contains newlines.
    // Defer reporting an encoding error until after the page has been saved.
    fn printed(&self, lines: &[String]) -> Option<Printed> {
        let mut stdout = String::new();
        for line in lines {
            let text = careerbrew_policy::outputs::redact(line, self.terms);
            if let Some(output) = self.output {
                match output.line(&text) {
                    Ok(line) => stdout.push_str(&line),
                    Err(error) => {
                        return Some(Printed {
                            stdout,
                            error: Some(error),
                        })
                    }
                }
            } else {
                stdout.push_str(&super::unowned::printable(text)?);
            }
            stdout.push('\n');
        }
        Some(Printed {
            stdout,
            error: None,
        })
    }
}

struct Printed {
    stdout: String,
    error: Option<String>,
}

impl Printed {
    fn finish(self, ctx: &Ctx, code: i32) -> Option<Outcome> {
        if let Some(message) = self.error {
            let mut out = super::rust14::cli_error(ctx, "checkup", "unicodeencodeerror", &message);
            out.stdout.insert_str(0, &self.stdout);
            Some(out)
        } else {
            ok(self.stdout, code)
        }
    }
}

/// The step lines (`run_say`) and `report.finish` of a checks run, given
/// `run_pages`, the earlier run pages and the shown data root.
pub(super) fn finish_checks(
    ctx: &Ctx,
    checks: &Checks,
    rows: &[CheckRow],
    pages: bool,
    kept: &[super::unowned::Summary],
    root_text: &str,
) -> std::io::Result<Option<Outcome>> {
    let reports = reports_folder(ctx);
    let mut lines: Vec<String> = Vec::new();
    let (mut done, mut blockers, mut next) = (Vec::new(), Vec::new(), Vec::new());
    for (n, row) in rows.iter().enumerate() {
        let good = row.ok;
        let check = row.label.clone();
        let fix = row.fix.clone();
        let id = format!("check-{}", n + 1);
        let mark = if good { checks.pass } else { "FAIL" };
        let mut line = format!("{mark}  {check}");
        if !fix.is_empty() {
            line.push_str("  -> ");
            line.push_str(&fix);
        }
        lines.push(line);
        if good {
            done.push(Item {
                id,
                label: check,
                why: "",
                command: String::new(),
            });
        } else {
            blockers.push(Item {
                id: id.clone(),
                label: check.clone(),
                why: "this check failed",
                command: fix.clone(),
            });
            if !fix.is_empty() {
                next.push(Item {
                    id,
                    label: format!("Fix: {check}"),
                    why: "",
                    command: fix,
                });
            }
        }
    }
    next.push(Item {
        id: "again".into(),
        label: if blockers.is_empty() {
            "Run it again next week"
        } else {
            "Run it again after the fixes"
        }
        .into(),
        why: "",
        command: checks.again.into(),
    });
    let total = rows.len();
    let bad = blockers.len();
    let headline = checks.headline.clone();
    lines.push(headline.clone());
    let code = i32::from(bad > 0);

    // Python's `paths.data_root()` keeps the folder private.
    let _ = std::fs::set_permissions(
        &ctx.root,
        std::os::unix::fs::PermissionsExt::from_mode(0o700),
    );
    if !pages {
        return Ok(checks
            .printed(&lines)
            .and_then(|text| text.finish(ctx, code)));
    }
    let now = careerbrew_feed::now();
    let at = now.format("%Y-%m-%dT%H:%M:%S%:z").to_string();
    let digits: String = at[..19].chars().filter(char::is_ascii_digit).collect();
    if digits.len() != 14 {
        return Ok(None);
    }
    let seq = 1 + kept.iter().map(|s| s.seq).max().unwrap_or(0).max(0);
    // `report._new_id`: a second page in the same second takes its seq.
    let base = format!("{}-{}-{}", checks.run, &digits[..8], &digits[8..14]);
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
    let status = if bad > 0 { "blocked" } else { "ok" };
    let Some(stdout) = checks.printed(
        &[
            format!("page: {page_path}"),
            format!(
                "{}: {status}: {headline}; {} done, {bad} blocker(s), {} next action(s); next: {} (agents: careerbrew report latest --json)",
                checks.run,
                done.len(),
                next.len(),
                next[0].command
            ),
        ],
    ) else { return Ok(None); };
    let run = Run {
        at,
        id,
        headline,
        counts: [("checks", total), ("passed", done.len()), ("failed", bad)],
        done,
        blockers,
        next,
    };
    let when = format!(
        "{} {}, {}",
        now.format("%a %b"),
        now.format("%-d"),
        now.format("%H:%M")
    );
    let html = page(&run, &when, checks);
    let data = summary(&run, &page_path, seq, checks);
    std::fs::create_dir_all(&reports)?;
    std::fs::write(reports.join(format!("{}.html", run.id)), &html)?;
    std::fs::write(reports.join(format!("{}.json", run.id)), &data)?;
    std::fs::write(reports.join("latest.html"), &html)?;
    std::fs::write(reports.join("latest.json"), &data)?;
    // `report._prune`: the new page is the newest of its run; older ones
    // past the newest twenty go.
    for old in kept
        .iter()
        .filter(|s| s.get("run").and_then(Json::as_str) == Some(checks.run))
        .skip(KEEP_PER_RUN - 1)
    {
        if let Some(old_id) = old.get("id").and_then(Json::as_str) {
            let _ = std::fs::remove_file(reports.join(format!("{old_id}.json")));
            let _ = std::fs::remove_file(reports.join(format!("{old_id}.html")));
        }
    }
    emit_fields(
        &ctx.root,
        "report.write",
        &[
            ("command", Canon::Str(checks.run.into())),
            ("status", Canon::Str(status.into())),
            ("done", canon_int(run.done.len())),
            ("blockers", canon_int(bad)),
            ("next", canon_int(run.next.len())),
        ],
    );
    Ok(stdout.finish(ctx, code))
}
