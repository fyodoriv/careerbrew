//! `report.finish` (`src/careerbrew/report.py`) for a command that ends with
//! a run page: the page, its content-free summary, pruning, and the two lines
//! it prints.
//!
//! `open` reads everything a page depends on and writes nothing, so a command
//! can refuse before it writes its own records. `Pages::finish` runs after
//! them.
use super::rust18::read_map_yaml;
use super::unowned::{summaries, Summary};
use super::Ctx;
use crate::registry::Json;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const KEEP_PER_RUN: usize = 20;

#[derive(Default)]
pub(super) struct Item {
    pub label: String,
    pub id: String,
    pub evidence: String,
    pub why: String,
    pub command: String,
}

pub(super) struct Table {
    pub title: String,
    pub headers: Vec<String>,
    pub rows: Vec<Vec<String>>,
    /// The link of a (row, column) cell.
    pub links: BTreeMap<(usize, usize), String>,
    /// What a table with no row says.
    pub empty: String,
}

impl Table {
    pub(super) fn new(title: &str, headers: &[&str], rows: Vec<Vec<String>>) -> Table {
        Table {
            title: title.to_owned(),
            headers: headers.iter().map(|h| (*h).to_owned()).collect(),
            rows,
            links: BTreeMap::new(),
            empty: "Nothing here.".to_owned(),
        }
    }
}

/// One count, as the page shows it (`_fmt`) and as the summary spells it.
pub(super) struct Count {
    pub name: &'static str,
    pub shown: String,
    pub json: String,
}

pub(super) struct Run {
    pub run: &'static str,
    pub title: &'static str,
    pub done: Vec<Item>,
    pub blockers: Vec<Item>,
    pub next: Vec<Item>,
    pub counts: Vec<Count>,
    pub commands: &'static [&'static str],
    pub tables: Vec<Table>,
    pub headline: String,
    /// The headline with its days read as words, for the page (`_words`).
    pub page_headline: String,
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

/// What a finished run adds to the command: its stdout and the fields of the
/// `report.write` event (none when pages are off).
pub(super) struct Finished {
    pub stdout: String,
    pub event: Option<Event>,
}

pub(super) struct Event {
    pub command: &'static str,
    pub status: &'static str,
    pub done: i64,
    pub blockers: i64,
    pub next: i64,
}

pub(super) struct Pages {
    /// None with `run_pages` off: the command prints its step lines instead.
    folder: Option<PathBuf>,
}

/// Reads the `run_pages` setting and the kept pages. None refuses, also for
/// page files that `Pages::finish` could not write.
pub(super) fn open(ctx: &Ctx) -> Option<Pages> {
    if ctx.team_defaults_present() {
        return None;
    }
    open_for_any_team(ctx)
}

/// `open` for a command that a team layer cannot change: a layer holds no
/// `run_pages`, so only unreadable layers stop.
pub(super) fn open_for_any_team(ctx: &Ctx) -> Option<Pages> {
    ctx.team_layers()?;
    let settings = read_map_yaml(&ctx.root.join("settings.yaml"))?;
    if !super::rust28c_ready::pages_on(&serde_json::Value::Object(settings))? {
        return Some(Pages { folder: None });
    }
    let folder = ctx.root.join("out").join("reports");
    let out = ctx.root.join("out");
    if !writable(&out, true)
        || !writable(&folder, true)
        || !writable(&folder.join("latest.html"), false)
        || !writable(&folder.join("latest.json"), false)
    {
        return None;
    }
    summaries(&folder)?;
    Some(Pages {
        folder: Some(folder),
    })
}

/// Missing, or of the wanted kind with a write bit. A link is neither.
fn writable(path: &Path, directory: bool) -> bool {
    match path.symlink_metadata() {
        Ok(meta) => {
            let kind = if directory {
                meta.is_dir()
            } else {
                meta.is_file()
            };
            kind && !meta.permissions().readonly()
        }
        Err(error) => error.kind() == std::io::ErrorKind::NotFound,
    }
}

impl Pages {
    /// True when the page holds the step lines (`cli.run_say` is quiet).
    pub(super) fn on(&self) -> bool {
        self.folder.is_some()
    }

    pub(super) fn finish(self, run: &Run, terms: &[String]) -> Option<Finished> {
        let Some(folder) = self.folder else {
            return Some(Finished {
                stdout: String::new(),
                event: None,
            });
        };
        let now = careerbrew_feed::now();
        let at = now.to_rfc3339_opts(chrono::SecondsFormat::Secs, false);
        let when = format!(
            "{} {}, {}",
            now.format("%a %b"),
            now.format("%-d"),
            now.format("%H:%M")
        );
        let writer = LockedPage::open(&folder, run.run, &at).ok()?;
        let (id, seq) = (&writer.id, writer.seq);
        let path = folder.join(format!("{id}.html"));
        let html = render(run, id, &when);
        let data = summary_json(run, &at, id, &path.display().to_string(), seq, terms);
        writer.save(&html, &data).ok()?;
        let first = run
            .next
            .first()
            .filter(|n| !n.command.is_empty())
            .map(|n| format!("; next: {}", n.command))
            .unwrap_or_default();
        let mut stdout = super::say_text(&format!("page: {}", path.display()), terms);
        stdout.push_str(&super::say_text(
            &format!(
                "{}: {}: {}; {} done, {} blocker(s), {} next action(s){first} (agents: careerbrew report latest --json)",
                run.run,
                run.status(),
                run.headline,
                run.done.len(),
                run.blockers.len(),
                run.next.len()
            ),
            terms,
        ));
        let count = |n: usize| i64::try_from(n).unwrap_or(0);
        Some(Finished {
            stdout,
            event: Some(Event {
                command: run.run,
                status: run.status(),
                done: count(run.done.len()),
                blockers: count(run.blockers.len()),
                next: count(run.next.len()),
            }),
        })
    }
}

/// Acquire only after collecting inputs. The directory guard lives from the
/// fresh summary read through pruning and is consumed before any follow-up.
pub(crate) struct LockedPage<'a> {
    _lock: std::fs::File,
    folder: &'a Path,
    run: &'a str,
    pub(crate) kept: Vec<Summary>,
    pub(crate) id: String,
    pub(crate) seq: i64,
}

impl<'a> LockedPage<'a> {
    pub(crate) fn open(folder: &'a Path, run: &'a str, at: &str) -> std::io::Result<Self> {
        Self::open_with(folder, run, at, summaries)
    }

    pub(super) fn open_with(
        folder: &'a Path,
        run: &'a str,
        at: &str,
        read: impl FnOnce(&Path) -> Option<Vec<Summary>>,
    ) -> std::io::Result<Self> {
        let lock = careerbrew_vault::lock::acquire_parent(&folder.join("latest.json"))?;
        let kept = read(folder).ok_or(std::io::ErrorKind::InvalidData)?;
        let seq = 1 + kept.iter().map(|s| s.seq).max().unwrap_or(0).max(0);
        let id = new_id(&kept, folder, run, at, seq).ok_or(std::io::ErrorKind::InvalidData)?;
        Ok(Self {
            _lock: lock,
            folder,
            run,
            kept,
            id,
            seq,
        })
    }

    pub(crate) fn save(self, html: &str, data: &str) -> std::io::Result<()> {
        for stem in [self.id.as_str(), "latest"] {
            std::fs::write(self.folder.join(format!("{stem}.html")), html)?;
            std::fs::write(self.folder.join(format!("{stem}.json")), data)?;
        }
        prune(self.folder, &self.kept, self.run);
        Ok(())
    }
}

/// `report._prune` after the new page: `kept` holds the older ones.
pub(super) fn prune(folder: &Path, kept: &[Summary], run: &str) {
    let mine = kept
        .iter()
        .filter(|s| s.get("run").and_then(Json::as_str) == Some(run));
    for old in mine.skip(KEEP_PER_RUN - 1) {
        let Some(id) = old.get("id").and_then(Json::as_str) else {
            continue;
        };
        let _ = std::fs::remove_file(folder.join(format!("{id}.json")));
        let _ = std::fs::remove_file(folder.join(format!("{id}.html")));
    }
}

/// `report._new_id`.
pub(super) fn new_id(
    kept: &[Summary],
    folder: &Path,
    run: &str,
    at: &str,
    seq: i64,
) -> Option<String> {
    let digits: String = at.chars().take(19).filter(char::is_ascii_digit).collect();
    if digits.len() != 14 {
        return None;
    }
    let base = format!("{run}-{}-{}", &digits[..8], &digits[8..]);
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

// ---------- rendering ----------

/// `html.escape(str(x))`.
pub(super) fn esc(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#x27;")
}

/// `report._slug`.
fn slug(title: &str) -> String {
    let words: Vec<String> = title
        .to_lowercase()
        .split(|c: char| !(c.is_ascii_lowercase() || c.is_ascii_digit()))
        .filter(|part| !part.is_empty())
        .map(str::to_owned)
        .collect();
    if words.is_empty() {
        "t-table".into()
    } else {
        format!("t-{}", words.join("-"))
    }
}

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

pub(super) fn section(title: &str, kind: &str, items: &[Item], empty: &str) -> String {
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

fn table(tb: &Table) -> String {
    let id = slug(&tb.title);
    let body = if tb.rows.is_empty() {
        format!("<p class=\"empty\">{}</p>", esc(&tb.empty))
    } else {
        let head: String = tb
            .headers
            .iter()
            .map(|h| format!("<th scope=\"col\">{}</th>", esc(h)))
            .collect();
        let rows: String = tb
            .rows
            .iter()
            .enumerate()
            .map(|(row, r)| {
                let cells: String = r
                    .iter()
                    .enumerate()
                    .map(|(column, c)| cell(c, tb.links.get(&(row, column))))
                    .collect();
                format!("<tr>{cells}</tr>")
            })
            .collect();
        format!("<div class=\"tbl\"><table><thead><tr>{head}</tr></thead><tbody>{rows}</tbody></table></div>")
    };
    format!(
        "<section aria-labelledby=\"{id}\"><h2 id=\"{id}\">{} <span class=\"count\">({})</span></h2>{body}</section>",
        esc(&tb.title),
        tb.rows.len()
    )
}

/// `report._cell`: a link keeps only an http(s) address.
fn cell(text: &str, href: Option<&String>) -> String {
    match href {
        Some(href) if href.starts_with("https://") || href.starts_with("http://") => format!(
            "<td><a href=\"{}\" target=\"_blank\" rel=\"noopener\">{}</a></td>",
            esc(href),
            esc(text)
        ),
        _ => format!("<td>{}</td>", esc(text)),
    }
}

/// `report.render` of a personal run with no log and the default verdict.
fn render(run: &Run, id: &str, when: &str) -> String {
    let sections = [
        ("Blockers", "blockers", &run.blockers, "No blockers."),
        ("Next", "next", &run.next, "Nothing to do next."),
        ("Done", "done", &run.done, "Nothing finished in this run."),
    ];
    // Empty sections are left out of a page that has a table.
    let shown: Vec<_> = sections
        .into_iter()
        .filter(|(_, _, items, _)| !items.is_empty() || run.tables.is_empty())
        .collect();
    let jump = run
        .tables
        .iter()
        .map(|t| (slug(&t.title), t.title.as_str(), t.rows.len()))
        .chain(
            shown
                .iter()
                .map(|(title, kind, items, _)| (format!("h-{kind}"), *title, items.len())),
        )
        .map(|(id, title, n)| format!("<a href=\"#{}\">{} ({n})</a>", esc(&id), esc(title)))
        .collect::<Vec<_>>()
        .join(" · ");
    let verdict = if run.blockers.is_empty() {
        "OK: nothing blocks"
    } else {
        "Blocked: fix the blockers first"
    };
    let title = esc(run.title);
    let mut html = String::new();
    html.push_str("<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">");
    html.push_str(&format!(
        "<title>{title}</title><style>{}</style></head><body><main>",
        super::rust28e2::CSS
    ));
    html.push_str(&format!(
        "<h1>{title}</h1><p class=\"muted small\">{} · run <code>{}</code></p>",
        esc(when),
        esc(id)
    ));
    html.push_str(&format!(
        "<p class=\"status status-{}\" role=\"status\"><strong>Verdict:</strong> {verdict}</p>",
        run.status()
    ));
    if !run.page_headline.is_empty() {
        html.push_str(&format!(
            "<p class=\"headline\">{}</p>",
            esc(&run.page_headline)
        ));
    }
    html.push_str(&format!("<p class=\"small jump\">{jump}</p>"));
    if !run.counts.is_empty() {
        let kpis: String = run
            .counts
            .iter()
            .map(|c| {
                format!(
                    "<li><b>{}</b>{}</li>",
                    esc(&c.shown),
                    esc(&c.name.replace('_', " "))
                )
            })
            .collect();
        html.push_str(&format!("<ul class=\"kpis\">{kpis}</ul>"));
    }
    html.extend(run.tables.iter().map(table));
    html.extend(
        shown
            .iter()
            .map(|(title, kind, items, empty)| section(title, kind, items, empty)),
    );
    if !run.commands.is_empty() {
        let commands: String = run
            .commands
            .iter()
            .map(|c| format!("<li><code>{}</code></li>", esc(c)))
            .collect();
        html.push_str(&format!(
            "<section class=\"commands\" aria-labelledby=\"h-commands\"><h2 id=\"h-commands\">Commands run</h2><ul class=\"items\">{commands}</ul></section>"
        ));
    }
    html.push_str(&format!(
        "<footer><p>Holds your own data. It stays on this machine: open it with <code>careerbrew open --report latest</code>; do not publish it.</p><p>Agents: <code>careerbrew report latest --json</code> gives the counts, ids, statuses, and commands, with no page text. careerbrew {}.</p></footer>",
        esc(crate::events::version())
    ));
    html.push_str("</main></body></html>");
    html
}

// ---------- the content-free summary ----------

/// `report._clean`: `privacy.redact(" ".join(text.split()))[:300]`.
pub(super) fn clean(text: &str, terms: &[String]) -> Json {
    let joined = text
        .split(super::rust28b2_collect::py_space)
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    Json::Str(
        careerbrew_policy::outputs::redact(&joined, terms)
            .chars()
            .take(300)
            .collect(),
    )
}

pub(super) fn items(list: &[Item], fields: &[&str], terms: &[String]) -> Json {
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
                            ((*f).to_owned(), clean(value, terms))
                        })
                        .collect(),
                )
            })
            .collect(),
    )
}

/// `json.dumps({**summary(r, page), "seq": seq}, indent=1, sort_keys=True)`.
fn summary_json(run: &Run, at: &str, id: &str, path: &str, seq: i64, terms: &[String]) -> String {
    let mut counts: Vec<(String, Json)> = run
        .counts
        .iter()
        .map(|c| (c.name.to_owned(), Json::Number(c.json.clone())))
        .collect();
    counts.sort_by(|a, b| a.0.cmp(&b.0));
    let pairs = vec![
        ("at".to_owned(), Json::Str(at.to_owned())),
        (
            "blockers".to_owned(),
            items(&run.blockers, &["command", "id", "label", "why"], terms),
        ),
        (
            "commands".to_owned(),
            Json::Array(run.commands.iter().map(|c| clean(c, terms)).collect()),
        ),
        ("counts".to_owned(), Json::Object(counts)),
        (
            "done".to_owned(),
            items(&run.done, &["command", "evidence", "id", "label"], terms),
        ),
        ("headline".to_owned(), clean(&run.headline, terms)),
        ("id".to_owned(), Json::Str(id.to_owned())),
        (
            "next".to_owned(),
            items(&run.next, &["command", "id", "label"], terms),
        ),
        ("page".to_owned(), Json::Str(path.to_owned())),
        ("personal".to_owned(), Json::Bool(true)),
        ("run".to_owned(), Json::Str(run.run.to_owned())),
        ("seq".to_owned(), Json::Number(seq.to_string())),
        ("status".to_owned(), Json::Str(run.status().to_owned())),
        ("title".to_owned(), clean(run.title, terms)),
    ];
    crate::render::py_dumps(&Json::Object(pairs))
}
