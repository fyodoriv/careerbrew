//! Issue #11: the week page of the one-to-one, through
//! `work proofs list --week-page`. The items of the last sent update go under
//! "How I led" or "Done" with a status and their link, and today's unsent
//! draft is corrected when it claims more than that. New in Rust, so no
//! recorded Python answer exists.
//!
//! It writes only `work/one-to-one/week-<monday>.md` and today's
//! `day/pm-<day>.md`. It never writes a rating or a prediction.

use super::rust16::{out, pin_clock};
use super::Ctx;
use crate::Outcome;
use careerbrew_career::claims::{self, Proof};
use careerbrew_vault::store::Store;
use chrono::{Datelike, Days, NaiveDate};

const SETTING: &str = "one_to_one_week_page";
/// How far back the last sent update is looked for: one week.
const LOOK_BACK: u64 = 7;
const LED: &str = "How I led";
const DONE: &str = "Done";
const UNKNOWN: &str = "[self-reported]";
const BULLETS: [&str; 4] = ["- ", "* ", "• ", "◦ "];
/// Words that say the work went out ("rolled out" is read as two words).
const WENT_OUT: [&str; 9] = [
    "shipped",
    "launched",
    "released",
    "delivered",
    "deployed",
    "completed",
    "finished",
    "merged",
    "fixed",
];
/// Marks and words that can join a second piece of work to a line.
const JOINS: [&str; 17] = [
    ", ", "; ", ". ", " / ", " + ", " & ", " - ", " – ", " — ", " and ", " but ", " while ",
    " then ", " plus ", " after ", " before ", "(",
];

fn fail(message: &str) -> Outcome {
    out(format!("error: {message} (breaks US-129)\n"), 2)
}

/// The bullets of an update that are not about later, with their line numbers.
fn items(text: &str) -> Vec<(usize, &str)> {
    let mut later = false;
    let mut found = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let line = line.trim();
        if let Some(item) = BULLETS.iter().find_map(|b| line.strip_prefix(b)) {
            let item = item.trim();
            if !later && !item.is_empty() && !item.starts_with("Yesterday's promise:") {
                found.push((index + 1, item));
            }
            continue;
        }
        let head = line.trim_matches(|c| "#*_ :".contains(c)).to_lowercase();
        let starts = |words: &[&str]| words.iter().any(|w| head.starts_with(w));
        if starts(&["tomorrow", "next", "blocker", "plan"]) {
            later = true;
        } else if starts(&["today", "done", "yesterday", "this week"]) {
            later = false;
        }
    }
    found
}

fn link(text: &str) -> Option<&str> {
    let at = text.find("https://").or_else(|| text.find("http://"))?;
    let url = text[at..]
        .split(|c: char| c.is_whitespace() || "<>|()[]\"'".contains(c))
        .next()?;
    Some(url.trim_end_matches(['.', ',', ';', ':', '/']))
}

/// What makes two lines the same item: the link, else the words.
fn key(text: &str) -> String {
    link(text).map_or_else(
        || {
            let lower = text.to_lowercase();
            lower
                .strip_prefix("in draft: ")
                .unwrap_or(&lower)
                .to_owned()
        },
        str::to_owned,
    )
}

/// The label of the judged proofs behind a line, when there is one.
fn proven(proofs: &[Proof], text: &str) -> Option<String> {
    let label = claims::label(proofs, link(text)?);
    (label != UNKNOWN).then_some(label)
}

/// A status that `put` writes. A person's `[ ]` or `[x]` is not one.
fn ours(status: &str) -> bool {
    matches!(status, "self-reported" | "in progress")
        || status.split_once(", ").is_some_and(|(state, role)| {
            matches!(state, "done" | "in progress" | "planned" | "closed")
                && matches!(role, "led" | "helped")
        })
}

/// A line of the page that this step wrote, as its status and its item.
fn item(line: &str) -> Option<(String, &str)> {
    let (status, text) = line.strip_prefix("- [")?.split_once("] ")?;
    if !ours(status) {
        return None;
    }
    Some((format!("[{status}]"), text))
}

/// Put one item on the page. True when it changed the page, and whether the
/// item is new.
fn put(page: &mut Vec<String>, proofs: &[Proof], text: &str) -> Option<bool> {
    let wanted = key(text);
    let old = page
        .iter()
        .position(|line| item(line).is_some_and(|(_, t)| key(t) == wanted));
    let lower = text.to_lowercase();
    let status = proven(proofs, text)
        .or_else(|| {
            (lower.contains("in draft") || lower.contains("almost done"))
                .then(|| "[in progress]".to_owned())
        })
        .or_else(|| old.and_then(|at| item(&page[at]).map(|(status, _)| status)))
        .unwrap_or_else(|| UNKNOWN.to_owned());
    let section = if status.ends_with(", led]") {
        LED
    } else {
        DONE
    };
    let line = format!("- {status} {text}");
    if let Some(at) = old {
        if page[at] == line {
            return None;
        }
        let under = page[..at].iter().rev().find_map(|l| l.strip_prefix("## "));
        if under == Some(section) {
            page[at] = line;
            return Some(false);
        }
        page.remove(at);
    }
    let heading = format!("## {section}");
    let start = match page.iter().position(|l| *l == heading) {
        Some(at) => at,
        None => {
            page.push(String::new());
            page.push(heading);
            page.len() - 1
        }
    };
    let end = page[start + 1..]
        .iter()
        .position(|l| l.starts_with("## "))
        .map_or(page.len(), |n| start + 1 + n);
    let last = page[start..end]
        .iter()
        .rposition(|l| !l.trim().is_empty())
        .map_or(start, |n| start + n);
    page.insert(last + 1, line);
    Some(old.is_none())
}

/// The line with its "went out" words replaced, when it has one.
fn soften(text: &str) -> Option<String> {
    let bare = |word: &str| {
        word.trim_matches(|c: char| !c.is_alphanumeric())
            .to_lowercase()
    };
    let mut words: Vec<String> = text.split(' ').map(str::to_owned).collect();
    let mut changed = false;
    let mut at = 0;
    while at < words.len() {
        let found = bare(&words[at]);
        let rolled = found == "rolled" && words.get(at + 1).is_some_and(|w| bare(w) == "out");
        if !words[at].contains("://") && (rolled || WENT_OUT.contains(&found.as_str())) {
            let core = words[at]
                .trim_matches(|c: char| !c.is_alphanumeric())
                .to_owned();
            words[at] = words[at].replacen(&core, "worked on", 1);
            if rolled {
                words.remove(at + 1);
            }
            changed = true;
        }
        at += 1;
    }
    if !changed {
        return None;
    }
    let said = words.join(" ");
    Some(if said.to_lowercase().contains("in draft") {
        said
    } else {
        format!("In draft: {said}")
    })
}

/// Whether a line may name more than one piece of work, so that no rewrite
/// of all its words is safe.
fn several(text: &str) -> bool {
    if text.matches("://").count() > 1 {
        return true;
    }
    let bare = link(text).map_or_else(|| text.to_owned(), |url| text.replacen(url, "", 1));
    let bare = bare.replace("()", "").replace("<>", "").to_lowercase();
    let bare = bare.trim_end_matches(|c: char| c.is_whitespace() || ".,;:/-–—".contains(c));
    JOINS.iter().any(|join| bare.contains(join))
}

/// Whether the proofs or the page say that this work is not done.
fn open(page: &[String], proofs: &[Proof], text: &str) -> bool {
    let wanted = key(text);
    let status = proven(proofs, text).or_else(|| {
        page.iter()
            .filter_map(|line| item(line))
            .find(|(_, t)| key(t) == wanted)
            .map(|(status, _)| status)
    });
    status.is_some_and(|s| {
        ["[in progress", "[planned", "[closed"]
            .iter()
            .any(|state| s.starts_with(state))
    })
}

/// Correct the draft in place; the numbers of the changed lines, and of the
/// lines that are left for a person to check.
fn correct(draft: &str, page: &[String], proofs: &[Proof]) -> (String, Vec<usize>, Vec<usize>) {
    let mut lines: Vec<String> = draft.split('\n').map(str::to_owned).collect();
    let (mut changed, mut unsure) = (Vec::new(), Vec::new());
    for (number, text) in items(draft) {
        let Some(softer) = soften(text) else {
            continue;
        };
        if several(text) {
            // Any one of its links can be the work that is not done.
            let mut words = text.split_whitespace().filter(|w| w.contains("://"));
            if open(page, proofs, text) || words.any(|word| open(page, proofs, word)) {
                unsure.push(number);
            }
        } else if open(page, proofs, text) {
            let line = &mut lines[number - 1];
            *line = line.replacen(text, &softer, 1);
            changed.push(number);
        }
    }
    (lines.join("\n"), changed, unsure)
}

/// The last sent update, from today back one week.
fn last_sent(ctx: &Ctx, today: NaiveDate) -> Result<Option<(NaiveDate, String)>, ()> {
    std::fs::create_dir_all(ctx.root.join("day")).map_err(drop)?;
    for back in 0..=LOOK_BACK {
        let Some(day) = today.checked_sub_days(Days::new(back)) else {
            break;
        };
        let sent =
            careerbrew_day::pm_learn::pm_sent_text(&ctx.root, &day.to_string()).map_err(drop)?;
        if let Some(text) = sent {
            return Ok(Some((day, text)));
        }
    }
    Ok(None)
}

fn sync(ctx: &Ctx, store: &Store, today: NaiveDate) -> Outcome {
    let Some(monday) =
        today.checked_sub_days(Days::new(today.weekday().num_days_from_monday().into()))
    else {
        return fail("could not tell the week of today");
    };
    let Some(proofs) = claims::load(store, &ctx.root) else {
        return fail("the proof store cannot be read");
    };
    let Ok(sent) = last_sent(ctx, today) else {
        return fail("the sent update cannot be read");
    };
    let relative = format!("work/one-to-one/week-{monday}.md");
    let path = ctx.root.join(&relative);
    let Ok(saved) = store.read_text(&path, None, false) else {
        return fail("the week page cannot be read");
    };
    let start = format!("# One-to-one, week of {monday}\n\n## {LED}\n\n## {DONE}\n");
    let mut page: Vec<String> = saved
        .as_deref()
        .unwrap_or(&start)
        .lines()
        .map(str::to_owned)
        .collect();
    let mut said = match &sent {
        None => "no sent update in the last 7 days; the week page is unchanged\n".to_owned(),
        Some((day, text)) => {
            let done: Vec<bool> = items(text)
                .iter()
                .filter_map(|(_, text)| put(&mut page, &proofs, text))
                .collect();
            let added = done.iter().filter(|new| **new).count();
            if !done.is_empty() && store.write_text(&path, &(page.join("\n") + "\n")).is_err() {
                return fail("could not save the week page");
            }
            format!(
                "week page {relative}: {added} added, {} changed, from the update of {day}\n",
                done.len() - added
            )
        }
    };
    // A sent update can no longer be corrected.
    if sent.as_ref().is_some_and(|(day, _)| *day == today) {
        return out(said, 0);
    }
    let draft_path = ctx.root.join(format!("day/pm-{today}.md"));
    let Ok(draft) = store.read_text(&draft_path, None, false) else {
        return fail("today's draft cannot be read");
    };
    let Some(draft) = draft else {
        return out(said, 0);
    };
    let (softer, lines, unsure) = correct(&draft, &page, &proofs);
    let listed = |numbers: &[usize]| {
        let numbers: Vec<String> = numbers.iter().map(usize::to_string).collect();
        numbers.join(", ")
    };
    if lines.is_empty() && unsure.is_empty() {
        said.push_str(&format!("draft of {today}: nothing to correct\n"));
    }
    if !unsure.is_empty() {
        said.push_str(&format!(
            "draft of {today}: check lines {} by hand (each may name more than one piece of work; left as they are)\n",
            listed(&unsure)
        ));
    }
    if !lines.is_empty() {
        if store.write_text(&draft_path, &softer).is_err() {
            return fail("could not save today's draft");
        }
        said.push_str(&format!(
            "draft of {today}: corrected lines {} (the work is not done); check them before you send\n",
            listed(&lines)
        ));
    }
    out(said, 0)
}

/// `work proofs list --week-page`. None refuses a clock this reader cannot use.
pub(super) fn run(ctx: &Ctx, store: &Store) -> Option<Outcome> {
    if !super::one_to_one::on(&ctx.root, SETTING) {
        return Some(fail(
            "this step is off; turn it on with `careerbrew config set one_to_one_week_page true`",
        ));
    }
    pin_clock(&ctx.root)?;
    let today = careerbrew_teacher::now_local(&ctx.root).date_naive();
    let folder = ctx.root.join("work/one-to-one");
    if std::fs::create_dir_all(&folder).is_err() {
        return Some(fail("could not save the week page"));
    }
    let locked =
        careerbrew_vault::lock::with_lock(&folder.join("week.md"), || sync(ctx, store, today));
    Some(locked.unwrap_or_else(|_| fail("could not lock the week page")))
}
