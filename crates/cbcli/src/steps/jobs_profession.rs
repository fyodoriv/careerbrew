//! `jobs profession` (US-131, #1838): the port of `cmd_jobs_profession` and
//! `runs.profession_switch`. `set` and `check` write through
//! `careerbrew_web::profession_cli`; the report is read and labeled through
//! `careerbrew_career::profession`, as the Job hunt page does.

use super::run_page::{Count, Item, Run, Table};
use super::rust16::out;
use super::rust18::same_repo;
use super::{say_text, Ctx};
use crate::{args::Parsed, Outcome};
use careerbrew_career::profession::{self, Loaded, Marked, Printed, Sampled};
use careerbrew_vault::{canon::Canon, json_yaml::json_compact_python, transfer::Context};
use careerbrew_web::profession_cli::{self, Question, Stop};
use std::{collections::BTreeMap, path::Path};

const NAME: &str = "jobs.profession";

pub(super) fn run(args: &Parsed, ctx: &Ctx, terms: &[String]) -> Option<Outcome> {
    let action = args.text("action").unwrap_or("show");
    let vault = Context::from_env().ok()?;
    if action == "set" {
        return set(args, ctx, &vault, terms);
    }
    // A named report, or the newest one.
    let mut reference = args.text("report").unwrap_or("latest").to_owned();
    let labels = args.text("labels").filter(|l| !l.is_empty());
    let rule = args.text("rule").unwrap_or("");
    let listed = action == "label" && labels.is_none();
    // The page is opened first: after a report is saved, nothing forwards.
    let pages = if listed || args.flag("json") {
        None
    } else {
        Some(super::run_page::open_for_any_team(ctx)?)
    };
    if action == "check" {
        if !same_repo() {
            return None;
        }
        let repo = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .canonicalize()
            .ok()?;
        let question = Question {
            from: args.text("source").unwrap_or(""),
            to: args.text("target").unwrap_or(""),
            country: args.text("country").unwrap_or("CA"),
            place: args.text("place").unwrap_or("any"),
            meanings: args.list("meaning"),
            fresh: args.flag("fresh"),
        };
        reference = match profession_cli::check(&vault, &repo, &question) {
            Ok(id) => id,
            Err(stop) => return stopped(ctx, stop),
        };
    } else if let (true, Some(letters)) = (action == "label", labels) {
        reference = match label(ctx, &vault, &reference, rule, letters)? {
            Ok(id) => id,
            Err(message) => return ctx.python_error(NAME, "professionerror", &message),
        };
    }
    let saved = action == "check" || (action == "label" && labels.is_some());
    let checked = action == "check";
    let shown = show(ctx, &vault, &reference, pages, listed, rule, checked, terms);
    if shown.is_none() && saved {
        // A second run in Python would read and save again.
        return ctx.python_error(
            NAME,
            "oserror",
            "the report is saved, but it could not be shown; run `careerbrew jobs profession`",
        );
    }
    shown
}

/// Prints one saved report, or its sample rows.
#[allow(clippy::too_many_arguments)]
fn show(
    ctx: &Ctx,
    vault: &Context,
    reference: &str,
    pages: Option<super::run_page::Pages>,
    listed: bool,
    rule: &str,
    checked: bool,
    terms: &[String],
) -> Option<Outcome> {
    let report = match profession::load(&ctx.root, vault, reference)? {
        Loaded::Report(report) => report,
        Loaded::Refused(message) => {
            return ctx.python_error(NAME, "professionerror", &message);
        }
    };
    if listed {
        return Some(out(listing(&report, rule, terms), 0));
    }
    let Some(pages) = pages else {
        // Python keeps accents as they are, so that `say` sees each term.
        let text = unescaped(&json_compact_python(&report.document).ok()?)?;
        return Some(out(say_text(&text, terms), 0));
    };
    let verdicts: String = report
        .verdicts
        .iter()
        .map(|line| say_text(line, terms))
        .collect();
    let mut page = page(&report)?;
    if checked {
        as_computed(&mut page, &report)?;
    }
    super::rust28f::finish_page(ctx, pages, &page, verdicts, &[], terms)
}

fn stopped(ctx: &Ctx, stop: Stop) -> Option<Outcome> {
    match stop {
        Stop::Said(class, message) => ctx.python_error(NAME, class, &message),
        Stop::Refuse => None,
    }
}

/// One saved line for each pair, up to the first that is refused.
fn set(args: &Parsed, ctx: &Ctx, vault: &Context, terms: &[String]) -> Option<Outcome> {
    let pairs = args.list("set");
    if pairs
        .iter()
        .any(|pair| profession_cli::foreign_number(pair))
    {
        return None;
    }
    let mut stdout = String::new();
    for pair in pairs {
        match profession_cli::set(vault, pair) {
            Ok(key) => stdout.push_str(&say_text(&format!("saved {key}"), terms)),
            Err(stop) => {
                // Once a pair is saved, this run cannot go to Python.
                let failed = match stop {
                    Stop::Refuse if !stdout.is_empty() => ctx.python_error(
                        NAME,
                        "oserror",
                        "jobs/profession.yaml could not be saved; check its permissions, then run the command again",
                    ),
                    stop => stopped(ctx, stop),
                };
                let mut failed = failed?;
                failed.stdout.insert_str(0, &stdout);
                return Some(failed);
            }
        }
    }
    stdout.push_str(&say_text(
        "next: run the check again; your labels are kept",
        terms,
    ));
    Some(out(stdout, 0))
}

/// `profession.label`: one letter for each row of a rule's sample. Returns
/// the id of the labeled report, or the refusal.
fn label(
    ctx: &Ctx,
    vault: &Context,
    reference: &str,
    rule: &str,
    letters: &str,
) -> Option<Result<String, String>> {
    let report = match profession::load(&ctx.root, vault, reference)? {
        Loaded::Report(report) => report,
        Loaded::Refused(message) => return Some(Err(message)),
    };
    let Some(sample) = report.samples.iter().find(|s| s.rule == rule) else {
        let rules: Vec<&str> = report.samples.iter().map(|s| s.rule.as_str()).collect();
        return Some(Err(format!("rule must be one of: {}", rules.join(", "))));
    };
    let count = sample.rows.len();
    if letters.chars().count() != count || letters.chars().any(|c| !"rw-".contains(c)) {
        return Some(Err(format!(
            "give {count} letters for {rule}: r (right), w (wrong) or - (not read)"
        )));
    }
    let marks: BTreeMap<String, String> = sample
        .rows
        .iter()
        .zip(letters.chars())
        .map(|(row, letter)| (row.id.clone(), letter.to_string()))
        .collect();
    // Two rows with one id would share a mark.
    if marks.len() != count {
        return None;
    }
    match profession::mark(&ctx.root, vault, &report.id, rule, &marks)? {
        Marked::Refused(message) => Some(Err(message)),
        Marked::Saved {
            rows,
            meanings,
            checked,
            rules,
            ..
        } => {
            let number = |n: usize| Canon::Int(n.into());
            careerbrew_web::server::emit(
                &ctx.root,
                NAME,
                vec![
                    ("action", Canon::Str("save".into())),
                    ("rows", number(rows)),
                    ("meanings", number(meanings)),
                    ("checked", number(checked)),
                    ("rules", number(rules)),
                ],
            );
            Some(Ok(report.id))
        }
    }
}

/// `check` prints the report it just made, whose samples are in the order
/// they were drawn. A saved file reads them back sorted by name.
fn as_computed(page: &mut Run, report: &Printed) -> Option<()> {
    let meanings = list(field(field(&report.document, "question")?, "meanings")?)?;
    let slugs: Vec<String> = meanings
        .iter()
        .map(|m| Some(format!("openings:{}", text(field(m, "slug")?)?)))
        .collect::<Option<_>>()?;
    let drawn = |rule: &str| {
        let rest = ["ask-first", "education", "pay", "tools"];
        slugs.iter().position(|slug| slug == rule).or_else(|| {
            let at = rest.iter().position(|other| *other == rule)?;
            Some(slugs.len() + at)
        })
    };
    // The sample tables close the report, one for each rule.
    let start = page.tables.len().checked_sub(report.samples.len())?;
    let mut samples: Vec<(usize, Table)> = page
        .tables
        .split_off(start)
        .into_iter()
        .zip(&report.samples)
        .map(|(table, sample)| (drawn(&sample.rule).unwrap_or(usize::MAX), table))
        .collect();
    samples.sort_by_key(|(at, _)| *at);
    page.tables
        .extend(samples.into_iter().map(|(_, table)| table));
    Some(())
}

/// `label` with no letters: the rows of one rule, or each rule's count.
fn listing(report: &Printed, rule: &str, terms: &[String]) -> String {
    let lines: Vec<String> = match report.samples.iter().find(|s| s.rule == rule) {
        Some(sample) => sample
            .rows
            .iter()
            .enumerate()
            .map(|(n, r)| {
                format!(
                    "{}. {} | {} | {} | {}",
                    n + 1,
                    r.company,
                    r.title,
                    r.claim,
                    r.url
                )
            })
            .collect(),
        None => report
            .samples
            .iter()
            .map(|s| {
                format!(
                    "--rule {}: {} of {} rows labeled, {} right",
                    s.rule, s.labelled, s.sampled, s.right
                )
            })
            .collect(),
    };
    lines.iter().map(|line| say_text(line, terms)).collect()
}

/// `\uXXXX` above ASCII back to its character (`ensure_ascii=False`).
fn unescaped(json: &str) -> Option<String> {
    let mut parts = json.split('\\');
    let mut text = parts.next()?.to_owned();
    let mut high: Option<u16> = None;
    let mut after_backslash = false;
    for part in parts {
        if after_backslash {
            // The second of `\\`: what follows is plain text.
            text.push_str(part);
            after_backslash = false;
            continue;
        }
        if part.is_empty() {
            text.push_str("\\\\");
            after_backslash = true;
            continue;
        }
        let unit = part
            .strip_prefix('u')
            .and_then(|hex| hex.get(..4))
            .and_then(|hex| u16::from_str_radix(hex, 16).ok());
        match unit {
            Some(unit) if unit >= 0x7f => {
                if (0xd800..0xdc00).contains(&unit) {
                    high = Some(unit);
                } else {
                    let units: Vec<u16> = high.take().into_iter().chain([unit]).collect();
                    text.push_str(&String::from_utf16(&units).ok()?);
                }
                text.push_str(&part[5..]);
            }
            _ => {
                text.push('\\');
                text.push_str(part);
            }
        }
    }
    Some(text)
}

fn field<'a>(value: &'a Canon, key: &str) -> Option<&'a Canon> {
    let Canon::Map(pairs) = value else {
        return None;
    };
    pairs
        .iter()
        .find(|(k, _)| matches!(k, Canon::Str(k) if k == key))
        .map(|(_, v)| v)
}

fn text(value: &Canon) -> Option<&str> {
    match value {
        Canon::Str(text) => Some(text),
        _ => None,
    }
}

fn list(value: &Canon) -> Option<&[Canon]> {
    match value {
        Canon::List(items) => Some(items),
        _ => None,
    }
}

/// One table of the report; a cell is a text or a `[text, link]` pair.
fn table(value: &Canon) -> Option<Table> {
    let headers = list(field(value, "headers")?)?
        .iter()
        .map(text)
        .collect::<Option<Vec<_>>>()?;
    let mut links = BTreeMap::new();
    let mut rows = Vec::new();
    for (at, row) in list(field(value, "rows")?)?.iter().enumerate() {
        let mut cells = Vec::new();
        for (column, cell) in list(row)?.iter().enumerate() {
            match cell {
                Canon::List(pair) => {
                    let [label, href] = pair.as_slice() else {
                        return None;
                    };
                    links.insert((at, column), text(href)?.to_owned());
                    cells.push(text(label)?.to_owned());
                }
                cell => cells.push(text(cell)?.to_owned()),
            }
        }
        rows.push(cells);
    }
    let mut table = Table::new(text(field(value, "title")?)?, &headers, rows);
    table.links = links;
    table.empty = text(field(value, "empty")?)?.to_owned();
    Some(table)
}

/// `runs.profession_switch`.
fn page(report: &Printed) -> Option<Run> {
    let meanings = report.verdicts.len();
    let checked = report.samples.iter().filter(|s| s.checked).count();
    let waiting = report
        .samples
        .iter()
        .filter(|s: &&Sampled| !s.checked)
        .count();
    let rules = report.samples.len();
    let mut next: Vec<Item> = (1..=waiting.min(3))
        .map(|n| Item {
            label: format!(
                "Label sample {n} of {waiting}: read each row and mark it right or wrong"
            ),
            id: format!("label-{n}"),
            command: "careerbrew jobs profession label".into(),
            ..Item::default()
        })
        .collect();
    next.push(Item {
        label: "Pick one meaning, then plan the search with the careerbrew-switch-strategy skill"
            .into(),
        id: "plan".into(),
        command: "careerbrew jobs plan".into(),
        ..Item::default()
    });
    let count = |name: &'static str, n: usize| Count {
        name,
        shown: n.to_string(),
        json: n.to_string(),
    };
    let headline =
        format!("profession switch: {meanings} meaning(s), {checked}/{rules} samples checked");
    Some(Run {
        run: "profession-switch",
        title: "Is this profession switch realistic?",
        done: vec![Item {
            label: format!("Read {} public job source(s)", report.boards),
            id: "sources".into(),
            evidence: format!("{} matching posting(s)", report.rows),
            ..Item::default()
        }],
        blockers: Vec::new(),
        next,
        counts: vec![
            count("meanings", meanings),
            count("rows", report.rows),
            count("rules_checked", checked),
            count("rules", rules),
        ],
        commands: &[
            "careerbrew jobs profession check",
            "careerbrew jobs profession label",
        ],
        tables: report
            .tables
            .iter()
            .map(table)
            .collect::<Option<Vec<_>>>()?,
        page_headline: headline.clone(),
        headline,
    })
}

#[cfg(test)]
mod tests {
    use super::unescaped;

    #[test]
    fn json_keeps_accents_and_leaves_ascii_escapes() {
        let read = unescaped(r#"{"a": "caf\u00e9 \ud83d\ude00", "b": "x\n\\u00e9"}"#);
        assert_eq!(
            read.as_deref(),
            Some("{\"a\": \"caf\u{e9} \u{1f600}\", \"b\": \"x\\n\\\\u00e9\"}")
        );
    }
}
