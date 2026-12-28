//! Native bare `careerbrew` start (`cli.cmd_start`, steps `rust-28h`,
//! `rust-28j` and `rust-29f`, #452), with or without the refresh, the
//! watcher and the web app.
//!
//! It serves a home that holds only what `careerbrew init` writes (each file
//! still the same text as its example, or missing; `settings.yaml` may also
//! set `serve_port`, `start_watch` and `start_web`), today's log and plan,
//! the planner's own task list (`work/tasks.yaml`, plain tasks only), the
//! watcher and web app state files, the event log and earlier run pages. The
//! owner's terms redact the summary and printed lines. The private page
//! keeps the original text. A start names the newest handoff of an earlier
//! day first. In
//! that home the promises and the stale sources are empty, the
//! inbox holds at most one open goal proposal, the example profile adds no redaction term, run pages are on, and
//! the step lines go to the page. So the run is: `cmd_init` when
//! `profile.yaml` is missing, `watch.start()`, `server.start_background()`,
//! the refresh (`watch.run_cycle`, `rust29f_refresh`) unless `--no-refresh`,
//! `daylog.save()` (`rust28c::prepare_save`), then the `runs.start` page and
//! its two lines.
//!
//! `watch.start()`: a watcher that holds `day/watch.lock` gets `state: on`
//! and a SIGUSR1; otherwise the binary writes `state: on`, starts the native
//! loop (`__day-watch`) in a new session with its output in
//! `logs/watcher.log`, waits up to 5 s for its lock, and records its pid. The
//! loop's turns may still need the checkout's Python. `server.start_background()`:
//! the first token when none is stored, then `rust28a::running_url` (reuse a
//! tracked server that answers, or start the checkout's server).
//!
//! On a terminal the sign-in link prints first, as `cmd_start` says it. The
//! start asks the one-time telemetry question itself, and after a saved yes
//! the binary sends by itself (#1835).
//!
//! Every other run returns None before its first write, and `rust28a`
//! hands it over to Python:
//! a refresh `rust29f_refresh` cannot plan, a telemetry
//! condition it cannot read for certain, any other file in the
//! data folder, an example file that was edited, another checkout, a clock
//! or an earlier run page this port could read differently, and no checkout
//! Python when a watcher or server must start.
//!
//! A broken or old state file stops the start with its fix (#1835): a web
//! app file no server can be reused from (`rust28a::cannot_start`), and a
//! watcher file that is a folder or cannot be read.
use crate::args::Parsed;
use crate::registry::Json;
use crate::steps::unowned::{
    canon_int, clean_summary, emit_fields, html_esc, json_int, printable, review_clock_ok,
    shown_root, summaries, PAGE_CSS,
};
use crate::steps::Ctx;
use crate::Outcome;
use careerbrew_vault::canon::Canon;
use careerbrew_vault::store::Store;
use careerbrew_vault::transfer::Context;
use careerbrew_web::token;
use std::fs::{OpenOptions, TryLockError};
use std::path::{Path, PathBuf};
use std::time::Duration;

#[path = "rust29f_refresh.rs"]
mod refresh;
pub(in crate::steps) use refresh::evidence_source;

#[path = "watch_loop.rs"]
mod watch_loop;
pub use watch_loop::{run_watcher, watch_turn_with_notifier};
pub(in super::super) use watch_loop::{watch_on, watch_once};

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
    let dir = careerbrew_vault::checkout::program().join("profile/examples");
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
    /// What the JSON summary redacts. The page keeps the raw text.
    terms: Vec<String>,
    /// Tomorrow's date and the saved log's blockers, for the text lines.
    today: (String, usize),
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
fn item_json(it: &Item, kind: &str, terms: &[String]) -> Json {
    let clean = |text: &str| clean_summary(text, terms);
    let mut pairs = vec![("command".to_owned(), clean(&it.command))];
    if kind == "done" {
        pairs.push(("evidence".to_owned(), clean(&it.evidence)));
    }
    pairs.push(("id".to_owned(), clean(&it.id)));
    pairs.push(("label".to_owned(), clean(&it.label)));
    if kind == "blockers" {
        pairs.push(("why".to_owned(), clean(&it.why)));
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
        Json::Array(
            items
                .iter()
                .map(|it| item_json(it, kind, &run.terms))
                .collect(),
        )
    };
    crate::render::py_dumps(&Json::Object(vec![
        ("at".into(), Json::Str(run.at.clone())),
        ("blockers".into(), list(&run.blockers, "blockers")),
        (
            "commands".into(),
            Json::Array(vec![clean_summary("careerbrew", &run.terms)]),
        ),
        ("counts".into(), Json::Object(counts)),
        ("done".into(), list(&run.done, "done")),
        ("headline".into(), clean_summary(&run.headline, &run.terms)),
        ("id".into(), Json::Str(run.id.clone())),
        ("next".into(), list(&run.next, "next")),
        ("page".into(), Json::Str(page.into())),
        ("personal".into(), Json::Bool(true)),
        ("run".into(), Json::Str(RUN.into())),
        ("seq".into(), Json::Number(seq.to_string())),
        ("status".into(), Json::Str(run.status().into())),
        ("title".into(), clean_summary(TITLE, &run.terms)),
    ]))
}

/// Each example file the home holds is still its example's text, so
/// settings read as the defaults. Returns the examples the home lacks, and
/// whether the owner changed `profile.yaml` or `sensitive-terms.txt`, which
/// add redaction terms. None refuses.
fn unedited(
    store: &Store<'_>,
    root: &Path,
    examples: &[(String, String)],
    skip_collection: bool,
    settings: impl Fn(&str) -> Option<bool>,
) -> Option<(Vec<(String, String)>, bool)> {
    let mut missing = Vec::new();
    let mut own_terms = false;
    for (rel, text) in examples {
        let path = root.join(rel);
        if std::fs::symlink_metadata(&path).is_err() {
            missing.push((rel.clone(), text.clone()));
            continue;
        }
        // The cycle checks mail only when due. The planner checks its calendar.
        if matches!(rel.as_str(), "mail.yaml" | "day/calendars.yaml")
            || (skip_collection && rel == "work/sources.yaml")
        {
            continue;
        }
        let held = store.read_text(&path, None, false).ok()?;
        if held.as_deref() == Some(text.as_str()) {
            continue;
        }
        // The owner's profile and term list only add redaction terms.
        if rel == "profile.yaml" || rel == "sensitive-terms.txt" {
            own_terms = true;
            continue;
        }
        let supported = match rel.as_str() {
            "settings.yaml" => settings(text)?,
            "work/sources.yaml" => supported_sources(held.as_deref()?),
            _ => false,
        };
        if !supported {
            return None;
        }
    }
    Some((missing, own_terms))
}

/// The collector validates the settings before running any tools.
fn supported_sources(text: &str) -> bool {
    // Python ignores unregistered kinds and other top-level keys. Leave
    // source-specific validation to the collector's preflight.
    match careerbrew_vault::json_yaml::yaml_read(text) {
        Ok(Canon::Null) => true,
        Ok(saved @ Canon::Map(_)) => {
            match super::field(&saved, "sources") {
                None | Some(Canon::List(_)) => true,
                // `for s in {}` gives Python no source.
                Some(Canon::Map(pairs)) => pairs.is_empty(),
                _ => false,
            }
        }
        _ => false,
    }
}

/// The files a served home may hold besides the ones `prepare_save` knows.
fn served_extra(root: &Path, examples: &[(String, String)], rel: &str) -> bool {
    rel == ".plaintext"
        || matches!(rel, "changes/events.jsonl" | "changes/.events.jsonl.lock")
        || refresh::pivot_results(root, rel)
        || refresh::replan_file(rel)
        || rel == ".settings.yaml.lock"
        // An active job search: a start and a turn read it for a company
        // data change, which checks it first. Python also reads it for a
        // job-search goal with a switch plan, for a pace warning that
        // neither run shows.
        || rel == "jobs/search.json"
        || crate::steps::rust15::pm_history_file(rel)
        || rel == "work/update-success.json"
        || handoff_file(rel)
        || STATE_FILES.contains(&rel)
        || careerbrew_workexec::watch::is_loop_file(rel)
        || examples.iter().any(|(name, _)| name == rel)
        || report_file(rel)
        || machine_file(rel)
}

/// `machine.yaml`, which the install writes (#2488). The study blocks read the
/// role, so a mapping there serves a personal and a corporate machine. Python
/// stops on a file that is not a mapping.
fn machine_file(rel: &str) -> bool {
    rel == "machine.yaml"
        && careerbrew_setup::machine::role().is_ok()
        && careerbrew_setup::machine::info().is_ok_and(|info| info.is_object())
}

/// `day/handoff-<day>.json`.
fn handoff_file(rel: &str) -> bool {
    rel.strip_prefix("day/handoff-")
        .and_then(|name| name.strip_suffix(".json"))
        .is_some_and(|day| day.len() == 10 && careerbrew_day::iso_day(day).is_ok())
}

/// The day and item count of the newest handoff written before today.
/// None (refuse) for a handoff file Python could read another way.
fn earlier_handoff(ctx: &Ctx, store: &Store<'_>) -> Option<Option<(String, usize)>> {
    let wall = crate::steps::rust28c::wall_now(ctx)?;
    let today = crate::steps::rust28c::wall_day(wall);
    let (day, items) = crate::steps::rust16::handoff_latest_before(store, &ctx.root, &today)?;
    Some(day.map(|day| (day, items.len())))
}

#[path = "rust28a_used.rs"]
mod used;

const NO_WEB_PAGES: &str = "web app: not started, because it is not built (fix: cd web && npm ci && npm run build, then careerbrew start)\n";

const OTHER_CHECKOUT: &str = "This `careerbrew` program was built from another checkout, so run `scripts/build-native.sh` and `scripts/install-launcher.sh` in this checkout and run `careerbrew start` again.";

/// Serves the start, or None (nothing written) for `rust28a` to hand over.
pub(super) fn start(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    if !super::super::rust18::same_repo() {
        args.accept(&["no_refresh", "no_watch", "no_web"]); // Nothing starts.
        return Some(Outcome {
            stdout: format!("error: {OTHER_CHECKOUT}\n"),
            stderr: String::new(),
            code: 2,
            emit_event: false,
        });
    }
    // Python lists the handoffs by name before anything else. Only a copy
    // needs the redaction words here.
    let copy_stop = |terms: &[String]| {
        crate::steps::rust28b::day::handoff_copy_stop(&ctx.root, terms, "US-102")
    };
    if copy_stop(&[]).is_some() {
        let stop = copy_stop(&ctx.say_terms()?);
        args.accept(&["no_refresh", "no_watch", "no_web"]);
        return stop;
    }
    if !review_clock_ok() {
        return None;
    }
    let root: PathBuf = ctx.root.clone();
    let examples = examples()?;
    let vault = careerbrew_vault::transfer::Context::from_env().ok()?;
    let store = vault.store();
    if let Some(stop) = crate::steps::rust28c::startup_problem(&store, &root) {
        args.accept(&["no_refresh", "no_watch", "no_web"]);
        return Some(stop);
    }
    let problem = if args.flag("no_refresh") {
        careerbrew_web::watch_input::plugin_problem(&vault)
    } else {
        crate::steps::rust23::watch_damage::turn(ctx, &vault)
    };
    if let Some(problem) = problem {
        args.accept(&["no_refresh", "no_watch", "no_web"]);
        return Some(crate::steps::rust23::watch_damage::stop(problem));
    }
    let saved_settings = careerbrew_vault::settings::read_settings(&store).ok()?;
    // Both startup paths need a next workday. Check before prepare_save
    // can fall back to tomorrow or the refresh can start collecting.
    let no_workdays = match super::field(&saved_settings, "work_days") {
        Some(Canon::List(days)) => days.is_empty(),
        None if ctx.team_defaults_present() => matches!(
            ctx.team_layers()?.get("work_days"),
            Some((Canon::List(days), _)) if days.is_empty()
        ),
        _ => false,
    };
    if no_workdays {
        return None;
    }
    let want_watch = !args.flag("no_watch") && setting_bool(&saved_settings, "start_watch")?;
    let want_web = !args.flag("no_web") && setting_bool(&saved_settings, "start_web")?;
    let skip_collection = args.flag("no_refresh") && !want_watch;
    let (missing, own_terms) = unedited(&store, &root, &examples, skip_collection, |_| {
        watch_loop::turn_settings(&store)
    })?;
    // With run pages off a start prints each step as a text line.
    let pages = setting_bool(&saved_settings, "run_pages")?;
    if !pages {
        use crate::steps::rust23::watch_damage;
        args.accept(&["no_refresh"]);
        if let Some(problem) = careerbrew_web::watch_acts::state_problem(&vault)
            .or_else(|| watch_damage::lists(&store, &root))
            .or_else(|| want_web.then(|| watch_damage::web(&store, &root)).flatten())
        {
            return Some(watch_damage::stop(problem));
        }
    }
    // Keep the specific text-list repairs ahead of the planner's diagnostics.
    if args.flag("no_refresh") {
        use crate::steps::rust28c;
        let day = rust28c::wall_day(rust28c::wall_now(ctx)?);
        if let Some(message) = rust28c::start_damage(&store, &root, &day) {
            return Some(rust28c::damaged_stop(message));
        }
    }
    let port = match super::field(&saved_settings, "serve_port") {
        _ if !want_web => super::DEFAULT_PORT,
        None => super::DEFAULT_PORT,
        // A running server is reused even when a hand-edited preferred
        // port falls outside the range accepted by config set.
        Some(Canon::Int(n)) => i64::from(n.to_string().parse::<u16>().ok()?),
        Some(value) => super::port_number(value)?,
    };
    // Planning may create the work folder. Check a missing launcher first,
    // while allowing an already running server to answer.
    if !pages
        && want_web
        && !super::web_not_built()
        && super::background_serve_command(ctx, u16::try_from(port).ok()?).is_none()
        && web_ready(&vault, ctx, port).is_none()
    {
        return Some(crate::steps::rust23::watch_damage::stop("error: The careerbrew web server could not start (fix: run careerbrew start --no-web). Nothing was changed.".into()));
    }
    let init = std::fs::symlink_metadata(root.join("profile.yaml")).is_err();
    let reports = root.join("out").join("reports");
    let kept = summaries(&reports)?;
    let root_text = shown_root(ctx)?;
    // What `watch.start()` and `server.start_background()` will do, checked
    // before any write.
    let watch_plan = if want_watch {
        // Resolve the clock before starting the loop. Unknown machine zones use UTC.
        super::super::rust18::py_now(ctx)?;
        let Some(running) = watch_ready(&store, &root) else {
            // With run pages off too: Python fails here after some steps.
            args.accept(&["no_refresh"]); // Nothing starts.
            return stopped_watcher(ctx, &store, &root, "start");
        };
        Some(running)
    } else {
        None
    };
    // On a terminal: what `say` redacts in the link, and Python's telemetry
    // question.
    let (link_terms, asks) = if ctx.terminal() {
        let asks = match question(ctx)? {
            Ok(asks) => asks,
            Err(message) => return Some(super::super::rust05::settings_refusal(message)),
        };
        let terms = if want_web {
            Some(super::open_terms(ctx).ok()?)
        } else {
            None
        };
        (terms, asks)
    } else {
        (
            None,
            super::super::rust24::StartQuestion::Skip { missing: false },
        )
    };
    // Planning reads promotion evidence, which can create the work folder.
    // Check the settings rewrite first. A home in daily use uses `used::start`.
    let extra = |rel: &str| served_extra(&root, &examples, rel);
    let calendar = crate::steps::rust28c::watch_source(&store, &root, "calendar")?;
    let calendar_error = calendar.failure();
    // A subscription needs the work turn. Preflight checks the source here.
    // The first read follows the startup commit in used::start.
    let saved = if calendar_error.is_none()
        && !matches!(calendar, crate::steps::rust28c::WatchSource::Linked)
    {
        super::super::rust28c::prepare_save(ctx, false, &extra)
    } else {
        None
    };
    let handoff = earlier_handoff(ctx, &store)?;
    let text = if pages {
        None
    } else {
        let show = ctx.business_visibility()?;
        // Python's `say` redacts every line. The terms are read before the
        // first write.
        let terms = super::open_terms(ctx).ok()?;
        // Every list the text prints must be readable before the first write.
        // The read leaves the clock as the watcher's turn finds it.
        let stops = args.flag("no_refresh");
        crate::steps::rust16::keeping_clock(|| {
            text_lists(ctx, &vault, &root, (show, &terms), stops, false)
        })?;
        Some((show, terms))
    };
    let mut ready = Ready {
        calendar_error,
        text,
        no_refresh: args.flag("no_refresh"),
        handoff,
        root: root.clone(),
        init,
        missing,
        watch_plan,
        web: want_web,
        no_web_pages: false,
        port,
        shown_port: match super::field(&saved_settings, "serve_port") {
            Some(Canon::Str(text)) => text.clone(),
            _ => port.to_string(),
        },
        link_terms,
        asks,
        reports,
        kept,
        root_text,
    };
    let no_refresh = args.flag("no_refresh");
    let plain = saved.and_then(|saved| {
        let mut cycle = if no_refresh {
            None
        } else {
            // The watcher checks the kept work records before its turn; this
            // start does not, so a configured source would be skipped.
            if refresh::keeps_work_records(&root)
                || matches!(
                    crate::steps::rust28c::watch_source(&store, &root, "mail"),
                    Some(crate::steps::rust28c::WatchSource::Mail)
                )
            {
                return None;
            }
            // The meetings that ended are results, and this start's log
            // leaves results out.
            if calendar_error.is_none() && careerbrew_day::meetings::any_configured(&store, &root)?
            {
                return None;
            }
            let watching = ready.watch_plan.is_some();
            Some(refresh::plan(ctx, &store, &vault, watching)?)
        };
        let goal = match cycle.as_mut() {
            Some(plan) => plan.page_goal(&store, &root)?,
            None => refresh::stored_goal(&store, &root)?,
        };
        Some((saved, cycle, goal))
    });
    let Some((saved, cycle, goal)) = plain else {
        return used::start(args, ctx, &vault, &mut ready, &examples, no_refresh);
    };
    let proposals = usize::from(goal.is_some());

    // `runs.start`.
    let tomorrow = saved.tomorrow().to_owned();
    let planned = saved.planned();
    let overdue = saved.overdue();
    let (mut done, watch_at) = opening_steps(&ready);
    if cycle.is_some() {
        // The count is known after the cycle's writes.
        done.push(Item::new(
            "refresh",
            "Refreshed your sources",
            "careerbrew day watch once",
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
    let mut next: Vec<Item> = goal.into_iter().collect();
    next.push(Item::new(
        "day-next",
        "See what to work on right now, and why",
        "careerbrew day next",
    ));
    let headline = format!(
        "for you: {proposals} proposal(s), 0 question(s); 0 task(s) done today, {planned} planned for {tomorrow}"
    );
    let headline_words = format!(
        "for you: {proposals} proposal(s), 0 question(s); 0 task(s) done today, {planned} planned for {}",
        words(&tomorrow)?
    );

    let stamp = stamp(&ready)?;
    // Python redacts every field of the summary and every line it says.
    let terms = if own_terms {
        super::open_terms(ctx).ok()?
    } else {
        Vec::new()
    };
    let mut run = Run {
        at: stamp.at.clone(),
        id: stamp.id.clone(),
        headline,
        headline_words,
        counts: vec![
            ("done_today", 0),
            ("planned", planned),
            ("overdue", blockers.len()),
            ("proposals", proposals),
            ("questions", 0),
            ("stale_sources", 0),
        ],
        done,
        blockers,
        next,
        terms: terms.clone(),
        today: (tomorrow.clone(), overdue.len()),
    };
    let stdout = stdout_line(&run, &stamp.page_path)?;
    if let Err(ended) = web_step(args, ctx, &vault, &mut ready) {
        return ended;
    }
    let mut stdout = stdout;
    if !ready.web {
        run.done.retain(|item| item.id != "web");
        // The line counts the steps.
        let Some(line) = stdout_line(&run, &stamp.page_path) else {
            return crash(ctx, "report");
        };
        stdout = line;
    }

    // The writes, in Python's order: `cmd_init`, `watch.start()`,
    // `server.start_background()`, `daylog.save()`, the page. `cmd_init`
    // runs only when `profile.yaml` is missing. From here on a failure never
    // returns None: a hand-over would run the start a second time on a
    // half-changed home, so it ends the run as Python's crash does.
    let link = match begin(ctx, &vault, &store, &ready, &mut run, watch_at) {
        Ok(link) => link,
        Err(ended) => return ended,
    };
    // The line counts the steps and blockers, which the watcher can move.
    if run.blockers.iter().any(|item| item.id == "watch") {
        let Some(line) = stdout_line(&run, &stamp.page_path) else {
            return crash(ctx, "report");
        };
        stdout = line;
    }
    if let Some(plan) = &cycle {
        let stats = match plan.run(ctx, &store, &extra) {
            Ok(stats) => stats,
            Err(step) => return crash(ctx, step),
        };
        for item in run.done.iter_mut().filter(|item| item.id == "refresh") {
            item.evidence = format!("{} new item(s)", stats.added);
        }
    }
    // After a refresh the log is saved again from the home as it is now
    // (the plan the rebuild kept, its events).
    let wrote = match &cycle {
        None => saved.write(ctx),
        Some(_) => super::super::rust28c::prepare_save(ctx, false, &|rel| {
            rel == careerbrew_day::meetings::FILE || extra(rel)
        })
        .and_then(|again| again.write(ctx)),
    };
    if wrote.is_none() {
        return crash(ctx, "day-log");
    }
    publish(ctx, &ready, &run, &stamp, link, stdout)
}

/// What a start found before it writes: both paths share it.
struct Ready {
    calendar_error: Option<&'static str>,
    /// Run pages are off: whether the text lines show the business texts,
    /// and the terms each line is redacted with.
    text: Option<(bool, Vec<String>)>,
    no_refresh: bool,
    handoff: Option<(String, usize)>,
    root: PathBuf,
    init: bool,
    missing: Vec<(String, String)>,
    /// The watcher to start, and whether one runs.
    watch_plan: Option<bool>,
    web: bool,
    no_web_pages: bool,
    port: i64,
    shown_port: String,
    link_terms: Option<Vec<String>>,
    asks: super::super::rust24::StartQuestion,
    reports: PathBuf,
    kept: Vec<crate::steps::unowned::Summary>,
    root_text: String,
}

/// `server.start_background()`'s checks, with `ready.web` set to whether
/// the owner wants the web app. Call it after every check that can hand the
/// start to Python: it pings a tracked server. Err ends the start.
fn web_step(
    args: &Parsed,
    ctx: &Ctx,
    vault: &careerbrew_vault::transfer::Context,
    ready: &mut Ready,
) -> Result<(), Option<Outcome>> {
    if !ready.web || web_ready(vault, ctx, ready.port).is_some() {
        return Ok(());
    }
    ready.web = false;
    // The rest of the start still runs.
    if super::web_not_built() {
        ready.no_web_pages = true;
        return Ok(());
    }
    args.accept(&["no_refresh"]); // Nothing starts.
    Err(super::cannot_start(ctx))
}

/// The run page's name, write number and times (`report.write`).
struct Stamp {
    at: String,
    id: String,
    seq: i64,
    page_path: String,
    when: String,
}

fn stamp(ready: &Ready) -> Option<Stamp> {
    let now = careerbrew_feed::now();
    let at = now.format("%Y-%m-%dT%H:%M:%S%:z").to_string();
    let digits: String = at.get(..19)?.chars().filter(char::is_ascii_digit).collect();
    if digits.len() != 14 {
        return None;
    }
    let seq = 1 + ready.kept.iter().map(|s| s.seq).max().unwrap_or(0).max(0);
    let base = format!("{RUN}-{}-{}", &digits[..8], &digits[8..14]);
    let prefix = format!("{base}-");
    let same = ready.kept.iter().any(|s| {
        s.get("id")
            .and_then(Json::as_str)
            .is_some_and(|id| id == base || id.starts_with(&prefix))
    });
    let id = if same || ready.reports.join(format!("{base}.html")).exists() {
        format!("{base}-{seq}")
    } else {
        base
    };
    let page_path = format!("{}/out/reports/{id}.html", ready.root_text);
    let when = format!(
        "{} {}, {}",
        now.format("%a %b"),
        now.format("%-d"),
        now.format("%H:%M")
    );
    Some(Stamp {
        at,
        id,
        seq,
        page_path,
        when,
    })
}

/// `cmd_start`'s first steps, and where the watcher's step sits.
fn opening_steps(ready: &Ready) -> (Vec<Item>, usize) {
    let mut done = Vec::new();
    // First: what the last session left for this one (#210).
    if let Some((day, count)) = &ready.handoff {
        done.push(Item::new(
            "handoff",
            &format!("Handoff from {day}: {count} item(s) to verify live"),
            "careerbrew day handoff show",
        ));
    }
    if ready.init {
        done.push(Item::new(
            "init",
            "Created the data folder from the examples",
            "careerbrew init",
        ));
    }
    // `watch.start()` then `server.start_background()`, as `cmd_start` adds
    // their steps; the watcher's state is read back after the write.
    let watch_at = done.len();
    if ready.watch_plan.is_some() {
        let mut item = Item::new("watch", "Day watcher on", "careerbrew day watch status");
        item.evidence = "state on".into();
        done.push(item);
    }
    if ready.web {
        let mut item = Item::new("web", "Web app running", "careerbrew open");
        item.evidence = format!(
            "http://127.0.0.1:{}/ (local only, token-guarded)",
            ready.shown_port
        );
        done.push(item);
    }
    (done, watch_at)
}

fn stdout_line(run: &Run, page_path: &str) -> Option<String> {
    printable(format!(
        "page: {page_path}\n{RUN}: {}: {}; {} done, {} blocker(s), {} next action(s); next: {} (agents: careerbrew report latest --json)\n",
        run.status(),
        run.headline,
        run.done.len(),
        run.blockers.len(),
        run.next.len(),
        run.next.first()?.command
    ))
}

/// The lines Python prints before it starts the web app, in its order: the
/// earlier handoff, what `cmd_init` says and the watcher.
fn early_lines(ready: &Ready, run: &Run) -> String {
    let mut out = String::new();
    if let Some((day, items)) = &ready.handoff {
        out.push_str(&format!("handoff from {day}: {items} item(s); verify each one live before acting (careerbrew day handoff show)\n"));
    }
    if ready.init {
        let mut created: Vec<&str> = ready.missing.iter().map(|(rel, _)| rel.as_str()).collect();
        created.sort_by_key(|rel| rel.split('/').collect::<Vec<_>>());
        let list = if created.is_empty() {
            "none (all present)".to_owned()
        } else {
            created.join(", ")
        };
        out.push_str(&format!(
            "data root: {}\ncreated {} file(s): {list}\nnext: `careerbrew data edit profile.yaml`, then `careerbrew ops install` to scan and evaluate jobs with career-ops\n",
            ready.root_text,
            created.len()
        ));
    }
    if let Some(state) = run
        .done
        .iter()
        .find(|item| item.id == "watch")
        .and_then(|item| item.evidence.strip_prefix("state "))
    {
        out.push_str(&format!("day watcher: {state} (it updates your log on every new change; `careerbrew day watch off` stops it)\n"));
    }
    out
}

/// `cmd_init`, `watch.start()` and `server.start_background()`: the line
/// that goes above the answer, or how the run ended.
fn begin(
    ctx: &Ctx,
    vault: &careerbrew_vault::transfer::Context,
    store: &Store<'_>,
    ready: &Ready,
    run: &mut Run,
    watch_at: usize,
) -> Result<String, Option<Outcome>> {
    let root = ready.root.as_path();
    if ready.init {
        for (rel, text) in &ready.missing {
            if store.write_text(&root.join(rel), text).is_err() {
                return Err(crash(ctx, "init"));
            }
        }
    }
    let _ = std::fs::create_dir_all(root);
    let _ = std::fs::set_permissions(root, std::os::unix::fs::PermissionsExt::from_mode(0o700));
    if let Some(running) = ready.watch_plan {
        match retire_python_watcher(store, root, running) {
            Ok(running) => {
                let Some(state) = watch_start(store, root, running) else {
                    return Err(crash(ctx, "watch"));
                };
                run.done[watch_at].evidence = format!("state {state}");
            }
            // The watcher is not on: the step is a blocker, not a done step.
            Err(pid) => {
                let mut item = run.done.remove(watch_at);
                item.label = "Day watcher not on yet".into();
                item.evidence.clear();
                item.why = stuck_watcher(pid);
                item.command = "careerbrew day watch on".into();
                run.blockers.push(item);
            }
        }
    }
    let mut link = String::new();
    if ready.no_web_pages {
        link.push_str(NO_WEB_PAGES);
        if let Some(why) = super::broken_web_file(vault, root) {
            link.push_str(&format!("web app: {why}\n"));
        }
    }
    // The first token is written under `day/web.lock`, by the start itself.
    if ready.web {
        match super::start_url(ctx, ready.port) {
            Ok((_, url)) => {
                if let Some(terms) = &ready.link_terms {
                    let line = format!("web app: {url}");
                    link = careerbrew_policy::outputs::redact(&line, terms) + "\n";
                }
            }
            // Python's RuntimeError: the server it started did not answer,
            // or another program holds the port.
            Err(Some(why)) => {
                let mut ended = cli_error(ctx, &why);
                // With pages off Python has printed its first lines by now.
                if let (Some((_, terms)), Some(out)) = (&ready.text, ended.as_mut()) {
                    let printed = crate::say_lines(&early_lines(ready, run), terms);
                    out.stdout.insert_str(0, &printed);
                }
                return Err(ended);
            }
            Err(None) => return Err(crash(ctx, "web")),
        }
    }
    Ok(link)
}

/// Where Python's text start fails on a file it cannot read.
struct ListStop {
    /// The last line, with no newline.
    line: String,
    /// The error class of Python's `cli.error` row.
    event: &'static str,
    /// Python fails in `runs.start`, after every line of the text.
    late: bool,
}

const BAD_WATCH_STATE: &str =
    "error: day/watch.json cannot be read, so delete day/watch.json and try again.";

/// What the text of a start reads after its writes: the getting started
/// line, then `_say_inbox(limit=5)` and `_say_stale_sources()`. `stops` is
/// true with `--no-refresh`, where a bad list stops the run as it stops
/// Python's. A refresh reads and rewrites those files first, so it is not
/// served.
fn text_lists(
    ctx: &Ctx,
    vault: &careerbrew_vault::transfer::Context,
    root: &Path,
    (show, terms): (bool, &[String]),
    stops: bool,
    write: bool,
) -> Option<(String, String, Option<ListStop>)> {
    use careerbrew_day::inbox::{self, cstr};
    use serde_json::Value;
    let view = if write {
        careerbrew_web::work_views::get(vault, "/api/checklist")
    } else {
        careerbrew_web::work_views::checklist_unwritten(vault).map(Ok)
    };
    let Some(Ok(view)) = view else {
        // The checklist reads the watcher state.
        let store = vault.store();
        if !(stops && state_stops_python(&store, root)) {
            return None;
        }
        let json = store.read_json(&root.join("day/watch.json"), Canon::Null, false);
        let stop = ListStop {
            line: BAD_WATCH_STATE.to_owned(),
            event: if json.is_ok() {
                "attributeerror"
            } else {
                "jsondecodeerror"
            },
            late: false,
        };
        return Some((String::new(), String::new(), Some(stop)));
    };
    let view: Value = serde_json::from_str(&careerbrew_web::json::dumps(&view)).ok()?;
    let (done, total) = (view["done"].as_i64()?, view["total"].as_i64()?);
    let first = if view["show"].as_bool()? {
        careerbrew_policy::outputs::redact(
            &format!("getting started: {done} of {total} first steps done (careerbrew checklist)"),
            terms,
        ) + "\n"
    } else {
        String::new()
    };
    let (_, now) = crate::steps::rust16::inbox_now(root)?;
    let Canon::Map(parts) = inbox::view(&vault.store(), root, now).ok()? else {
        return None;
    };
    let list = |name: &str| match parts.iter().find(|(k, _)| *k == key(name)) {
        Some((_, Canon::List(rows))) => Some(rows.as_slice()),
        _ => None,
    };
    let (open, groups, expired) = (list("inbox")?, list("groups")?, list("expired")?);
    use crate::steps::rust14::get;
    // As `inbox_lines` reads each row.
    open.iter()
        .try_for_each(|item| cstr(item, "id").map(drop))?;
    let stop = |late| ListStop {
        line: "error: 'kind'".to_owned(),
        event: "keyerror",
        late,
    };
    // `_say_inbox` reads the kind of each row it lists when the business texts
    // are hidden.
    let cut = open
        .iter()
        .enumerate()
        .filter(|(_, item)| cstr(item, "group").is_none_or(str::is_empty))
        .take(5)
        .find(|(_, item)| !show && get(item, "kind").is_none());
    if let Some((at, _)) = cut {
        if !stops {
            return None;
        }
        let rows = &open[..at];
        let lines = super::super::rust13::inbox_lines(rows, groups, None, show, terms, 5)?;
        return Some((first, lines, Some(stop(false))));
    }
    let mut lines = super::super::rust13::inbox_lines(open, groups, None, show, terms, 5)?;
    // `runs.start` reads the kind of every open question. A terminal asks its
    // telemetry question first, so it is not served there.
    let unnamed = open
        .iter()
        .any(|item| cstr(item, "type") == Some("question") && get(item, "kind").is_none());
    let late = (unnamed && stops && !ctx.terminal()).then(|| stop(true));
    if !expired.is_empty() {
        lines.push_str(&crate::steps::say_text(
            &format!(
                "done elsewhere: {} suggestion(s) hidden because their source shows them done (careerbrew day reopen <id> brings one back)",
                expired.len()
            ),
            terms,
        ));
    }
    let projects = vault
        .store()
        .read_yaml(&root.join("work/projects.yaml"), Canon::Null, true)
        .ok()?;
    let stale = super::super::rust28c::daylog::stale_warnings(
        ctx,
        Some(&projects).filter(|file| **file != Canon::Null),
        careerbrew_teacher::now_local(root),
        terms,
    )?;
    lines.push_str(&stale);
    Some((first, lines, late))
}

/// `cmd_start` with run pages off: each step's line, up to the telemetry
/// question.
fn text_steps(
    ctx: &Ctx,
    ready: &Ready,
    run: &Run,
    link: &str,
    (show, terms): &(bool, Vec<String>),
) -> Option<(String, Option<ListStop>)> {
    let mut out = String::new();
    let count = |name: &str| run.counts.iter().find(|(k, _)| *k == name).map(|(_, n)| *n);
    out.push_str(&early_lines(ready, run));
    out.push_str(link);
    // A terminal has the link with its token above.
    if ready.web && ready.link_terms.is_none() {
        out.push_str(&format!(
            "web app: http://127.0.0.1:{}/ (the link with its token prints in your terminal)\n",
            ready.shown_port
        ));
    }
    if let Some(item) = run.done.iter().find(|item| item.id == "refresh") {
        out.push_str(&format!("refreshed: {} from your sources\n", item.evidence));
    }
    let (tomorrow, blockers) = &run.today;
    out.push_str(&format!(
        "today: {} done, {} planned for {tomorrow}, {blockers} blocker(s)\nfor you: {} proposal(s), {} question(s)\n",
        count("done_today")?,
        count("planned")?,
        count("proposals")?,
        count("questions")?
    ));
    if let Some(item) = run.done.iter().find(|item| item.id == "promises") {
        out.push_str(&format!(
            "promises you made: {} (careerbrew work promise list)\n",
            item.evidence
        ));
    }
    let vault = careerbrew_vault::transfer::Context::from_env().ok()?;
    let stops = ready.no_refresh;
    let (first, lists, stop) = text_lists(ctx, &vault, &ready.root, (*show, terms), stops, true)?;
    // The lists are redacted by their own `say` calls.
    let mut out = crate::say_lines(&out, terms);
    out.push_str(&first);
    out.push_str(&lists);
    Some((out, stop))
}

const CHANGE_A_DEFAULT: &str =
    "change a default: careerbrew config set <key> <value> (see: careerbrew config)\n";

/// The run page, the telemetry question and the answer.
fn publish(
    ctx: &Ctx,
    ready: &Ready,
    run: &Run,
    stamp: &Stamp,
    link: String,
    stdout: String,
) -> Option<Outcome> {
    // Python's `say` redacts every line it prints.
    let (mut link, stdout) = if let Some(text) = &ready.text {
        // `report.write` writes no page, so only the lines are left. They
        // hold the link and are redacted once, as a whole.
        let Some((mut lines, stop)) = text_steps(ctx, ready, run, &link, text) else {
            return crash(ctx, "report");
        };
        if let Some(stop) = stop {
            if stop.late {
                lines.push_str(&crate::say_lines(CHANGE_A_DEFAULT, &text.1));
            }
            return list_failure(ctx, lines, &stop);
        }
        (lines, crate::say_lines(CHANGE_A_DEFAULT, &text.1))
    } else {
        (
            crate::say_lines(&link, &run.terms),
            crate::say_lines(&stdout, &run.terms),
        )
    };
    let html = page(run, &stamp.when);
    let data = summary(run, &stamp.page_path, stamp.seq);
    let pages = [
        (format!("{}.html", run.id), &html),
        (format!("{}.json", run.id), &data),
        ("latest.html".to_owned(), &html),
        ("latest.json".to_owned(), &data),
    ];
    let paged = ready.text.is_none();
    if paged
        && (std::fs::create_dir_all(&ready.reports).is_err()
            || pages
                .iter()
                .any(|(name, text)| std::fs::write(ready.reports.join(name), text).is_err()))
    {
        return crash(ctx, "report");
    }
    for old in ready
        .kept
        .iter()
        .filter(|s| s.get("run").and_then(Json::as_str) == Some(RUN))
        .skip(KEEP_PER_RUN - 1)
        .filter(|_| paged)
    {
        if let Some(old_id) = old.get("id").and_then(Json::as_str) {
            let _ = std::fs::remove_file(ready.reports.join(format!("{old_id}.json")));
            let _ = std::fs::remove_file(ready.reports.join(format!("{old_id}.html")));
        }
    }
    match ready.asks {
        // Python's `key()` reports the Keychain secret it did not find.
        super::super::rust24::StartQuestion::Skip { missing: true } => {
            super::super::rust24::emit(ctx, "secret.missing", &[("source_kind", "keychain")]);
        }
        super::super::rust24::StartQuestion::Skip { missing: false } => {}
        // The link is on screen before the question, as in Python.
        super::super::rust24::StartQuestion::Ask => {
            print!("{link}");
            link.clear();
            let _ = std::io::Write::flush(&mut std::io::stdout());
            super::super::rust24::ask_on_start(ctx);
        }
        super::super::rust24::StartQuestion::Stamp => super::super::rust24::stamp_on_start(ctx),
    }
    if paged {
        emit_fields(
            &ready.root,
            "report.write",
            &[
                ("command", Canon::Str(RUN.into())),
                ("status", Canon::Str(run.status().into())),
                ("done", canon_int(run.done.len())),
                ("blockers", canon_int(run.blockers.len())),
                ("next", canon_int(run.next.len())),
            ],
        );
    }
    Some(Outcome {
        stdout: link + &stdout,
        stderr: String::new(),
        code: 0,
        emit_event: true,
    })
}

/// Python's lines up to the bad file, then its failure. No page, question or
/// `cli.run` row follows.
fn list_failure(ctx: &Ctx, lines: String, stop: &ListStop) -> Option<Outcome> {
    emit_fields(
        &ctx.root,
        "cli.error",
        &[
            ("command", key(RUN)),
            ("error", key(stop.event)),
            ("via", key(ctx.env.caps.via)),
        ],
    );
    Some(Outcome {
        stdout: format!("{lines}{}\n", stop.line),
        stderr: String::new(),
        code: 2,
        emit_event: false,
    })
}

/// Python asks only when stdin, stdout and stderr are all terminals.
fn question(ctx: &Ctx) -> Option<Result<super::super::rust24::StartQuestion, String>> {
    use std::io::IsTerminal;
    if !(std::io::stdin().is_terminal() && std::io::stderr().is_terminal()) {
        return Some(Ok(super::super::rust24::StartQuestion::Skip {
            missing: false,
        }));
    }
    super::super::rust24::start_question(ctx)
}

/// The watcher and web app state files a served home may hold.
const STATE_FILES: &[&str] = &[
    "day/watch.json",
    "day/watch.lock",
    "day/watch.state.lock",
    "day/web.json",
    "day/web.lock",
    "day/web-token.json",
    "telemetry.json",
    "telemetry.lock",
    "telemetry-ask.lock",
];

/// `watch.start()` waits 50 times 0.1 s for a new watcher's lock.
const WATCH_WAIT_TRIES: u32 = 50;

/// `config.get(name)` for `start_watch` and `start_web` (default True).
fn setting_bool(saved: &Canon, name: &str) -> Option<bool> {
    match super::field(saved, name) {
        None => Some(true),
        Some(Canon::Bool(on)) => Some(*on),
        Some(_) => None,
    }
}

fn key(name: &str) -> Canon {
    Canon::Str(name.into())
}

fn set_pair(pairs: &mut Vec<(Canon, Canon)>, name: &str, value: Canon) {
    let wanted = key(name);
    if let Some(slot) = pairs.iter_mut().find(|(k, _)| *k == wanted) {
        slot.1 = value;
    } else {
        pairs.push((wanted, value));
    }
}

fn get_pair<'a>(pairs: &'a [(Canon, Canon)], name: &str) -> Option<&'a Canon> {
    let wanted = key(name);
    pairs.iter().find(|(k, _)| *k == wanted).map(|(_, v)| v)
}

/// `watch.read_state()`: `{"state": "off"}` for a missing or falsy file,
/// and the version 2 keys filled in. A `version` may be a number or number
/// text, which stays as saved unless the fill-in replaces it. None for a
/// shape this port does not read (a truthy value that is no map, another
/// `version`, an odd `pid`).
fn read_state(store: &Store<'_>, root: &Path) -> Option<Vec<(Canon, Canon)>> {
    let value = store
        .read_json(&root.join("day/watch.json"), Canon::Null, false)
        .ok()?;
    let mut pairs = match value {
        Canon::Null => Vec::new(),
        Canon::Map(pairs) => pairs,
        // Python reads `value or {"state": "off"}`.
        other if !careerbrew_day::inbox::truthy(&other) => Vec::new(),
        _ => return None,
    };
    if pairs.is_empty() {
        pairs.push((key("state"), key("off")));
    }
    if !pairs.iter().all(|(k, _)| matches!(k, Canon::Str(_))) {
        return None;
    }
    let version = match get_pair(&pairs, "version") {
        None => 1,
        Some(Canon::Int(n)) => n.to_string().parse::<i64>().ok()?,
        Some(Canon::Str(text)) => version_text(text)?,
        // `int()` cuts a float and reads a bool as 0 or 1.
        Some(Canon::Bool(on)) => i64::from(*on),
        Some(Canon::Float(n)) if n.is_finite() => *n as i64,
        Some(_) => return None,
    };
    if version < 2 {
        let mut out = vec![
            (key("reloads"), Canon::Int(0.into())),
            (key("cpu_history"), Canon::List(Vec::new())),
        ];
        for (k, v) in pairs {
            if let Canon::Str(name) = &k {
                set_pair(&mut out, name, v);
            }
        }
        set_pair(&mut out, "version", Canon::Int(2.into()));
        pairs = out;
    }
    Some(pairs)
}

/// `int(text)` of a saved version. Only its side of 2 matters, so a number
/// that no `i64` holds keeps its sign; Python refuses more than 4300 digits.
fn version_text(text: &str) -> Option<i64> {
    token::py_int(text).or_else(|| {
        let number = text.trim();
        let digits = number.strip_prefix(['+', '-']).unwrap_or(number);
        let long = (19..=4300).contains(&digits.len());
        (long && digits.bytes().all(|b| b.is_ascii_digit())).then(|| {
            if number.starts_with('-') {
                i64::MIN
            } else {
                i64::MAX
            }
        })
    })
}

/// `watch.running()` without creating the lock file: Some(true) when
/// another process holds `day/watch.lock`.
fn watch_running(root: &Path) -> Option<bool> {
    let path = root.join("day/watch.lock");
    let Ok(meta) = std::fs::symlink_metadata(&path) else {
        return Some(false);
    };
    if !meta.is_file() {
        return None;
    }
    let fh = OpenOptions::new().read(true).open(&path).ok()?;
    match fh.try_lock_shared() {
        Ok(()) => {
            let _ = fh.unlock();
            Some(false)
        }
        Err(TryLockError::WouldBlock) => Some(true),
        Err(TryLockError::Error(_)) => None,
    }
}

/// True where `read_state()` raises in Python: a file that does not read, a
/// truthy value that is no map, or a `version` that `int()` rejects.
fn state_stops_python(store: &Store<'_>, root: &Path) -> bool {
    let path = root.join("day/watch.json");
    let Ok(value) = store.read_json(&path, Canon::Null, false) else {
        return !only_python_reads(store, &path);
    };
    match value {
        Canon::Map(pairs) => match get_pair(&pairs, "version") {
            None | Some(Canon::Int(_) | Canon::Bool(_) | Canon::Float(_)) => false,
            Some(Canon::Str(text)) => !int_may_read(text),
            Some(_) => true,
        },
        other => careerbrew_day::inbox::truthy(&other),
    }
}

/// True for JSON that Python reads and the native reader does not: a lone
/// surrogate escape, also beside `NaN` or `Infinity`.
fn only_python_reads(store: &Store<'_>, path: &Path) -> bool {
    let Ok(Some(text)) = store.read_text(path, None, false) else {
        return false;
    };
    let plain = text
        .replace("\\ud", "\\u0")
        .replace("\\uD", "\\u0")
        .replace("NaN", "0")
        .replace("Infinity", "0");
    serde_json::from_str::<serde_json::Value>(&plain).is_ok()
}

/// False only for ASCII text that Python's `int()` rejects.
fn int_may_read(text: &str) -> bool {
    let number =
        text.trim_matches(|c: char| c.is_ascii_whitespace() || ('\x0b'..='\x1f').contains(&c));
    let digits = number.strip_prefix(['+', '-']).unwrap_or(number);
    !text.is_ascii()
        || digits
            .split('_')
            .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
}

/// Python's error for a watcher state that does not open: the wrong or no
/// key, or no permission. The file may be whole, so the advice is never to
/// delete it: that loses the history and the marks that keep a notice from
/// coming twice. `Some(None)` hands over.
fn unopened_state(
    ctx: &Ctx,
    store: &Store<'_>,
    root: &Path,
    command: &str,
) -> Option<Option<Outcome>> {
    use careerbrew_vault::atomic::StoreError;
    let path = root.join("day/watch.json");
    match store.read_json(&path, Canon::Null, false) {
        Err(StoreError::Vault | StoreError::NoKey) => {}
        Err(StoreError::Io(error)) if error.kind() == std::io::ErrorKind::PermissionDenied => {
            // Python prints the path as a `repr`.
            let plain = |shown: &&str| {
                !shown.contains(['\'', '\\']) && !shown.chars().any(char::is_control)
            };
            return Some(path.to_str().filter(plain).and_then(|shown| {
                let message = format!("[Errno 13] Permission denied: '{shown}'");
                ctx.python_error(command, "permissionerror", &message)
            }));
        }
        _ => return None,
    }
    let Ok(vault) = careerbrew_vault::transfer::Context::from_env() else {
        return Some(None);
    };
    let key = vault.key_file.display();
    let message = if vault.key_file.is_file() {
        format!("cannot decrypt a data file: the key at {key} is not the one it was written with (fix: restore the key from your password manager)")
    } else {
        format!("the key at {key} is missing but data files are encrypted (fix: restore the key from your password manager)")
    };
    Some(ctx.python_error(command, "vaulterror", &message))
}

/// The fix for a watcher file that stops `watch_ready`; None hands over.
fn stopped_watcher(ctx: &Ctx, store: &Store<'_>, root: &Path, command: &str) -> Option<Outcome> {
    let lock = careerbrew_workexec::watch::LOOP_LOCK;
    let why = if root.join(lock).is_dir() {
        format!("{lock} is a folder, so delete it and try again.")
    } else if let Some(answer) = unopened_state(ctx, store, root, command) {
        return answer;
    } else if state_stops_python(store, root) {
        "day/watch.json cannot be read, so delete day/watch.json and try again.".to_owned()
    } else if root.join("day/watch.lock").is_dir() {
        "day/watch.lock is a folder, so delete it and try again.".to_owned()
    } else if state_lock_refused(root) {
        "day/watch.state.lock cannot be written, so make it writable or delete it and try again."
            .to_owned()
    } else if root.join("logs/watcher.log").is_dir() {
        "logs/watcher.log is a folder, so delete it and try again.".to_owned()
    } else {
        return None;
    };
    super::refused(&why)
}

/// True for a state lock that is there and does not open for a write.
fn state_lock_refused(root: &Path) -> bool {
    let lock = root.join("day/watch.state.lock");
    std::fs::symlink_metadata(&lock).is_ok() && OpenOptions::new().append(true).open(&lock).is_err()
}

/// `watch.start()`'s checks before the native loop starts.
fn watch_ready(store: &Store<'_>, root: &Path) -> Option<bool> {
    // Python words the refusal; nothing is written first (#1498).
    if root.join(careerbrew_workexec::watch::LOOP_LOCK).is_dir() {
        return None;
    }
    let day = root.join("day");
    if std::fs::symlink_metadata(&day).is_ok_and(|m| !m.is_dir()) {
        return None;
    }
    read_state(store, root)?;
    if state_lock_refused(root) {
        return None;
    }
    let running = watch_running(root)?;
    if !running && root.join("logs/watcher.log").is_dir() {
        return None;
    }
    Some(running)
}

/// `watch.update_state`: under `day/watch.state.lock`, merge `fields`
/// into the state and write it back; returns the new state.
fn update_state(
    store: &Store<'_>,
    root: &Path,
    fields: Vec<(&str, Canon)>,
) -> Option<Vec<(Canon, Canon)>> {
    update_state_with(store, root, |_| Some(fields))
}

/// `watch.update_state(fn)`: `fields` gets the state read under the lock,
/// so a value derived from it (the CPU history) loses no update.
fn update_state_with<'f>(
    store: &Store<'_>,
    root: &Path,
    fields: impl FnOnce(&[(Canon, Canon)]) -> Option<Vec<(&'f str, Canon)>>,
) -> Option<Vec<(Canon, Canon)>> {
    let day = root.join("day");
    std::fs::create_dir_all(&day).ok()?;
    let fh = OpenOptions::new()
        .read(true)
        .append(true)
        .create(true)
        .open(day.join("watch.state.lock"))
        .ok()?;
    fh.lock().ok()?;
    let result = read_state(store, root).and_then(|mut pairs| {
        for (name, value) in fields(&pairs)? {
            set_pair(&mut pairs, name, value);
        }
        store
            .write_json(&day.join("watch.json"), &Canon::Map(pairs.clone()))
            .ok()?;
        Some(pairs)
    });
    let _ = fh.unlock();
    result
}

#[cfg(target_os = "macos")]
const SIGUSR1: i32 = 30;
#[cfg(not(target_os = "macos"))]
const SIGUSR1: i32 = 10;

extern "C" {
    fn kill(pid: i32, sig: i32) -> i32;
    fn setsid() -> i32;
}

/// `watch._signal(SIGUSR1)`.
fn wake_watcher(root: &Path) {
    careerbrew_workexec::watch::signal_loop(root, |pid| {
        // SAFETY: kill only sends a signal; `pid` is positive, so no group.
        let _ = unsafe { kill(pid, SIGUSR1) };
    });
}

/// True for the command line of the Python day watcher.
fn is_python_watcher(command: &str) -> bool {
    let command = command.to_ascii_lowercase();
    command.contains("python")
        && (command.contains(" -m careerbrew.day.watch")
            || command.contains("careerbrew day watch run"))
}

/// A Python watcher stops working when the Python files leave (#3062), so a
/// start replaces it. Ok: whether a watcher still runs. Err: the pid of a
/// Python watcher that did not stop.
fn retire_python_watcher(store: &Store<'_>, root: &Path, running: bool) -> Result<bool, i64> {
    const SIGTERM: i32 = 15;
    if !running {
        return Ok(false);
    }
    let mut holder = None;
    careerbrew_workexec::watch::signal_loop(root, |pid| holder = Some(i64::from(pid)));
    // A watcher from before the loop lock names itself only in the state.
    let holder = holder.or_else(|| match get_pair(&read_state(store, root)?, "pid") {
        Some(Canon::Int(pid)) => pid.to_string().parse().ok(),
        _ => None,
    });
    let Some((pid, raw)) = holder.and_then(|pid| Some((pid, i32::try_from(pid).ok()?))) else {
        return Ok(true);
    };
    let command = super::process_field(pid, "command=", || {
        let text = std::fs::read_to_string(format!("/proc/{pid}/cmdline")).ok()?;
        Some(text.replace('\0', " "))
    });
    if raw <= 1 || !command.is_some_and(|command| is_python_watcher(&command)) {
        return Ok(true);
    }
    // SAFETY: kill only sends a signal; `raw` is positive, so no group.
    let _ = unsafe { kill(raw, SIGTERM) };
    // It looks for the signal between turns, about once a second.
    for _ in 0..WATCH_WAIT_TRIES * 2 {
        let mut loop_held = false;
        careerbrew_workexec::watch::signal_loop(root, |_| loop_held = true);
        if !loop_held && watch_running(root) == Some(false) {
            return Ok(false);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err(pid)
}

/// The one line for a Python watcher that did not stop.
fn stuck_watcher(pid: i64) -> String {
    format!("the old Python watcher (pid {pid}) is still stopping; run `careerbrew day watch on` again in a minute")
}

/// `state` as `cmd_start` shows it: `st.get("state", "on")`.
fn state_word(pairs: &[(Canon, Canon)]) -> String {
    match get_pair(pairs, "state") {
        Some(Canon::Str(word)) => word.clone(),
        _ => "on".into(),
    }
}

/// `watch.start()`: wake a running watcher, or start the native loop and
/// record its pid. Returns the state.
fn watch_start(store: &Store<'_>, root: &Path, running: bool) -> Option<String> {
    start_loop(store, root, running, watch_loop::loop_command(None)?)
}

/// `watch_start` with the command that runs the loop.
fn start_loop(
    store: &Store<'_>,
    root: &Path,
    running: bool,
    mut cmd: std::process::Command,
) -> Option<String> {
    use std::os::unix::process::CommandExt;
    use std::process::Stdio;
    // The log opens first: a log that cannot open refuses before the state
    // is saved.
    let log = if running {
        None
    } else {
        let logs = root.join("logs");
        std::fs::create_dir_all(&logs).ok()?;
        let file = OpenOptions::new()
            .append(true)
            .create(true)
            .open(logs.join("watcher.log"))
            .ok()?;
        Some((file.try_clone().ok()?, file))
    };
    let st = update_state(store, root, vec![("state", key("on"))])?;
    let Some((err, log)) = log else {
        wake_watcher(root);
        return Some(state_word(&st));
    };
    cmd.stdin(Stdio::null()).stdout(log).stderr(err);
    // SAFETY: setsid is async-signal-safe; it runs in the child between fork
    // and exec, as Python's `start_new_session=True` does.
    unsafe {
        cmd.pre_exec(|| {
            if setsid() == -1 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let mut child = cmd.spawn().ok()?;
    for _ in 0..WATCH_WAIT_TRIES {
        let _ = child.try_wait();
        let state = read_state(store, root)?;
        let mut announced = false;
        careerbrew_workexec::watch::signal_loop(root, |pid| {
            announced = get_pair(&state, "pid") == Some(&Canon::Int(pid.into()));
        });
        // Only the child holding the loop lock records its PID. A
        // simultaneous startup may meet that same child.
        if announced {
            return Some(state_word(&state));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    None
}

/// `server.start_background()`'s checks before any write: Some(true) when
/// the first token must be written. Startup replaces an unreadable token
/// under the web lock once it knows the server can start.
pub(super) fn web_ready(vault: &Context, ctx: &Ctx, port: i64) -> Option<bool> {
    let root = &ctx.root;
    let state = vault
        .store()
        .read_json(&root.join("day/web.json"), Canon::Null, false)
        .ok()?;
    let pairs = super::server_pairs(state)?;
    let stored = token::stored_token(vault);
    // A token here counts only while none is stored: `running_url` then
    // settles one first, as `open` does, and adopts it.
    let number = |name: &str| -> Option<i64> {
        match get_pair(&pairs, name) {
            None | Some(Canon::Null) => Some(0),
            Some(Canon::Int(n)) => n.to_string().parse::<i64>().ok(),
            Some(_) => None,
        }
    };
    let sport = u16::try_from(number("port")?).ok()?;
    let spid = number("pid")?;
    let port16 = u16::try_from(port).ok()?;
    let first = match stored {
        Some((tok, created)) => {
            if token::now(vault) >= token::expires(vault, created) {
                // The start renews it, so no ping can prove the server yet:
                // `running_url` proves it with the new token.
                if sport != 0 && spid != 0 && super::listening_pids(sport).contains(&spid) {
                    super::background_serve_command(ctx, port16)?;
                    return Some(false);
                }
            } else if sport != 0 && super::tracked_answers(sport, spid, &tok) {
                // A server an older version started is replaced, which needs
                // one that can start.
                let (kind, build) = (get_pair(&pairs, "kind"), get_pair(&pairs, "build"));
                if super::other_server(kind, build, sport, spid) {
                    super::background_serve_command(ctx, port16)?;
                }
                return Some(false);
            }
            false
        }
        None => true,
    };
    super::background_serve_command(ctx, port16)?;
    Some(first)
}

/// A write that failed after the start began writing: `cli.main` on an
/// unexpected exception (one `cli.error` row with the class, no `cli.run`
/// row, exit 1), with one short line on stderr in place of the traceback.
fn crash(ctx: &Ctx, step: &str) -> Option<Outcome> {
    emit_fields(
        &ctx.root,
        "cli.error",
        &[
            ("command", key(RUN)),
            ("error", key("oserror")),
            ("via", key(ctx.env.caps.via)),
        ],
    );
    Some(Outcome {
        stdout: String::new(),
        stderr: format!(
            "error: the start stopped at its {step} step: a file could not be written\n"
        ),
        code: 1,
        emit_event: false,
    })
}

/// `cli.main` on a RuntimeError: one `cli.error` row, `error: <message>`,
/// exit 2, and no `cli.run` row.
fn cli_error(ctx: &Ctx, message: &str) -> Option<Outcome> {
    emit_fields(
        &ctx.root,
        "cli.error",
        &[
            ("command", key(RUN)),
            ("error", key("runtimeerror")),
            ("via", key(ctx.env.caps.via)),
        ],
    );
    Some(Outcome {
        stdout: format!("error: {message}\n"),
        stderr: String::new(),
        code: 2,
        emit_event: false,
    })
}

#[cfg(test)]
mod tests {
    //! Watcher state writers racing on threads (from `test_state_concurrency.py`).
    //! Each call opens its own `day/watch.state.lock` handle, as a separate
    //! process does, so the `flock` calls really contend.
    use super::*;
    use careerbrew_vault::atomic::StoreError;

    /// Plaintext store: the key is never read.
    fn no_key(_create: bool) -> Result<String, StoreError> {
        Err(StoreError::NoKey)
    }

    fn int(pairs: &[(Canon, Canon)], name: &str) -> i64 {
        match get_pair(pairs, name) {
            Some(Canon::Int(n)) => n.to_string().parse().unwrap(),
            other => panic!("{name}: {other:?}"),
        }
    }

    /// Two writers each set their own counter 150 times while the other
    /// writes: no failed call, no lost field, and the shared `state` stays.
    #[test]
    fn concurrent_state_writers_lose_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        let store = Store::new(&root, false, &no_key);
        update_state(&store, &root, vec![("state", key("on"))]).unwrap();
        let writers: Vec<_> = ["a_count", "b_count"]
            .into_iter()
            .map(|name| {
                let root = root.clone();
                std::thread::spawn(move || {
                    let store = Store::new(&root, false, &no_key);
                    for i in 1..=150_i64 {
                        // An unlocked read next to the other writer never fails.
                        assert!(read_state(&store, &root).is_some(), "{name} read {i}");
                        let fields = vec![(name, Canon::Int(i.into()))];
                        assert!(
                            update_state(&store, &root, fields).is_some(),
                            "{name} write {i}"
                        );
                    }
                })
            })
            .collect();
        for writer in writers {
            writer.join().unwrap();
        }
        let st = read_state(&store, &root).unwrap();
        assert_eq!(int(&st, "a_count"), 150);
        assert_eq!(int(&st, "b_count"), 150);
        assert_eq!(get_pair(&st, "state"), Some(&key("on")));
    }

    /// Three writers each add 1 to `n` 100 times from the value read under
    /// the lock: the total is exactly 300.
    #[test]
    fn update_state_is_an_atomic_read_modify_write() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        let store = Store::new(&root, false, &no_key);
        update_state(&store, &root, vec![("n", Canon::Int(0.into()))]).unwrap();
        let writers: Vec<_> = (0..3)
            .map(|_| {
                let root = root.clone();
                std::thread::spawn(move || {
                    let store = Store::new(&root, false, &no_key);
                    for _ in 0..100 {
                        let next = update_state_with(&store, &root, |pairs| {
                            Some(vec![("n", Canon::Int((int(pairs, "n") + 1).into()))])
                        });
                        assert!(next.is_some());
                    }
                })
            })
            .collect();
        for writer in writers {
            writer.join().unwrap();
        }
        assert_eq!(int(&read_state(&store, &root).unwrap(), "n"), 300);
    }
}
