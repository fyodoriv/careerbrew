//! `careerbrew jobs profession set` and `check` (US-131): the writes of
//! `cmd_jobs_profession`, over the same code as the Job hunt page.

use super::*;
use careerbrew_career::py::{strip, upper};

/// Why a command wrote nothing.
pub enum Stop {
    /// An error `cli.main` catches: its lowercase class and message.
    Said(&'static str, String),
    /// Rust cannot answer as Python does.
    Refuse,
}

const NUMBERS: [&str; 6] = [
    "current_base",
    "current_total",
    "pay_floor",
    "hours_week",
    "hours_application",
    "weeks",
];
const TEXTS: [&str; 4] = ["education", "currency", "country", "place"];

fn said(message: impl Into<String>) -> Stop {
    Stop::Said("professionerror", message.into())
}

/// `profession.set_input`: one `KEY=VALUE` of your side, kept in
/// `jobs/profession.yaml`. An empty value removes the key.
pub fn set(ctx: &Context, pair: &str) -> Result<String, Stop> {
    let (key, value, has_sep) = match pair.split_once('=') {
        Some((key, value)) => (strip(key), strip(value), true),
        None => (strip(pair), "", false),
    };
    if !has_sep || !(NUMBERS.contains(&key) || TEXTS.contains(&key)) {
        let names: Vec<&str> = NUMBERS.iter().chain(TEXTS.iter()).copied().collect();
        return Err(said(format!(
            "use KEY=VALUE with one of: {}",
            names.join(", ")
        )));
    }
    let clean = if value.is_empty() {
        None
    } else {
        Some(cleaned(key, value)?)
    };
    let path = ctx.root.join(INPUTS);
    let folder = path.parent().ok_or(Stop::Refuse)?;
    std::fs::create_dir_all(folder).map_err(|_| Stop::Refuse)?;
    lock::with_lock(&path, || {
        let mut kept = yaml(ctx, INPUTS).map_err(|_| Stop::Refuse)?;
        let removed = clean.is_none();
        apply_inputs(&mut kept, vec![(Canon::Str(key.into()), clean)]);
        ctx.store()
            .write_yaml(&path, &Canon::Map(kept))
            .map_err(|_| Stop::Refuse)?;
        Ok(if removed {
            format!("{key} (removed)")
        } else {
            key.to_owned()
        })
    })
    .map_err(|_| Stop::Refuse)?
}

/// A number with a digit of another script has no plain value here. A run
/// asks this of every pair before it saves the first one.
pub fn foreign_number(pair: &str) -> bool {
    pair.split_once('=').is_some_and(|(key, value)| {
        NUMBERS.contains(&strip(key)) && value.chars().any(|c| !c.is_ascii() && c.is_numeric())
    })
}

fn cleaned(key: &str, value: &str) -> Result<Canon, Stop> {
    let clean = if key == "country" || key == "currency" {
        upper(value)
    } else {
        careerbrew_career::py::lower(value)
    };
    if NUMBERS.contains(&key) {
        if !crate::actions_run::number_text(value, false) {
            return Err(said(format!("{key} must be a number")));
        }
        // A digit of another script has no plain value here.
        let plain: String = value.chars().filter(|c| *c != '_').collect();
        let number: f64 = plain.parse().map_err(|_| Stop::Refuse)?;
        if !(number > 0.0 && number < 100_000_000.0) {
            return Err(said(format!("{key} must be above 0")));
        }
        return Ok(Canon::Float(number));
    }
    let allowed: Option<Vec<&str>> = match key {
        "education" => Some(rules::LEVELS.to_vec()),
        "country" => Some(rules::countries().iter().map(|c| c.code).collect()),
        "place" => Some(rules::PLACES.to_vec()),
        _ => None,
    };
    match allowed {
        Some(allowed) if !allowed.contains(&clean.as_str()) => Err(said(format!(
            "{key} must be one of: {}",
            allowed.join(", ")
        ))),
        None if !(clean.len() == 3 && clean.bytes().all(|b| b.is_ascii_uppercase())) => {
            Err(said("currency must be a three-letter code, such as CAD"))
        }
        _ => Ok(Canon::Str(clean)),
    }
}

/// The public question of `jobs profession check`.
pub struct Question<'a> {
    pub from: &'a str,
    pub to: &'a str,
    pub country: &'a str,
    pub place: &'a str,
    pub meanings: &'a [String],
    pub fresh: bool,
}

/// The page reads an empty country or place as its default. Python's command
/// refuses it, so it goes to the check as a value that no list holds.
fn or_refused(value: &str) -> &str {
    if value.is_empty() {
        "-"
    } else {
        value
    }
}

/// `profession.check`: reads the public sources, keeps your labels and saves
/// one report. Returns its id.
pub fn check(ctx: &Context, repo: &Path, question: &Question<'_>) -> Result<String, Stop> {
    let text = |value: &str| J::Str(value.to_owned());
    let body = vec![
        ("from".to_owned(), text(question.from)),
        ("to".to_owned(), text(question.to)),
        ("country".to_owned(), text(or_refused(question.country))),
        ("place".to_owned(), text(or_refused(question.place))),
        (
            "meanings".to_owned(),
            J::List(question.meanings.iter().map(|m| text(m)).collect()),
        ),
        ("fresh".to_owned(), J::Bool(question.fresh)),
        ("me".to_owned(), J::Obj(Vec::new())),
    ];
    // The country, the place and both names are checked before the words.
    checked_inputs(&body).map_err(failed)?;
    let terms = careerbrew_feed::sources::redaction_terms(&ctx.root).map_err(|_| Stop::Refuse)?;
    let words = std::iter::once(question.from)
        .chain(std::iter::once(question.to))
        .chain(question.meanings.iter().map(String::as_str))
        .collect::<Vec<_>>()
        .join("\n");
    careerbrew_policy::assert_clean(
        &careerbrew_policy::Rules::python(),
        &words,
        "a public job search",
        &terms,
    )
    .map_err(|error| Stop::Said("privacyerror", error.message))?;
    // One saved report that does not load would stop the save halfway, or the
    // print after it. Python takes the whole command, before any read.
    if !careerbrew_career::profession::all_load(&ctx.root, ctx) {
        return Err(Stop::Refuse);
    }
    match check_saved(ctx, repo, &body) {
        None if public::reader_missing(ctx, repo) => Err(Stop::Said(
            "careeropserror",
            "career-ops is not installed; run `careerbrew ops install`".to_owned(),
        )),
        None => Err(Stop::Refuse),
        Some(Err(error)) => Err(failed(error)),
        Some(Ok((id, _))) => Ok(id),
    }
}

/// Nothing is saved after a failure, so a server error goes to Python.
fn failed(error: Failure) -> Stop {
    if error.status >= 500 {
        return Stop::Refuse;
    }
    let reader = error.message.starts_with("career-ops")
        || error.message.starts_with("the posting reader")
        || error.message.starts_with("no job source");
    Stop::Said(
        if reader {
            "careeropserror"
        } else {
            "professionerror"
        },
        error.message,
    )
}
