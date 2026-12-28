//! The draft judge verdict and the gate on saving (issue #223). The judging
//! agent gives seven scores; a PASS leaves a record named by the hash of the
//! exact text, and an agent saves only a text that has one. The record and
//! the events hold no draft text. This is new in Rust: Python has neither.

use super::Ctx;
use crate::args::Parsed;
use crate::Outcome;
use careerbrew_policy::vectors::Out;
use careerbrew_policy::{access, Rules};
use std::io::IsTerminal;
use std::path::PathBuf;

/// The issue's criteria (a) to (g), in its order.
const CRITERIA: [&str; 7] = [
    "tag",
    "ask",
    "facts",
    "voice",
    "links",
    "value",
    "duplicate",
];
const RECORD: &str = "pass\n";

fn answer(stdout: String, code: i32) -> Option<Outcome> {
    Some(Outcome {
        stdout,
        stderr: String::new(),
        code,
        emit_event: true,
    })
}

fn fail(message: &str, code: i32) -> Option<Outcome> {
    answer(format!("error: {message} (breaks US-98)\n"), code)
}

/// One record per normalized text, so a trailing newline changes nothing.
fn record_path(ctx: &Ctx, text: &str) -> PathBuf {
    let digest = careerbrew_sessions::digest(&careerbrew_sessions::drafts::normalize(Some(text)));
    ctx.root
        .join("drafts")
        .join("pass")
        .join(format!("{digest}.txt"))
}

fn passed(ctx: &Ctx, text: &str) -> bool {
    super::rust10::work::vault().is_some_and(|vault| {
        let record = vault
            .store()
            .read_text(&record_path(ctx, text), None, false);
        matches!(record, Ok(Some(record)) if record == RECORD)
    })
}

/// The one line that stops an agent from saving a text with no PASS record;
/// None lets the save go on. A person is never stopped: only an agent host is
/// checked, and `--yes` at a real terminal passes there too.
pub(super) fn refusal(ctx: &Ctx, args: &Parsed, text: &str) -> Option<Outcome> {
    if ctx.env.caps.via != "agent" || passed(ctx, text) {
        return None;
    }
    if args.flag("yes") && std::io::stdin().is_terminal() && std::io::stdout().is_terminal() {
        return None;
    }
    fail(
        "this text has no PASS record: run `careerbrew draft judge ... --scores` on this exact file with a fresh judge, then save it",
        1,
    )
}

/// `tag=5,ask=4,...`: each criterion once, 1 to 5. The answer keeps the
/// criteria order and lists those under 4.
fn low_scores(scores: &str) -> Option<Vec<String>> {
    let mut given = [0u8; CRITERIA.len()];
    for part in scores.split(',') {
        let (name, score) = part.trim().split_once('=')?;
        let at = CRITERIA.iter().position(|known| *known == name)?;
        let score = score.parse::<u8>().ok().filter(|s| (1..=5).contains(s))?;
        if std::mem::replace(&mut given[at], score) != 0 {
            return None;
        }
    }
    if given.contains(&0) {
        return None;
    }
    Some(
        CRITERIA
            .iter()
            .zip(given)
            .filter(|(_, score)| *score < 4)
            .map(|(name, score)| format!("{name}={score}"))
            .collect(),
    )
}

/// True for a listed channel with no `owns` words.
fn owns_nothing(directory: &Out, channel: &str) -> bool {
    let Some(Out::List(channels)) = access::get(directory, "channels") else {
        return false;
    };
    channels
        .iter()
        .find(|row| matches!(access::get(row, "id"), Some(Out::Str(id)) if id == channel))
        .is_some_and(|row| match access::get(row, "owns") {
            None => true,
            Some(Out::List(words)) => words.is_empty(),
            Some(_) => false,
        })
}

/// A UTF-8 text file, or the error line that names it (never its path).
fn file_text(path: &str, what: &str) -> Result<String, Option<Outcome>> {
    let expanded = crate::events::expand_user(path, std::env::var("HOME").ok());
    expanded
        .and_then(|path| std::fs::read_to_string(path).ok())
        .ok_or_else(|| fail(&format!("could not read the {what} file as UTF-8 text"), 2))
}

fn event(ctx: &Ctx, status: &str) {
    use super::rust10::work::{emit, quote};
    emit(ctx, "draft.judge", &[("status", quote(status))]);
}

/// `careerbrew draft judge`. Without `--scores` it stays the mechanical check
/// of the channel and the mentions, and saves no PASS record.
pub(super) fn judge(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let Some(scores) = args.text("scores") else {
        let mut outcome = super::rust04::draft_judge(args)?;
        if outcome.code == 0 && ctx.env.caps.via == "agent" {
            outcome
                .stdout
                .push_str("draft judge: no PASS record without --scores, so it cannot be saved\n");
        }
        return Some(outcome);
    };
    scored(args, ctx, scores)
}

fn scored(args: &Parsed, ctx: &Ctx, scores: &str) -> Option<Outcome> {
    let Some(low) = low_scores(scores) else {
        return fail(
            &format!(
                "draft judge: --scores needs all of {}, each once from 1 to 5, as name=score,name=score",
                CRITERIA.join(", ")
            ),
            2,
        );
    };
    let (Some(draft), Some(channel), Some(directory)) = (
        args.text("draft"),
        args.text("channel"),
        args.text("directory"),
    ) else {
        return None;
    };
    let text = match file_text(draft, "draft") {
        Ok(text) => text,
        Err(outcome) => return outcome,
    };
    if careerbrew_sessions::drafts::normalize(Some(&text)).is_empty() {
        return fail("draft judge: the draft is empty", 2);
    }
    let directory = match super::rust04::load(directory) {
        Some(Ok(directory)) => directory,
        Some(Err(message)) => return fail(&message, 2),
        None => return fail("draft judge: could not read the directory file", 2),
    };
    let new_thread = args.flag("new_thread");
    let Ok(mut fails) = access::judge(&Rules::python(), &text, channel, &directory, new_thread)
    else {
        return fail("draft judge: the directory file has an unexpected shape", 2);
    };
    // A reply in an ordinary channel: a channel that lists no `owns` words is
    // not a support channel, so there is no topic for it to own.
    // A new thread keeps the check: the duplicate search needs the topic.
    if !new_thread && owns_nothing(&directory, channel) {
        let topic = format!("channel {channel} does not own the draft's topic");
        fails.retain(|fail| *fail != topic);
    }
    let Some(vault) = super::rust10::work::vault() else {
        return fail("draft judge: the PASS record needs the vault", 2);
    };
    let record = record_path(ctx, &text);
    if low.is_empty() && fails.is_empty() {
        if vault.store().write_text(&record, RECORD).is_err() {
            return fail("draft judge: could not save the PASS record", 1);
        }
        event(ctx, "pass");
        return answer(
            format!("draft judge: PASS for {channel} (saved for this exact text)\n"),
            0,
        );
    }
    // The latest verdict wins: an earlier PASS of this text ends here.
    if let Err(error) = std::fs::remove_file(&record) {
        if error.kind() != std::io::ErrorKind::NotFound {
            return fail("draft judge: could not drop the old PASS record", 1);
        }
    }
    event(ctx, "fail");
    if !low.is_empty() {
        let rewrite = args
            .text("rewrite")
            .and_then(|path| file_text(path, "rewrite").ok())
            .map(|new| careerbrew_sessions::drafts::normalize(Some(&new)));
        let old = careerbrew_sessions::drafts::normalize(Some(&text));
        if !rewrite.is_some_and(|new| !new.is_empty() && new != old) {
            return fail(
                &format!(
                    "draft judge: FAIL {}: a score under 4 needs --rewrite FILE with the judge's new text",
                    low.join(", ")
                ),
                2,
            );
        }
        fails.insert(0, low.join(", "));
    }
    fail(
        &format!(
            "draft judge: FAIL {} (revise, then use a fresh judge; never send)",
            fails.join("; ")
        ),
        1,
    )
}
