//! Issue #11: the week page of the one-to-one, through
//! `work proofs list --week-page`. The items of the last sent update go under
//! "How I led" or "Done" with a status and their link, and today's unsent
//! draft is corrected when it claims more than that. New in Rust, so no
//! recorded Python answer exists.
//!
//! It writes only `work/one-to-one/week-<monday>.md`, today's
//! `day/pm-<day>.md` and, with a directions file, `work/one-to-one/index.md`.
//! It never writes a rating or a prediction.

use super::rust16::{out, pin_clock};
use super::week_directions::{self as directions, Direction};
use super::Ctx;
use crate::Outcome;
use careerbrew_career::claims::{self, Proof};
use careerbrew_vault::{lock, store::Store};
use chrono::{Datelike, Days, NaiveDate};

const SETTING: &str = "one_to_one_week_page";
/// How far back the last sent update is looked for: one week.
const LOOK_BACK: u64 = 7;
pub(super) const LED: &str = "How I led";
pub(super) const DONE: &str = "Done";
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
    ", ", ";", ". ", " / ", " + ", " & ", " - ", " – ", " — ", " and ", " but ", " while ",
    " then ", " plus ", " after ", " before ", "(",
];

fn fail(message: &str) -> Outcome {
    out(format!("error: {message} (breaks US-129)\n"), 2)
}

/// The part of an update that a bullet stands in.
#[derive(Clone, Copy, PartialEq)]
enum Part {
    Now,
    Planned,
    Blocker,
}

/// The bullets of an update that are not about later, with their line numbers.
fn items(text: &str) -> Vec<(usize, &str)> {
    bullets(text)
        .into_iter()
        .filter(|(part, _, _)| *part == Part::Now)
        .map(|(_, number, item)| (number, item))
        .collect()
}

fn bullets(text: &str) -> Vec<(Part, usize, &str)> {
    let mut part = Part::Now;
    let mut found = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let line = line.trim();
        if let Some(item) = BULLETS.iter().find_map(|b| line.strip_prefix(b)) {
            let item = item.trim();
            if !item.is_empty() && !item.starts_with("Yesterday's promise:") {
                found.push((part, index + 1, item));
            }
            continue;
        }
        let head = line.trim_matches(|c| "#*_ :".contains(c)).to_lowercase();
        let starts = |words: &[&str]| words.iter().any(|w| head.starts_with(w));
        if starts(&["tomorrow", "next", "plan"]) {
            part = Part::Planned;
        } else if starts(&["blocker"]) {
            part = Part::Blocker;
        } else if starts(&["today", "done", "yesterday", "this week"]) {
            part = Part::Now;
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

/// The texts of the sent updates that can have written a line of this page,
/// each with its part of the update:
/// from the last week before it up to today. An unreadable one is left out,
/// so its lines count as the person's.
fn written(ctx: &Ctx, monday: NaiveDate, today: NaiveDate) -> Vec<(Part, String)> {
    let first = monday.checked_sub_days(Days::new(LOOK_BACK));
    first
        .into_iter()
        .flat_map(|day| day.iter_days().take_while(|day| *day <= today))
        .filter_map(|day| {
            careerbrew_day::pm_learn::pm_sent_text(&ctx.root, &day.to_string())
                .ok()
                .flatten()
        })
        .flat_map(|sent| {
            bullets(&sent)
                .into_iter()
                .map(|(part, _, item)| (part, item.to_owned()))
                .collect::<Vec<_>>()
        })
        .collect()
}

/// The text of an item after a refresh. The words of a line change only when
/// this step wrote them; words added after them stay.
fn reworded(said: &str, text: &str, wrote: &[String]) -> String {
    let wanted = key(text);
    let added = wrote
        .iter()
        .filter(|old| key(old) == wanted)
        .filter_map(|old| said.strip_prefix(old.as_str()))
        .filter(|rest| !rest.starts_with(char::is_alphanumeric))
        .min_by_key(|rest| rest.len());
    match added {
        Some(rest) if text.ends_with(rest.trim()) => text.to_owned(),
        Some(rest) => format!("{text}{rest}"),
        None => said.to_owned(),
    }
}

/// Put one item on the page. True when it changed the page, and whether the
/// item is new.
fn put(
    page: &mut Vec<String>,
    proofs: &[Proof],
    own: Option<&[Direction]>,
    wrote: &[String],
    text: &str,
) -> Option<bool> {
    let wanted = key(text);
    // Only a line under a heading that this step writes can be its line.
    let old = (0..page.len()).find(|at| {
        item(&page[*at]).is_some_and(|(_, t)| key(t) == wanted)
            && !directions::theirs(page, *at, own)
    });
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
    let said = old.and_then(|at| item(&page[at]));
    let words = said.map_or_else(|| text.to_owned(), |(_, t)| reworded(t, text, wrote));
    let line = format!("- {status} {words}");
    // With directions, the section is the direction and `section` its part.
    let name = own.map(|own| directions::of(own, text));
    if let Some(at) = old {
        let (under, part) = directions::over(page, at);
        let same = match name {
            Some(name) => under == Some(name) && part == Some(section),
            None => page[at] == line || under == Some(section),
        };
        if same {
            if page[at] == line {
                return None;
            }
            page[at] = line;
            return Some(false);
        }
        page.remove(at);
    }
    if let (Some(own), Some(name)) = (own, name) {
        directions::add(page, own, name, section, line);
        return Some(old.is_none());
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
fn open(page: &[String], own: Option<&[Direction]>, proofs: &[Proof], text: &str) -> bool {
    let wanted = key(text);
    let status = proven(proofs, text).or_else(|| {
        (0..page.len())
            .filter(|at| !directions::theirs(page, *at, own))
            .filter_map(|at| item(&page[at]))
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
fn correct(
    draft: &str,
    page: &[String],
    own: Option<&[Direction]>,
    proofs: &[Proof],
) -> (String, Vec<usize>, Vec<usize>) {
    let mut lines: Vec<String> = draft.split('\n').map(str::to_owned).collect();
    let (mut changed, mut unsure) = (Vec::new(), Vec::new());
    for (number, text) in items(draft) {
        let Some(softer) = soften(text) else {
            continue;
        };
        if several(text) {
            // Any one of its links can be the work that is not done.
            let mut words = text.split_whitespace().filter(|w| w.contains("://"));
            if open(page, own, proofs, text) || words.any(|word| open(page, own, proofs, word)) {
                unsure.push(number);
            }
        } else if open(page, own, proofs, text) {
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
    let own = match directions::load(&ctx.root) {
        Ok(own) => own,
        Err(why) => return fail(&why),
    };
    let met = match own
        .as_ref()
        .map(|_| super::one_to_one::load(store, &ctx.root))
    {
        None => false,
        Some(Some(rows)) => directions::met(&rows, monday),
        Some(None) => return fail("work/one-to-one/log.jsonl cannot be read"),
    };
    let relative = format!("work/one-to-one/week-{monday}.md");
    let path = ctx.root.join(&relative);
    // The lock of `data edit`, so that a save of the editor stays (#3141).
    let Ok(_page_lock) = lock::acquire_exact(&lock::lock_path(&path)) else {
        return fail("could not lock the week page");
    };
    let Ok(saved) = store.read_text(&path, None, false) else {
        return fail("the week page cannot be read");
    };
    let start = match &own {
        Some(_) => format!("# One-to-one, week of {monday}\n"),
        None => format!("# One-to-one, week of {monday}\n\n## {LED}\n\n## {DONE}\n"),
    };
    let mut page: Vec<String> = saved
        .as_deref()
        .unwrap_or(&start)
        .lines()
        .map(str::to_owned)
        .collect();
    let before = page.clone();
    if let Some(own) = &own {
        directions::prepare(&mut page, own);
    }
    let wrote = written(ctx, monday, today);
    // A line is compared only with the part that writes lines of its kind.
    // No line comes from a blocker.
    let of = |wanted: Part| -> Vec<String> {
        let texts = wrote.iter().filter(|(part, _)| *part == wanted);
        texts.map(|(_, text)| text.clone()).collect()
    };
    let (did, planned_before) = (of(Part::Now), of(Part::Planned));
    let done: Vec<bool> = sent
        .iter()
        .flat_map(|(_, text)| items(text))
        .filter_map(|(_, text)| put(&mut page, &proofs, own.as_deref(), &did, text))
        .collect();
    if let Some(own) = &own {
        if let Some((_, text)) = &sent {
            let planned: Vec<&str> = bullets(text)
                .iter()
                .filter(|(part, _, _)| *part == Part::Planned)
                .map(|(_, _, item)| *item)
                .collect();
            directions::plan(&mut page, own, &planned, &planned_before);
        }
        if met {
            directions::notes(&mut page);
        }
    }
    let write = !done.is_empty() || (own.is_some() && (saved.is_none() || page != before));
    if write && store.write_text(&path, &(page.join("\n") + "\n")).is_err() {
        return fail("could not save the week page");
    }
    if own.is_some() && directions::index(store, &ctx.root).is_none() {
        return fail("could not save the index of the week pages");
    }
    let added = done.iter().filter(|new| **new).count();
    let mut said = match &sent {
        None if write => format!(
            "no sent update in the last 7 days; week page {relative} holds your directions\n"
        ),
        None => "no sent update in the last 7 days; the week page is unchanged\n".to_owned(),
        Some((day, _)) => format!(
            "week page {relative}: {added} added, {} changed, from the update of {day}\n",
            done.len() - added
        ),
    };
    // A sent update can no longer be corrected.
    if sent.as_ref().is_some_and(|(day, _)| *day == today) {
        return out(said, 0);
    }
    let draft_path = ctx.root.join(format!("day/pm-{today}.md"));
    let Ok(_draft_lock) = lock::acquire_exact(&lock::lock_path(&draft_path)) else {
        return fail("could not lock today's draft");
    };
    let Ok(draft) = store.read_text(&draft_path, None, false) else {
        return fail("today's draft cannot be read");
    };
    let Some(draft) = draft else {
        return out(said, 0);
    };
    let (softer, lines, unsure) = correct(&draft, &page, own.as_deref(), &proofs);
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
    let locked = lock::with_lock(&folder.join("week.md"), || sync(ctx, store, today));
    Some(locked.unwrap_or_else(|_| fail("could not lock the week page")))
}
