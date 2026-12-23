//! Keep the proof pack private and publish only its content-free summary.

use crate::steps::rust14::cli_error;
use crate::steps::rust24::{emit_json, quoted};
use crate::steps::rust28e2::{clean, esc, new_id, slug, table, when, Cell, Table, CSS};
use crate::steps::{record_state, unowned, Ctx};
use crate::Outcome;
use careerbrew_career::linkedin::proof_pack::{build, Pack};
use serde_json::json;
use std::path::{Path, PathBuf};

const RUN: &str = "proof-pack";
const COMMAND: &str = "careerbrew work linkedin --pack";
const TITLE: &str = "Proof pack: your accomplishments, their proofs, and a LinkedIn draft";
const HELD: &str = "held back: internal";

pub(super) fn run(
    ctx: &Ctx,
    repo: &Path,
    role: &str,
    since: Option<&str>,
    public_metrics: bool,
    terms: &[String],
) -> Option<Outcome> {
    if ctx.team_defaults_present() {
        return None;
    }
    let settings = careerbrew_career::peek_yaml(&ctx.root.join("settings.yaml"), json!({})).ok()?;
    let pages = crate::steps::rust28c_ready::pages_on(&settings)?;
    crate::steps::rust16::pin_clock(&ctx.root)?;
    let pack = match build(repo, role, since, public_metrics) {
        Ok(pack) => pack,
        Err(error) if error.class == "PrivacyError" => {
            let mut result = cli_error(ctx, "work.linkedin", "privacyerror", "");
            result.stdout = super::say(&format!("error: {}", error.message), terms);
            return Some(result);
        }
        Err(_) => return None,
    };
    let page = Page::from_pack(pack);
    let summary = page.summary_line();
    if !pages {
        return Some(output(super::say(&summary, terms)));
    }
    let folder = ctx.root.join("out/reports");
    if !record_state::usable(&ctx.root, &folder.join("latest.html"))
        || !record_state::usable(&ctx.root, &folder.join("latest.json"))
    {
        return None;
    }
    unowned::summaries(&folder)?;
    let result = write_page(ctx, &folder, &page, terms);
    Some(match result {
        Some(file) => output(
            super::say(&format!("page: {}", file.display()), terms)
                + &super::say(
                    &format!("{summary} (agents: careerbrew report latest --json)"),
                    terms,
                ),
        ),
        None => cli_error(
            ctx,
            "work.linkedin",
            "oserror",
            "could not write the private proof pack",
        ),
    })
}

fn output(stdout: String) -> Outcome {
    Outcome {
        stdout,
        stderr: String::new(),
        code: 0,
        emit_event: true,
    }
}

fn write_page(ctx: &Ctx, folder: &Path, page: &Page, terms: &[String]) -> Option<PathBuf> {
    std::fs::create_dir_all(folder).ok()?;
    let lock = std::fs::File::open(folder).ok()?;
    lock.lock().ok()?;
    let kept = unowned::summaries(folder)?;
    let at = careerbrew_workday::stamp();
    let seq = 1 + kept
        .iter()
        .map(|summary| summary.seq)
        .max()
        .unwrap_or(0)
        .max(0);
    let id = new_id(RUN, &kept, folder, &at, seq)?;
    let file = folder.join(format!("{id}.html"));
    let json_file = folder.join(format!("{id}.json"));
    if !record_state::usable(&ctx.root, &file) || !record_state::usable(&ctx.root, &json_file) {
        return None;
    }
    let html = page.render(&id);
    let data = page.summary(&at, &id, file.to_str()?, seq, terms)?;
    let context = careerbrew_vault::transfer::Context::from_env().ok()?;
    let store = context.store();
    for (path, text) in [
        (file.clone(), &html),
        (json_file, &data),
        (folder.join("latest.html"), &html),
        (folder.join("latest.json"), &data),
    ] {
        store.write_text(&path, text).ok()?;
    }
    for summary in kept
        .iter()
        .filter(|summary| summary.get("run").and_then(crate::registry::Json::as_str) == Some(RUN))
        .skip(19)
    {
        if let Some(id) = summary.get("id").and_then(crate::registry::Json::as_str) {
            for ext in ["html", "json"] {
                let _ = std::fs::remove_file(folder.join(format!("{id}.{ext}")));
            }
        }
    }
    emit_json(
        ctx,
        "report.write",
        &[
            ("blockers", page.blockers.len().to_string()),
            ("command", quoted(RUN)),
            ("done", page.done.len().to_string()),
            ("next", page.next.len().to_string()),
            ("status", quoted(page.status())),
        ],
    );
    Some(file)
}

#[derive(Default)]
struct Item {
    id: &'static str,
    label: String,
    evidence: String,
    why: &'static str,
    command: &'static str,
}

impl Item {
    fn render(&self, action: &str) -> String {
        let mut html = format!("<li>{}", esc(&self.label));
        if !self.evidence.is_empty() {
            html.push_str(&format!(
                "<div class=\"muted small\">{}</div>",
                esc(&self.evidence)
            ));
        }
        if !self.why.is_empty() {
            html.push_str(&format!(
                "<div><span class=\"muted\">Why:</span> {}</div>",
                esc(self.why)
            ));
        }
        if !self.command.is_empty() {
            html.push_str(&format!(
                "<div class=\"fix\"><b>{action}:</b> <code>{}</code></div>",
                esc(self.command)
            ));
        }
        html.push_str("</li>");
        html
    }
}

struct Page {
    headline: String,
    counts: [(&'static str, usize); 7],
    tables: [Table; 2],
    blockers: Vec<Item>,
    next: Vec<Item>,
    done: [Item; 3],
}

fn t(text: impl Into<String>) -> Cell {
    Cell::Text(text.into())
}

impl Page {
    fn from_pack(pack: Pack) -> Self {
        let count = pack.rows.len();
        let kept = pack.rows.iter().filter(|row| !row.text.is_empty()).count();
        let held_text = count - kept;
        let held_links = pack.rows.iter().map(|row| row.held_links).sum::<usize>();
        let held_tickets = pack.rows.iter().map(|row| row.tickets).sum::<usize>();
        let links_kept = pack.rows.iter().map(|row| row.links.len()).sum::<usize>();
        let numbered = pack
            .rows
            .iter()
            .filter(|row| !row.metric.is_empty())
            .count();
        let held = held_text + held_links + held_tickets;
        let mut rows = Vec::new();
        for (index, row) in pack.rows.iter().enumerate() {
            let mut proofs = row
                .links
                .iter()
                .enumerate()
                .map(|(index, url)| Cell::Link(format!("proof {}", index + 1), url.clone()))
                .chain((0..row.held_links + row.tickets).map(|_| t(HELD)));
            let text = if row.text.is_empty() {
                format!("{HELD} ({})", row.why)
            } else {
                row.text.clone()
            };
            rows.push(vec![
                t((index + 1).to_string()),
                t(text),
                t(dash(&row.metric)),
                proofs.next().unwrap_or_else(|| t("-")),
                t(if row.plugin { "plugin" } else { "evidence" }),
                t(dash(&row.day)),
            ]);
            rows.extend(proofs.map(|proof| vec![t(""), t(""), t(""), proof, t(""), t("")]));
        }
        let foot = if rows.is_empty() {
            Vec::new()
        } else {
            vec![
                t(format!("{count} row(s)")),
                t(format!("{kept} kept, {held_text} held back")),
                t(format!("{numbered} with numbers")),
                t(format!(
                    "{links_kept} link(s) kept, {} held back",
                    held_links + held_tickets
                )),
                t(""),
                t(""),
            ]
        };
        let mut suggested = vec![
            vec![t("Headline"), t(pack.headline)],
            vec![t("About"), t(pack.about)],
        ];
        let bullets = pack.bullets.len();
        suggested.extend(
            pack.bullets
                .into_iter()
                .enumerate()
                .map(|(index, bullet)| vec![t(format!("Role bullet {}", index + 1)), t(bullet)]),
        );
        let tables = [
            Table {
                title: "Accomplishments and proofs",
                headers: &["#", "Accomplishment", "Numbers", "Proof", "Source", "Day"],
                rows, foot,
                empty: "No accomplishments yet: run careerbrew work collect, or add one with careerbrew work note.",
            },
            Table {
                title: "Suggested LinkedIn profile (a draft: you paste it yourself)",
                headers: &["Part", "Suggested text"],
                rows: suggested, foot: Vec::new(), empty: "",
            },
        ];
        let done = [
            Item {id: "rows", label: format!("Read {count} accomplishment(s) from the evidence log and {} plugin(s)", pack.plugins),
                evidence: format!("{kept} kept, {held_text} held back as internal"), ..Item::default()},
            Item {id: "filter", label: format!("Public-facts filter: {held_links} link(s) and {held_tickets} ticket key(s) held back"),
                evidence: format!("{links_kept} public link(s) kept"), ..Item::default()},
            Item {id: "suggestion", label: format!("Suggested a headline, an about text and {bullets} role bullet(s)"), ..Item::default()},
        ];
        let mut next = Vec::new();
        if count == 0 {
            next.push(Item {
                id: "collect",
                label: "Collect your work results first".into(),
                command: "careerbrew work collect",
                ..Item::default()
            });
        }
        if pack
            .rows
            .iter()
            .any(|row| row.why.starts_with("unusual word: "))
        {
            next.push(Item {id: "approve-words", label: "A held word is public? Add it to approved_words in profile.yaml, or rephrase the note".into(),
                command: "careerbrew data edit profile.yaml", ..Item::default()});
        }
        if held_links > 0 {
            next.push(Item {
                id: "public-repos",
                label:
                    "List your public repos in profile.yaml (public_repos) to keep their PR links"
                        .into(),
                command: "careerbrew data edit profile.yaml",
                ..Item::default()
            });
        }
        next.push(Item {
            id: "paste",
            label: "Paste the suggested profile into LinkedIn yourself (careerbrew never posts)"
                .into(),
            command: "careerbrew open --report latest",
            ..Item::default()
        });
        let blockers = if pack.skipped == 0 {
            Vec::new()
        } else {
            vec![Item {
                id: "skipped",
                label: format!("{} plugin proof row(s) skipped", pack.skipped),
                why: "a proofs file holds `proofs:` with a list of rows, each with a title",
                command: "careerbrew plugin list",
                ..Item::default()
            }]
        };
        Self {
            headline: format!("proof pack: {count} accomplishment(s), {kept} kept, {held} item(s) held back as internal"),
            counts: [("rows", count), ("kept", kept), ("held_text", held_text), ("held_links", held_links),
                ("held_tickets", held_tickets), ("links_kept", links_kept), ("plugins", pack.plugins)],
            tables, blockers, next, done,
        }
    }

    fn status(&self) -> &'static str {
        if self.blockers.is_empty() {
            "ok"
        } else {
            "blocked"
        }
    }

    fn sections(&self) -> [(&'static str, &'static str, &'static str, &[Item]); 3] {
        [
            ("Blockers", "blockers", "Fix", &self.blockers),
            ("Next", "next", "Run", &self.next),
            ("Done", "done", "Ran", &self.done),
        ]
    }

    fn summary_line(&self) -> String {
        format!(
            "{RUN}: {}: {}; {} done, {} blocker(s), {} next action(s); next: {}",
            self.status(),
            self.headline,
            self.done.len(),
            self.blockers.len(),
            self.next.len(),
            self.next[0].command
        )
    }

    fn summary(
        &self,
        at: &str,
        id: &str,
        path: &str,
        seq: i64,
        terms: &[String],
    ) -> Option<String> {
        let items = |kind: &str, rows: &[Item]| {
            rows.iter().map(|item| {
            let mut row = json!({"id":clean(item.id, terms), "label":clean(&item.label, terms), "command":clean(item.command, terms)});
            match kind {
                "done" => row["evidence"] = json!(clean(&item.evidence, terms)),
                "blockers" => row["why"] = json!(clean(item.why, terms)),
                _ => (),
            }
            row
        }).collect::<Vec<_>>()
        };
        let mut data = json!({
            "at":at, "blockers":items("blockers", &self.blockers), "commands":[clean(COMMAND, terms)],
            "counts":self.counts.into_iter().collect::<std::collections::BTreeMap<_, _>>(),
            "done":items("done", &self.done), "headline":clean(&self.headline, terms), "id":id,
            "next":items("next", &self.next), "page":path, "personal":true, "run":RUN,
            "seq":seq, "status":self.status(), "title":clean(TITLE, terms),
        });
        data.sort_all_objects();
        Some(crate::render::py_dumps(
            &crate::registry::parse(&data.to_string()).ok()?,
        ))
    }

    fn render(&self, id: &str) -> String {
        let status = self.status();
        let verdict = if status == "ok" {
            "OK: nothing blocks"
        } else {
            "Blocked: fix the blockers first"
        };
        let title = esc(TITLE);
        let mut html = format!(concat!(
            "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">",
            "<title>{}</title><style>{}</style></head><body><main>",
            "<h1>{}</h1><p class=\"muted small\">{} · run <code>{}</code></p>",
            "<p class=\"status status-{}\" role=\"status\"><strong>Verdict:</strong> {}</p>",
            "<p class=\"headline\">{}</p>",
        ), title, CSS, title, esc(&when()), esc(id), status, verdict, esc(&self.headline));
        let mut links = self
            .tables
            .iter()
            .map(|table| {
                format!(
                    "<a href=\"#{}\">{} ({})</a>",
                    slug(table.title),
                    esc(table.title),
                    table.rows.len()
                )
            })
            .collect::<Vec<_>>();
        for (title, kind, _, items) in self.sections() {
            if !items.is_empty() {
                links.push(format!(
                    "<a href=\"#h-{kind}\">{title} ({})</a>",
                    items.len()
                ));
            }
        }
        html.push_str(&format!(
            "<p class=\"small jump\">{}</p><ul class=\"kpis\">",
            links.join(" · ")
        ));
        for (label, value) in self.counts {
            html.push_str(&format!(
                "<li><b>{value}</b>{}</li>",
                label.replace('_', " ")
            ));
        }
        html.push_str("</ul>");
        for section in &self.tables {
            html.push_str(&table(section));
        }
        for (title, kind, action, items) in self.sections() {
            if items.is_empty() {
                continue;
            }
            let list = if kind == "next" { "ol" } else { "ul" };
            html.push_str(&format!("<section class=\"{kind}\" aria-labelledby=\"h-{kind}\"><h2 id=\"h-{kind}\">{title} <span class=\"count\">({})</span></h2><{list} class=\"items\">", items.len()));
            for item in items {
                html.push_str(&item.render(action));
            }
            html.push_str(&format!("</{list}></section>"));
        }
        html.push_str(&format!(concat!(
            "<section class=\"commands\" aria-labelledby=\"h-commands\"><h2 id=\"h-commands\">Commands run</h2><ul class=\"items\"><li><code>{}</code></li></ul></section>",
            "<footer><p>Holds your own data. It stays on this machine: open it with <code>careerbrew open --report latest</code>; do not publish it.</p>",
            "<p>Agents: <code>careerbrew report latest --json</code> gives the counts, ids, statuses, and commands, with no page text. careerbrew {}.</p></footer>",
            "</main></body></html>"
        ), COMMAND, careerbrew_reports::version()));
        html
    }
}

fn dash(text: &str) -> &str {
    if text.is_empty() {
        "-"
    } else {
        text
    }
}
