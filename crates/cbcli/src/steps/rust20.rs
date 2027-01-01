//! Native CLI handlers owned by `rust-20` (see `steps/mod.rs`): the tutor's
//! cards, the public deck check, the Notion library and the drill item list.
//!
//! Every handler checks the files it reads first, in the vault's typed value
//! form (`Canon`), and refuses (Python then runs the command) on any shape
//! Python would read differently or crash on: a non-text field, a hidden or
//! non-file `*.yaml` entry, a malformed row, an unreadable or encrypted file
//! it cannot open, an unreadable machine role, or a redaction source that
//! could read differently from Python (`Ctx::say_terms`). A refusal always
//! comes before a write. Every line is redacted as Python's
//! `say` does.
//!
//! Left in Python, with the reason:
//! - `cards.grade` is served here (rust-28d) with the tutor crate's f64 port
//!   of py-fsrs 6.3.2's default scheduler (`careerbrew_tutor::fsrs`, also
//!   used by the web app). py-fsrs fuzzes a Review interval of 3 days or more
//!   with `random()` and gives a first review a wall-clock `card_id`; this
//!   port draws its fuzz from the same range and takes its own wall-clock
//!   id, so its parity test compares those two by range and every other
//!   field exactly. A `card-state.json` state that py-fsrs would rewrite
//!   differently (see `FsrsCard::from_canon`) refuses.
//! - `cards.review` reads answers from standard input and grades as
//!   `cards.grade` does. A file that fails a check after the first prompt
//!   ends the session with an error; Python never runs after a prompt.
//! - The Notion import seals both the output records and the input bundle
//!   when encryption is enabled (rust20_import.rs).
//! - `cards.stats` is served here, not through the domain crate's `stats`:
//!   Python orders tied topics by first card in deck-file order, while the
//!   domain crate sorts topics, so this module counts in Python's order
//!   itself.
//! - `drill.next` serves new learners and reads paired tutor cards and
//!   attempts through the vault for scheduling. An explicit ID skips scheduling.
//! - `drill.answer`: it writes FSRS cards through py-fsrs's scheduler, and
//!   `drill.speak` runs speech tools; no parity cases in this step yet.
//! - `cards.explain-queue` is served here, not through the domain crate's
//!   `explain_queue`: that one keeps JSON keys sorted, while Python keeps
//!   insertion key order. A prompt
//!   file with a carriage return (Python's universal newlines) refuses.
use super::{say_text, Ctx, Said};
use crate::args::Parsed;
use crate::interrupt::{Prompts, Reply};
use crate::Outcome;
use careerbrew_tutor::{
    fsrs,
    public::{best_match, comparison_key, comparison_keys, link_key, lookup_keys, SourceIds},
};
use careerbrew_vault::canon::Canon;
use std::path::{Path, PathBuf};

#[path = "rust20_import.rs"]
mod import;

/// The route keys this module serves. Each one must be routed `native` in
/// `config/native-routes.txt` and have a parity case in
/// `crates/cbcli/tests/step_rust20.rs`.
pub const COMMANDS: &[&str] = &[
    "study.next",
    "study.answer",
    "study.stats",
    "cards.next",
    "cards.grade",
    "cards.add",
    "cards.stats",
    "cards.unsuspend",
    "cards.public-check",
    "cards.explain-queue",
    "library.list",
    "library.show",
    "drill.list",
    "drill.next",
    "cards.review",
    "import.notion",
];

/// This module's entry in `super::STEPS`, collected by `build.rs`.
pub const STEP: super::Step = super::Step {
    id: "rust-20",
    commands: COMMANDS,
    run,
};

/// Runs one of `COMMANDS`; None refuses (exit 64) and Python runs it.
pub fn run(name: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    // The domain crates panic on a pinned clock they cannot parse; that is a
    // refusal here, and every handler reads its clock before any write.
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| serve(name, args, ctx)))
        .ok()
        .flatten()
}

fn serve(name: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    // `import.notion --check` prints fixed words and counts only: it reads
    // the redaction terms itself and refuses when one would match.
    let terms = if name == "import.notion" {
        Vec::new()
    } else {
        // Every line prints through `say`; the terms are read before any
        // write.
        ctx.say_terms()?
    };
    let vault = careerbrew_vault::transfer::Context::from_env().ok()?;
    if vault.root != ctx.root {
        return None;
    }
    let files = Files {
        root: ctx.root.clone(),
        vault: &vault,
    };
    // As in cli.main, only the repository check skips the role guard.
    if name != "cards.public-check" {
        let group = name.split_once('.')?.0;
        if let Some(message) = careerbrew_setup::machine::guard_decision(group, &files.role()?) {
            args.accept(&["check"]); // The role refuses the command.
            return ctx.python_error(name, "roleerror", &message);
        }
    }
    if matches!(
        name,
        "cards.grade"
            | "cards.review"
            | "cards.unsuspend"
            | "cards.add"
            | "study.answer"
            | "study.next"
    ) {
        args.accept(&["count", "correct", "confidence", "seconds", "deck", "tags"]);
        let tutor = files.root.join("tutor");
        if tutor.is_symlink() {
            return blocked("tutor");
        }
        if name.starts_with("study.") {
            for file in [
                "study-log.jsonl",
                "study-plan.json",
                "study-state.json",
                "study-model.json",
            ] {
                if tutor.join(file).is_symlink() {
                    return blocked(file);
                }
            }
        }
        if name != "cards.add" {
            for file in ["card-state.json", "card-meta.json", "card-reviews.jsonl"] {
                if tutor.join(file).is_symlink() {
                    return blocked(file);
                }
            }
        }
    }
    if matches!(
        name,
        "cards.next" | "cards.review" | "cards.unsuspend" | "study.answer" | "study.next"
    ) && pending(&files)
    {
        args.accept(&["count"]);
        if files.root.join("tutor").is_symlink() {
            return blocked("tutor");
        }
        let _lock = careerbrew_vault::lock::acquire_parent(&files.root.join(STATE)).ok()?;
        if let Err(path) = finish_grade(&files) {
            return blocked(path);
        }
    }
    let out = match name {
        "study.next" | "study.answer" | "study.stats" => {
            use careerbrew_tutor::study;
            let grade = if name == "study.answer" {
                Some(study::Grade {
                    id: args.text("id")?,
                    correct: args.text("correct")? == "yes",
                    confidence: args.int("confidence")?,
                    seconds: args.int("seconds"),
                })
            } else {
                None
            };
            let json = args.flag("json");
            let result = study::run(
                &files.root,
                &public_dir()?,
                &repo()?.join("knowledge/study/screen.yaml"),
                name == "study.stats",
                grade,
            );
            let mut out = match result {
                Ok(value) if json => ok(format!("{value}\n"), 0),
                Ok(value) => ok(format!("{value:#}\n"), 0),
                Err(error) => Some(Outcome {
                    code: 1,
                    stderr: format!("{}\n", error.message),
                    stdout: String::new(),
                    emit_event: true,
                }),
            }?;
            out.emit_event = name != "study.stats" && out.code == 0;
            Some(out)
        }
        "cards.public-check" => public_check(),
        "cards.next" if args.text("answer").is_some() => {
            return card_answer(args, &files, &terms);
        }
        "cards.next" => cards_next(args, &files),
        "cards.add" => cards_add(args, &files, ctx),
        "cards.grade" => cards_grade(args, &files, ctx),
        "cards.unsuspend" => cards_unsuspend(args, &files, ctx),
        "cards.stats" => cards_stats(&files),
        "cards.explain-queue" => explain_queue_cmd(args, &files, &terms),
        "library.list" => library_list(&files),
        "library.show" => library_show(args, &files, ctx),
        "drill.list" => drill_list(&files),
        "drill.next" => drill_next(args, &files),
        "cards.review" => cards_review(args, &files, ctx, &terms),
        "import.notion" => import_notion(args, &files, ctx),
        _ => None,
    }?;
    let how = match name {
        // `import.notion` checks its own text; `cards.review` redacts each
        // `say` text inside (its prompt is not one).
        "import.notion" | "cards.review" => return Some(out),
        // `--json` there is a plain `print`.
        "cards.explain-queue" if args.flag("json") => return Some(out),
        // One `say` text: one line after a write, a page, or a JSON text.
        "study.next"
        | "study.answer"
        | "study.stats"
        | "cards.add"
        | "cards.grade"
        | "cards.unsuspend"
        | "cards.explain-queue"
        | "library.show" => Said::One,
        "cards.next" | "drill.next" if args.flag("json") => Said::One,
        // One `say` per row, and no write: the guarded form.
        _ => Said::Unknown,
    };
    super::said(out, &terms, how)
}

fn ok(stdout: String, code: i32) -> Option<Outcome> {
    Some(Outcome {
        stdout,
        stderr: String::new(),
        code,
        emit_event: true,
    })
}

// ---------- typed value helpers ----------

/// The value of `key` in a map, as Python's dict keeps it (the last one).
fn get<'a>(value: &'a Canon, key: &str) -> Option<&'a Canon> {
    let Canon::Map(pairs) = value else {
        return None;
    };
    pairs
        .iter()
        .rev()
        .find(|(k, _)| matches!(k, Canon::Str(k) if k == key))
        .map(|(_, v)| v)
}

fn text<'a>(value: &'a Canon, key: &str) -> Option<&'a str> {
    match get(value, key) {
        Some(Canon::Str(text)) => Some(text),
        _ => None,
    }
}

/// A map with text keys and no key twice: the only maps checked here.
fn plain_map(value: &Canon) -> bool {
    let Canon::Map(pairs) = value else {
        return false;
    };
    let mut seen = std::collections::BTreeSet::new();
    pairs
        .iter()
        .all(|(k, _)| matches!(k, Canon::Str(k) if seen.insert(k.clone())))
}

/// Absent, or a list of text.
fn texts_or_absent(value: &Canon, key: &str) -> bool {
    match get(value, key) {
        None => true,
        Some(Canon::List(items)) => items.iter().all(|item| matches!(item, Canon::Str(_))),
        _ => false,
    }
}

fn texts(value: &Canon, key: &str) -> Vec<String> {
    match get(value, key) {
        Some(Canon::List(items)) => items
            .iter()
            .filter_map(|item| match item {
                Canon::Str(text) => Some(text.clone()),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// Characters Python's `str.split`/`str.strip` treat as space and Rust's
/// `split_whitespace`/`trim` do not (the four information separators).
fn odd_space(text: &str) -> bool {
    text.chars().any(|ch| ('\u{1c}'..='\u{1f}').contains(&ch))
}

/// `YYYY-MM-DDTHH:MM:SS[.ffffff]+HH:MM`: the stamp both `datetime.fromisoformat`
/// and RFC 3339 read the same way.
fn iso_stamp(text: &str) -> bool {
    let b = text.as_bytes();
    let digits = |range: std::ops::Range<usize>| b[range].iter().all(u8::is_ascii_digit);
    let head = b.len() >= 25
        && digits(0..4)
        && b[4] == b'-'
        && digits(5..7)
        && b[7] == b'-'
        && digits(8..10)
        && b[10] == b'T'
        && digits(11..13)
        && b[13] == b':'
        && digits(14..16)
        && b[16] == b':'
        && digits(17..19);
    if !head {
        return false;
    }
    let tail = match b.len() {
        25 => 19,
        32 if b[19] == b'.' && digits(20..26) => 26,
        _ => return false,
    };
    matches!(b[tail], b'+' | b'-')
        && digits(tail + 1..tail + 3)
        && b[tail + 3] == b':'
        && digits(tail + 4..tail + 6)
        && real_time(text)
}

/// The date and the time exist. Python refuses second 60 or month 13.
fn real_time(text: &str) -> bool {
    let at = |range: std::ops::Range<usize>| text.get(range).and_then(|t| t.parse::<u32>().ok());
    let real = || {
        let year = i32::try_from(at(0..4)?).ok().filter(|year| *year > 0)?;
        chrono::NaiveDate::from_ymd_opt(year, at(5..7)?, at(8..10)?)?.and_hms_opt(
            at(11..13)?,
            at(14..16)?,
            at(17..19)?,
        )
    };
    real().is_some()
}

/// `re.sub(r"[^a-z0-9]+", "-", text.casefold()).strip("-") or "card"`.
fn slug(value: &str) -> String {
    let folded = careerbrew_tutor::casefold(value);
    let mut out = String::new();
    let mut gap = false;
    for ch in folded.chars() {
        if ch.is_ascii_lowercase() || ch.is_ascii_digit() {
            if gap {
                out.push('-');
            }
            gap = false;
            out.push(ch);
        } else {
            gap = true;
        }
    }
    let out = out.trim_matches('-').to_owned();
    if out.is_empty() {
        "card".into()
    } else {
        out
    }
}

/// Python's `f"{value:<width}"` for text.
fn left(value: &str, width: usize) -> String {
    format!("{value:<width$}")
}

/// The repository whose `knowledge/` Python reads: the one the console
/// script names, else the checkout this binary was built from.
fn repo() -> Option<PathBuf> {
    match std::env::var("CAREERBREW_NATIVE_REPO") {
        Ok(repo) if repo.starts_with('/') => Some(PathBuf::from(repo)),
        Ok(_) => None,
        Err(_) => careerbrew_vault::checkout::program().canonicalize().ok(),
    }
}

/// `public.cards_dir()`: `CAREERBREW_PUBLIC_CARDS` when set and not empty.
fn public_dir() -> Option<PathBuf> {
    match std::env::var("CAREERBREW_PUBLIC_CARDS") {
        Ok(dir) if !dir.is_empty() => Some(PathBuf::from(dir)),
        Ok(_) | Err(std::env::VarError::NotPresent) => Some(repo()?.join("knowledge/cards")),
        Err(_) => None,
    }
}

/// `sorted(folder.glob("*.yaml")) if folder.is_dir() else []`, or None for
/// an entry Python and the domain crate could list differently (a hidden
/// name, a non-file, a name that is not UTF-8).
fn yaml_files(folder: &Path) -> Option<Vec<PathBuf>> {
    if !folder.is_dir() {
        return Some(Vec::new());
    }
    let mut names = Vec::new();
    for entry in std::fs::read_dir(folder).ok()? {
        let entry = entry.ok()?;
        let name = entry.file_name().into_string().ok()?;
        if !name.ends_with(".yaml") {
            continue;
        }
        // A link to nothing, as an editor's lock: Python reads no card from it.
        let missing = std::fs::metadata(entry.path())
            .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound);
        if missing {
            continue;
        }
        if name.starts_with('.') || !entry.path().is_file() {
            return None;
        }
        names.push(name);
    }
    names.sort();
    Some(names.into_iter().map(|name| folder.join(name)).collect())
}

/// A repo file Python reads with a plain YAML load (no vault).
fn repo_yaml(path: &Path) -> Option<Canon> {
    let raw = match std::fs::read(path) {
        Ok(raw) => raw,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Some(Canon::Null),
        Err(_) => return None,
    };
    if raw.starts_with(careerbrew_vault::MAGIC) {
        return None;
    }
    careerbrew_vault::json_yaml::yaml_read(&String::from_utf8(raw).ok()?).ok()
}

/// `(data or {}).get(key, [])` for a document that must be a map: the list
/// of maps under `key`, or None when Python would crash on it.
fn rows_of(data: &Canon, key: &str) -> Option<Vec<Canon>> {
    let empty = match data {
        Canon::Null => true,
        Canon::List(items) => items.is_empty(),
        Canon::Str(text) => text.is_empty(),
        _ => false,
    };
    if empty {
        return Some(Vec::new());
    }
    if !plain_map(data) {
        return None;
    }
    match get(data, key) {
        None => Some(Vec::new()),
        Some(Canon::List(items)) if items.iter().all(plain_map) => Some(items.clone()),
        _ => None,
    }
}

struct Files<'a> {
    root: PathBuf,
    vault: &'a careerbrew_vault::transfer::Context,
}

impl Files<'_> {
    /// A data-root file through the vault; `Null` when it is missing.
    fn yaml(&self, relative: &str) -> Option<Canon> {
        self.yaml_at(&self.root.join(relative))
    }

    fn yaml_at(&self, path: &Path) -> Option<Canon> {
        self.vault.store().read_yaml(path, Canon::Null, false).ok()
    }

    fn json(&self, relative: &str) -> Option<Canon> {
        self.vault
            .store()
            .read_json(&self.root.join(relative), Canon::Null, false)
            .ok()
    }

    fn jsonl(&self, relative: &str) -> Option<Vec<Canon>> {
        self.vault
            .store()
            .read_jsonl(&self.root.join(relative), false)
            .ok()
    }

    /// Leave machine records with an ambiguous shape to Python.
    fn role(&self) -> Option<String> {
        let info = self.yaml("machine.yaml")?;
        let role = match &info {
            Canon::Null => None,
            Canon::List(items) if items.is_empty() => None,
            data if plain_map(data) => get(data, "role"),
            _ => return None,
        };
        match role {
            Some(Canon::Str(role)) => Some(role.clone()),
            None => Some("personal".to_owned()),
            Some(_) => None,
        }
    }

    /// The owner's decks (`tutor/decks/*.yaml`): every card a map with text
    /// `id`, `question` and `topic`, and `tags` a list of text.
    fn decks_ok(&self) -> Option<()> {
        for path in yaml_files(&self.root.join("tutor/decks"))? {
            for card in rows_of(&self.yaml_at(&path)?, "cards")? {
                for key in ["id", "question", "topic"] {
                    text(&card, key)?;
                }
                if !texts_or_absent(&card, "tags") {
                    return None;
                }
            }
        }
        Some(())
    }

    /// The public deck and the owner's private explanations, in the shapes
    /// `all_cards` and `explanation_for` read.
    fn public_ok(&self, public: &Path) -> Option<()> {
        for path in yaml_files(public)? {
            for card in rows_of(&repo_yaml(&path)?, "cards")? {
                for key in ["id", "question", "answer", "topic"] {
                    text(&card, key)?;
                }
                if !texts_or_absent(&card, "tags") || !texts_or_absent(&card, "match") {
                    return None;
                }
            }
        }
        let private = self.yaml("tutor/private-explanations.yaml")?;
        for card in rows_of(&private, "cards")? {
            if !texts_or_absent(&card, "match") {
                return None;
            }
        }
        Some(())
    }

    /// `tutor/card-meta.json`: missing, or a map whose `suspended` is a list
    /// of text and whose `lapse_base` is a map.
    fn meta(&self) -> Option<Canon> {
        let meta = self.json("tutor/card-meta.json")?;
        if meta == Canon::Null {
            return Some(Canon::Map(Vec::new()));
        }
        if !plain_map(&meta) || !texts_or_absent(&meta, "suspended") {
            return None;
        }
        match get(&meta, "lapse_base") {
            None => {}
            Some(base) if plain_map(base) => {}
            Some(_) => return None,
        }
        Some(meta)
    }

    /// `tutor/card-reviews.jsonl`: maps with a text `card`, a boolean (or
    /// absent) `first` and `lapse`, and an ISO stamp wherever `first` is set.
    fn reviews_ok(&self) -> Option<Vec<Canon>> {
        let rows = self.jsonl("tutor/card-reviews.jsonl")?;
        for row in &rows {
            if !plain_map(row) {
                return None;
            }
            text(row, "card")?;
            for key in ["first", "lapse"] {
                match get(row, key) {
                    None | Some(Canon::Bool(_)) => {}
                    Some(_) => return None,
                }
            }
            if matches!(get(row, "first"), Some(Canon::Bool(true))) && !iso_stamp(text(row, "at")?)
            {
                return None;
            }
        }
        Some(rows)
    }

    /// `settings.yaml`'s `cards_new_per_day`: absent or a whole number.
    fn settings_ok(&self) -> Option<()> {
        let settings = self.yaml("settings.yaml")?;
        let empty = matches!(&settings, Canon::Null)
            || matches!(&settings, Canon::List(items) if items.is_empty());
        if empty {
            return Some(());
        }
        if !plain_map(&settings) {
            return None;
        }
        match get(&settings, "cards_new_per_day") {
            None => Some(()),
            Some(Canon::Int(value)) => value.to_string().parse::<i64>().ok().map(|_| ()),
            Some(_) => None,
        }
    }
}

// ---------- cards ----------

// Hand-edited YAML can store an unquoted numeric answer.
fn answer_text(card: &serde_json::Value) -> Option<String> {
    let value = card.get("answer")?;
    (value.is_string() || value.is_number()).then(|| careerbrew_tutor::text(Some(value)))
}

/// Reveal one card without changing the queue or recording a grade.
fn card_answer(args: &Parsed, files: &Files, terms: &[String]) -> Option<Outcome> {
    let id = args.text("answer")?;
    let json = args.flag("json");
    args.accept(&["count"]);
    let public = public_dir()?;
    files.decks_ok()?;
    files.public_ok(&public)?;
    let cards = careerbrew_tutor::cards::all_cards(&files.root, &public).ok()?;
    let Some((card, answer)) = cards
        .get(id)
        .and_then(|card| Some((card, answer_text(card)?)))
    else {
        return ok(
            say_text(
                "No answer found. Run careerbrew cards next for a card ID.",
                terms,
            ),
            1,
        );
    };
    let explanation = match card.get("explanation").and_then(serde_json::Value::as_str) {
        Some(text) if !text.trim().is_empty() => text.to_owned(),
        _ => {
            let found = careerbrew_tutor::public::explanation_for(
                &files.root,
                &public,
                card["question"].as_str()?,
            )
            .ok()
            .flatten();
            careerbrew_tutor::text(found.as_ref().and_then(|row| row.get("explanation")))
        }
    };
    // Redact before escaping newlines or quotes for JSON.
    let answer = careerbrew_policy::outputs::redact(&answer, terms);
    let explanation = careerbrew_policy::outputs::redact(&explanation, terms);
    let text = if json {
        let mut row = serde_json::json!({"answer": answer});
        if !explanation.is_empty() {
            row["explanation"] = explanation.into();
        }
        row.to_string()
    } else if explanation.is_empty() {
        answer
    } else {
        format!("{answer}\n{explanation}")
    };
    ok(format!("{text}\n"), 0)
}

fn cards_next(args: &Parsed, files: &Files) -> Option<Outcome> {
    let count = usize::try_from(args.int("count")?).ok()?;
    let rows = queue_rows(files, count)?;
    let mut out = String::new();
    if args.flag("json") {
        if rows.is_empty() {
            out.push_str("[]");
        } else {
            out.push_str("[\n");
            for (at, row) in rows.iter().enumerate() {
                out.push_str("  {\n");
                for (index, key) in ["id", "topic", "mode", "question"].iter().enumerate() {
                    out.push_str("    ");
                    crate::render::py_string(key, &mut out);
                    out.push_str(": ");
                    crate::render::py_string(&row[index], &mut out);
                    out.push_str(if index < 3 { ",\n" } else { "\n" });
                }
                out.push_str(if at + 1 < rows.len() {
                    "  },\n"
                } else {
                    "  }\n"
                });
            }
            out.push(']');
        }
        out.push('\n');
    } else {
        for [id, topic, mode, question, _] in &rows {
            out.push_str(&format!("[{mode}] {topic}  ({id})  {question}\n"));
        }
        out.push_str(&format!(
            "{} card(s) queued. Review: careerbrew cards review\n",
            rows.len()
        ));
    }
    ok(out, 0)
}

/// `cards review`: question, recall, answer, grade. Python runs the command
/// only when a file fails its checks before the first prompt.
fn cards_review(args: &Parsed, files: &Files, ctx: &Ctx, terms: &[String]) -> Option<Outcome> {
    let count = args.int("count")?;
    // Some review rows need fields read only by the session summary.
    stats(files, false)?;
    let mut first = if count > 0 {
        // Check the saved review before loading or caching the public links.
        clock_ok(files)?;
        lapse_base(&files.meta()?)?;
        card_states(files)?;
        Some(queue_rows(files, 1)?)
    } else {
        None
    };
    let show = |text: &str| {
        use std::io::Write;
        let mut out = std::io::stdout().lock();
        // A closed pipe must not stop a grade from being saved.
        let _ = out.write_all(text.as_bytes()).and_then(|()| out.flush());
    };
    let say = |text: &str| show(&say_text(text, terms));
    let stopped = || {
        say("error: could not read or save the cards; run `careerbrew cards review` again");
        ok(String::new(), 1)
    };
    // A line in lower case without its margins; None at the end of input.
    // Ctrl-C ends the session here as the end of input does: Python catches
    // both and prints the summary.
    let prompts = Prompts::start();
    let ask = |prompt: &str| {
        show(prompt);
        match prompts.read() {
            Reply::Line(line) => Some(line.trim().to_lowercase()),
            Reply::End | Reply::Interrupted => None,
        }
    };
    let mut done = 0;
    while done < count {
        let rows = match first.take() {
            Some(rows) => rows,
            None => match queue_rows(files, 1) {
                Some(rows) => rows,
                None => return stopped(),
            },
        };
        let Some([id, topic, mode, question, answer]) = rows.first() else {
            break;
        };
        say(&format!("[{mode}] {topic}  ({id})"));
        say(&format!("Q: {question}"));
        match ask("Answer from memory (out loud or on paper), then press Enter to see the answer (q quits)... ") {
            None => {
                say("");
                break;
            }
            Some(line) if line == "q" => break,
            Some(_) => {}
        }
        say(&format!("A: {answer}"));
        let picked = loop {
            let prompt = "How well did you recall it? 1 again, 2 hard, 3 good, 4 easy (q quits): ";
            match ask(prompt).as_deref() {
                None => {
                    say("");
                    break None;
                }
                Some("1") => break Some(("again", 1)),
                Some("2") => break Some(("hard", 2)),
                Some("3") => break Some(("good", 3)),
                Some("4") => break Some(("easy", 4)),
                Some("q") => break None,
                Some(_) => {}
            }
        };
        let Some((name, rating)) = picked else {
            break;
        };
        let graded = match grade_card(files, ctx, id, name, rating) {
            Some(Ok(grade)) => grade,
            Some(Err(out)) => return Some(out),
            None => return stopped(),
        };
        let suffix = if graded.leech {
            "; leech: suspended until you rewrite it (careerbrew cards unsuspend)"
        } else {
            ""
        };
        say(&format!("next review {}{suffix}", graded.due_day));
        done += 1;
    }
    let Some((_, due_now, reviewed_today)) = stats(files, true) else {
        return stopped();
    };
    say(&format!(
        "session done: {done} card(s); due now {due_now}, reviewed today {reviewed_today}"
    ));
    ok(String::new(), 0)
}

/// `cards.queue(limit=count)` as `[id, topic, mode, question, answer]` rows, after
/// every file it reads is checked.
fn queue_rows(files: &Files, count: usize) -> Option<Vec<[String; 5]>> {
    let public = public_dir()?;
    files.decks_ok()?;
    files.public_ok(&public)?;
    files.meta()?;
    files.reviews_ok()?;
    files.settings_ok()?;
    let at = careerbrew_tutor::now();
    let topics = careerbrew_web::teach_view::practice_topics(files.vault, repo()?, public.clone())?;
    let queue =
        careerbrew_tutor::cards::queue(&files.root, &public, at, None, count, &topics).ok()?;
    let mut rows = Vec::new();
    for card in &queue {
        let get = |key: &str| match careerbrew_tutor::field(card, key) {
            Some(value) if value.is_string() => Some(careerbrew_tutor::text(Some(value))),
            _ => None,
        };
        rows.push([
            get("id")?,
            get("topic")?,
            get("mode")?,
            get("question")?,
            answer_text(card)?,
        ]);
    }
    Some(rows)
}

struct NowClock;

impl careerbrew_vault::events::Clock for NowClock {
    fn stamp(&self) -> String {
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        crate::events::stamp(secs)
    }

    fn version(&self) -> String {
        crate::events::version().to_owned()
    }
}

/// `events.emit(event, status=...)`; a failed log write is ignored, as the
/// command's own write already happened.
fn emit(root: &Path, event: &str, status: &str) {
    emit_fields(
        root,
        event,
        vec![(Canon::Str("status".into()), Canon::Str(status.into()))],
    );
}

/// `events.emit(event, **fields)`, with the same rule as `emit`.
fn emit_fields(root: &Path, event: &str, fields: Vec<(Canon, Canon)>) {
    let fields = Canon::Map(fields);
    let _ = careerbrew_vault::events::emit(
        root,
        std::env::var("CAREERBREW_EVENTS").ok().as_deref(),
        event,
        &fields,
        &NowClock,
    );
}

fn cards_add(args: &Parsed, files: &Files, ctx: &Ctx) -> Option<Outcome> {
    let question = args.text("question")?;
    let answer = args.text("answer")?;
    let tags: Vec<String> = args
        .text("tags")?
        .split(',')
        .filter(|tag| !tag.is_empty())
        .map(str::to_owned)
        .collect();
    let deck = args.text("deck")?;
    if [question, answer].iter().any(|text| odd_space(text)) {
        return None;
    }
    for (text, what) in [(question, "a question"), (answer, "an answer")] {
        if text.trim().is_empty() {
            return ctx.python_error("cards.add", "valueerror", &format!("a card needs {what}"));
        }
    }
    let name = slug(deck);
    let path = files.root.join(format!("tutor/decks/{name}.yaml"));
    if files.root.join("tutor/decks").is_symlink() || path.is_symlink() {
        return blocked("decks");
    }
    // The `tutor/` lock that a grade and `tutor refresh apply` take, so no
    // card of another session is lost (#3142).
    let _decks =
        careerbrew_vault::lock::acquire_parent(&files.root.join("tutor/card-meta.json")).ok()?;
    let data = files.yaml_at(&path)?;
    let mut pairs = match &data {
        Canon::Null => vec![(Canon::Str("cards".into()), Canon::List(Vec::new()))],
        Canon::List(items) if items.is_empty() => {
            vec![(Canon::Str("cards".into()), Canon::List(Vec::new()))]
        }
        Canon::Map(pairs) if plain_map(&data) => pairs.clone(),
        _ => return None,
    };
    let id = format!("{name}-{}", &careerbrew_tutor::digest(question)[..10]);
    let old = match get(&Canon::Map(pairs.clone()), "cards") {
        None => Vec::new(),
        Some(Canon::List(items)) => items.clone(),
        Some(_) => return None,
    };
    let mut cards = Vec::new();
    for card in old {
        if !plain_map(&card) {
            return None;
        }
        match get(&card, "id")? {
            Canon::Str(old_id) if *old_id == id => {}
            _ => cards.push(card),
        }
    }
    let topic = careerbrew_tutor::casefold(tags.first().map_or("general", String::as_str));
    cards.push(Canon::Map(vec![
        (Canon::Str("id".into()), Canon::Str(id.clone())),
        (
            Canon::Str("question".into()),
            Canon::Str(question.trim().into()),
        ),
        (
            Canon::Str("answer".into()),
            Canon::Str(answer.trim().into()),
        ),
        (Canon::Str("topic".into()), Canon::Str(topic)),
        (
            Canon::Str("tags".into()),
            Canon::List(tags.into_iter().map(Canon::Str).collect()),
        ),
    ]));
    match pairs
        .iter_mut()
        .find(|(k, _)| matches!(k, Canon::Str(k) if k == "cards"))
    {
        Some((_, value)) => *value = Canon::List(cards),
        None => pairs.push((Canon::Str("cards".into()), Canon::List(cards))),
    }
    // `store.write_yaml` is `yaml.safe_dump(sort_keys=False,
    // allow_unicode=True)`; a value the port cannot prove identical refuses.
    let yaml = crate::pyyaml::safe_dump(&Canon::Map(pairs))?;
    std::fs::create_dir_all(path.parent()?).ok()?;
    files.vault.store().write_text(&path, &yaml).ok()?;
    emit(&files.root, "cards.add", "ok");
    ok(format!("added card {id} to deck {name}\n"), 0)
}

fn cards_unsuspend(args: &Parsed, files: &Files, ctx: &Ctx) -> Option<Outcome> {
    let id = args.text("id")?;
    let public = public_dir()?;
    files.decks_ok()?;
    files.public_ok(&public)?;
    files.meta()?;
    files.reviews_ok()?;
    let cards = careerbrew_tutor::cards::all_cards(&files.root, &public).ok()?;
    if !cards.contains_key(id) {
        return ctx.python_key_error("cards.unsuspend", &format!("unknown card {id}"));
    }
    // A grade suspends a leech under this lock, so the list is read again.
    let meta_path = files.root.join("tutor/card-meta.json");
    let _review = careerbrew_vault::lock::acquire_parent(&meta_path).ok()?;
    let meta = files.meta()?;
    let reviews = files.reviews_ok()?;
    let suspended: std::collections::BTreeSet<String> = texts(&meta, "suspended")
        .into_iter()
        .filter(|known| known != id)
        .collect();
    let lapses = reviews
        .iter()
        .filter(|row| text(row, "card") == Some(id))
        .filter(|row| matches!(get(row, "lapse"), Some(Canon::Bool(true))))
        .count();
    let Canon::Map(mut pairs) = meta else {
        return None;
    };
    let list = Canon::List(suspended.into_iter().map(Canon::Str).collect());
    set(&mut pairs, "suspended", list);
    let mut base = match get(&Canon::Map(pairs.clone()), "lapse_base") {
        Some(Canon::Map(base)) => base.clone(),
        _ => Vec::new(),
    };
    set(&mut base, id, Canon::Int(lapses.into()));
    set(&mut pairs, "lapse_base", Canon::Map(base));
    files
        .vault
        .store()
        .write_json(&meta_path, &Canon::Map(pairs))
        .ok()?;
    ok(format!("{id} is back in the queue\n"), 0)
}

/// `mapping[key] = value`: replace in place, else append.
fn set(pairs: &mut Vec<(Canon, Canon)>, key: &str, value: Canon) {
    match pairs
        .iter_mut()
        .find(|(k, _)| matches!(k, Canon::Str(k) if k == key))
    {
        Some((_, old)) => *old = value,
        None => pairs.push((Canon::Str(key.into()), value)),
    }
}

/// Python's `datetime.isoformat()` of a UTC instant in microseconds.
fn utc_iso(micros: i64) -> String {
    let secs = micros.div_euclid(1_000_000);
    let frac = micros.rem_euclid(1_000_000);
    let days = secs.div_euclid(86_400);
    let rest = secs.rem_euclid(86_400);
    // Civil date from days since 1970-01-01 (H. Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    let mut out = format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    );
    if frac != 0 {
        out.push_str(&format!(".{frac:06}"));
    }
    out.push_str("+00:00");
    out
}

/// An instant in microseconds since the epoch.
fn micros_of(stamp: &str) -> Option<i64> {
    let at = careerbrew_tutor::parse_at(stamp).ok()?;
    Some(at.timestamp() * 1_000_000 + i64::from(at.timestamp_subsec_micros()))
}

/// `cards.stats()` as `cmd_cards_stats` prints it. Every row Python reads
/// is checked first; a shape where Python would crash or read differently
/// refuses.
fn cards_stats(files: &Files) -> Option<Outcome> {
    let (out, _, _) = stats(files, true)?;
    ok(out, 0)
}

/// `cards.stats()` as `cmd_cards_stats` prints it, with the `due_now` and
/// `reviewed_today` counts `cmd_cards_review` prints.
fn stats(files: &Files, cache_links: bool) -> Option<(String, usize, usize)> {
    let public = public_dir()?;
    files.decks_ok()?;
    files.public_ok(&public)?;
    let meta = files.meta()?;
    let reviews = files.reviews_ok()?;
    files.settings_ok()?;
    clock_ok(files)?;

    // `all_cards()` in dict order: a later card with a known id replaces the
    // value but keeps the first position.
    type Cards = std::collections::HashMap<String, (String, String)>;
    fn put(ids: &mut Vec<String>, cards: &mut Cards, id: String, topic: String, question: String) {
        if !cards.contains_key(&id) {
            ids.push(id.clone());
        }
        cards.insert(id, (topic, question));
    }
    let mut ids: Vec<String> = Vec::new();
    let mut cards = Cards::new();
    for path in yaml_files(&files.root.join("tutor/decks"))? {
        for card in rows_of(&files.yaml_at(&path)?, "cards")? {
            put(
                &mut ids,
                &mut cards,
                text(&card, "id")?.to_owned(),
                text(&card, "topic")?.to_owned(),
                text(&card, "question")?.to_owned(),
            );
        }
    }
    let mine: std::collections::BTreeSet<String> = cards
        .values()
        .flat_map(|(_, question)| lookup_keys(question))
        .collect();
    let links = if cache_links {
        careerbrew_tutor::links::read(&files.root, &public)
    } else {
        careerbrew_tutor::links::read_only(&files.root, &public)
    }
    .ok()?;
    let mut public_cards = Vec::new();
    for path in yaml_files(&public)? {
        public_cards.extend(rows_of(&repo_yaml(&path)?, "cards")?);
    }
    for mut card in public_cards {
        careerbrew_tutor::links::overlay_canon(&mut card, &links);
        let question = text(&card, "question")?;
        let hashes = comparison_keys(question, texts(&card, "match"));
        if hashes.iter().all(|hash| !mine.contains(hash)) {
            put(
                &mut ids,
                &mut cards,
                text(&card, "id")?.to_owned(),
                text(&card, "topic")?.to_owned(),
                question.to_owned(),
            );
        }
    }

    // `_states()`: falsy is empty, else a map of FSRS card maps whose `due`
    // (and any `last_review`) is an aware ISO stamp; the domain crate must
    // read every state too, as `Card.from_dict` does.
    let raw = files.json("tutor/card-state.json")?;
    let mut due: std::collections::HashMap<String, i64> = std::collections::HashMap::new();
    if !falsy(&raw) {
        if !plain_map(&raw) {
            return None;
        }
        let Canon::Map(pairs) = &raw else {
            return None;
        };
        for (key, state) in pairs {
            let Canon::Str(id) = key else {
                return None;
            };
            if !plain_map(state) {
                return None;
            }
            let stamp = text(state, "due")?;
            if !iso_stamp(stamp) {
                return None;
            }
            match get(state, "last_review")? {
                Canon::Str(last) if iso_stamp(last) => {}
                value if falsy(value) => {}
                _ => return None,
            }
            due.insert(id.clone(), micros_of(stamp)?);
        }
        let parsed = careerbrew_tutor::cards::states(&files.root).ok()?;
        if parsed.len() != due.len() {
            return None;
        }
    }
    let suspended: std::collections::BTreeSet<String> =
        texts(&meta, "suspended").into_iter().collect();

    let now = careerbrew_tutor::now();
    let at = now.timestamp() * 1_000_000 + i64::from(now.timestamp_subsec_micros());
    // Python reads each card day with `astimezone()`: the machine zone.
    let zone = careerbrew_tutor::astimezone_zone();
    let local = now.with_timezone(&zone);
    let today = local.date_naive();
    let offset = (local.naive_local() - now.naive_utc()).num_seconds();
    let end_of_day = today
        .and_hms_micro_opt(23, 59, 59, 999_999)?
        .and_utc()
        .timestamp_micros()
        - offset * 1_000_000;
    let since = utc_iso(at - 30 * 86_400 * 1_000_000);

    // Every review row: a text `at` in an aware ISO shape (`_day` parses it);
    // a recent row also needs `rating` and `topic`, which Python indexes.
    let mut days = std::collections::BTreeSet::new();
    let mut reviewed_today = 0usize;
    let mut recent = Vec::new();
    for row in &reviews {
        let stamp = text(row, "at")?;
        if !iso_stamp(stamp) {
            return None;
        }
        let day = careerbrew_tutor::parse_at(stamp)
            .ok()?
            .with_timezone(&zone)
            .date_naive();
        reviewed_today += usize::from(day == today);
        days.insert(day);
        if stamp >= since.as_str() && cards.contains_key(text(row, "card")?) {
            get(row, "topic")?;
            recent.push(get(row, "rating")?);
        }
    }
    let retention = if recent.is_empty() {
        "n/a".to_owned()
    } else {
        let kept = recent
            .iter()
            .filter(|rating| !matches!(rating, Canon::Str(r) if r == "again"))
            .count();
        let value = careerbrew_projects::python_round(kept as f64 / recent.len() as f64, 3);
        format!("{:.0}%", value * 100.0)
    };
    let mut streak = 0usize;
    let mut day = if days.contains(&today) {
        today
    } else {
        today.pred_opt()?
    };
    while days.contains(&day) {
        streak += 1;
        day = day.pred_opt()?;
    }

    let is_due = |id: &str, bound: i64| {
        due.get(id)
            .is_some_and(|when| !suspended.contains(id) && *when <= bound)
    };
    let mut topics: Vec<(String, usize, usize, usize)> = Vec::new();
    for id in &ids {
        let topic = &cards[id].0;
        let at_row = match topics.iter().position(|row| &row.0 == topic) {
            Some(index) => index,
            None => {
                topics.push((topic.clone(), 0, 0, 0));
                topics.len() - 1
            }
        };
        let row = &mut topics[at_row];
        row.1 += 1;
        row.2 += usize::from(is_due(id, at));
        row.3 += usize::from(!due.contains_key(id));
    }
    let new = ids.iter().filter(|id| !due.contains_key(*id)).count();
    let due_now = ids.iter().filter(|id| is_due(id, at)).count();
    let due_today = ids.iter().filter(|id| is_due(id, end_of_day)).count();
    let leeches = suspended
        .iter()
        .filter(|id| cards.contains_key(*id))
        .count();
    let mut out = format!(
        "cards {}  new {new}  due now {due_now}  due today {due_today}  reviewed today {reviewed_today}  retention (30 d) {retention}  streak {streak} d  leeches {leeches}\n",
        ids.len()
    );
    topics.sort_by_key(|row| std::cmp::Reverse(row.1));
    for (topic, total, due, new) in topics.iter().take(12) {
        out.push_str(&format!(
            "  {} {total:>4} cards  {due:>3} due  {new:>4} new\n",
            left(topic, 24)
        ));
    }
    Some((out, due_now, reviewed_today))
}

/// `public.check()`: every committed card passes lint and ids are unique.
fn public_check() -> Option<Outcome> {
    let public = public_dir()?;
    for path in yaml_files(&public)? {
        for card in rows_of(&repo_yaml(&path)?, "cards")? {
            text(&card, "id")?;
            for key in ["id", "question", "answer", "explanation", "topic"] {
                match get(&card, key) {
                    None | Some(Canon::Null) => {}
                    Some(Canon::Str(value)) if !odd_space(value) => {}
                    Some(_) => return None,
                }
            }
        }
    }
    let samples =
        careerbrew_tutor::public::sample_companies(&repo()?.join("knowledge/companies")).ok()?;
    let problems = careerbrew_tutor::public::check_with(&public, &samples).ok()?;
    let total = careerbrew_tutor::public::load(&public).ok()?.len();
    let mut out = String::new();
    for problem in &problems {
        out.push_str(problem);
        out.push('\n');
    }
    out.push_str(&format!(
        "public cards: {total} card(s), {} problem(s)\n",
        problems.len()
    ));
    ok(out, i32::from(!problems.is_empty()))
}

// ---------- explain queue ----------

/// `public.PERSONAL_TOPICS`: behavioural answers never leave as hints.
const PERSONAL_TOPICS: &[&str] = &[
    "behavioural",
    "behavioral",
    "leadership",
    "tech lead",
    "business/product",
];

/// One explain-queue item, its keys in Python's insertion order.
struct Item {
    source_id: String,
    question: String,
    topic: String,
    hint: String,
    reason: String,
    rewrite: Option<String>,
    private: bool,
}

/// Python's `json.dumps` string form with `ensure_ascii=False`.
fn json_text(text: &str, out: &mut String) {
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '\u{0}'..='\u{1f}' => out.push_str(&format!("\\u{:04x}", ch as u32)),
            _ => out.push(ch),
        }
    }
    out.push('"');
}

/// `json.dumps(items, indent=1, ensure_ascii=False)`.
fn items_json(items: &[&Item]) -> String {
    if items.is_empty() {
        return "[]".into();
    }
    let mut out = String::from("[\n");
    for (at, item) in items.iter().enumerate() {
        let mut pairs = vec![
            ("source_id", Some(item.source_id.as_str())),
            ("question", Some(item.question.as_str())),
            ("topic", Some(item.topic.as_str())),
            ("hint", Some(item.hint.as_str())),
            ("reason", Some(item.reason.as_str())),
        ];
        if let Some(rewrite) = &item.rewrite {
            pairs.push(("rewrite", Some(rewrite.as_str())));
        }
        if item.private {
            pairs.push(("private", None));
        }
        out.push_str(" {\n");
        for (index, (key, value)) in pairs.iter().enumerate() {
            out.push_str("  ");
            json_text(key, &mut out);
            out.push_str(": ");
            match value {
                Some(value) => json_text(value, &mut out),
                None => out.push_str("true"),
            }
            out.push_str(if index + 1 < pairs.len() { ",\n" } else { "\n" });
        }
        out.push_str(if at + 1 < items.len() {
            " },\n"
        } else {
            " }\n"
        });
    }
    out.push(']');
    out
}

/// `store.read_json(path, {}) or {}` that the queue only looks keys up in:
/// a falsy value is empty, a plain map is kept, anything else refuses.
fn lookup_map(value: Canon) -> Option<Canon> {
    if falsy(&value) {
        return Some(Canon::Map(Vec::new()));
    }
    plain_map(&value).then_some(value)
}

fn has_key(map: &Canon, key: &str) -> bool {
    get(map, key).is_some()
}

/// `p.get("match") or [qhash(p["question"])]`, first item.
fn source_of(card: &Canon, sources: &SourceIds) -> String {
    texts(card, "match")
        .into_iter()
        .next()
        .unwrap_or_else(|| sources.id(text(card, "question").unwrap_or("")))
}

/// `public.explain_queue()` in Python's order, or None when Python could
/// read a file differently or crash on it.
fn explain_queue(files: &Files, terms: &[String]) -> Option<(Vec<Item>, String)> {
    use std::collections::{HashMap, HashSet};
    let repo = repo()?;
    let public_dir = public_dir()?;
    // The public deck: the shapes `load`, `by_match`, `all_cards` and `lint`
    // read, with no character Python and Rust split or strip differently.
    let mut public = Vec::new();
    let links = careerbrew_tutor::links::read(&files.root, &public_dir).ok()?;
    for path in yaml_files(&public_dir)? {
        for mut card in rows_of(&repo_yaml(&path)?, "cards")? {
            for key in ["id", "question", "answer", "topic"] {
                text(&card, key)?;
            }
            for key in ["id", "question", "answer", "explanation", "topic"] {
                match get(&card, key) {
                    None | Some(Canon::Null) => {}
                    Some(Canon::Str(value)) if !odd_space(value) => {}
                    Some(_) => return None,
                }
            }
            if !texts_or_absent(&card, "tags") || !texts_or_absent(&card, "match") {
                return None;
            }
            careerbrew_tutor::links::overlay_canon(&mut card, &links);
            public.push(card);
        }
    }
    // `prompt_version()`: Python's text read turns `\r` into `\n`.
    let prompt = std::fs::read_to_string(repo.join("prompts/card-explainer.md")).ok()?;
    if prompt.contains('\r') {
        return None;
    }
    let version = careerbrew_tutor::digest(&prompt)[..8].to_owned();
    // Private explanations.
    let private = rows_of(&files.yaml("tutor/private-explanations.yaml")?, "cards")?;
    for card in &private {
        for key in ["id", "question", "topic"] {
            text(card, key)?;
        }
        if !texts_or_absent(card, "match") {
            return None;
        }
    }
    let skip = lookup_map(files.json("tutor/public-skipped.json")?)?;
    let flagged = lookup_map(files.json("tutor/explanation-flags.json")?)?;
    // `_lapses()`: "again" reviews per card id.
    let mut lapses: HashMap<String, usize> = HashMap::new();
    for row in files.jsonl("tutor/card-reviews.jsonl")? {
        if !plain_map(&row) {
            return None;
        }
        if matches!(get(&row, "rating"), Some(Canon::Str(rating)) if rating == "again") {
            *lapses.entry(text(&row, "card")?.to_owned()).or_default() += 1;
        }
    }
    // `cards.all_cards()`: deck files in name order, a later id replacing
    // an earlier one in place, then public cards the owner lacks.
    let mut all: Vec<(String, Canon, String)> = Vec::new();
    for path in yaml_files(&files.root.join("tutor/decks"))? {
        let deck = path.file_stem()?.to_str()?.to_owned();
        for card in rows_of(&files.yaml_at(&path)?, "cards")? {
            for key in ["id", "question", "topic"] {
                text(&card, key)?;
            }
            match get(&card, "answer") {
                None | Some(Canon::Str(_)) => {}
                Some(_) => return None,
            }
            let id = text(&card, "id")?.to_owned();
            match all.iter_mut().find(|(known, _, _)| *known == id) {
                Some((_, old, old_deck)) => {
                    *old = card;
                    old_deck.clone_from(&deck);
                }
                None => all.push((id, card, deck.clone())),
            }
        }
    }
    let mine: HashSet<String> = all
        .iter()
        .flat_map(|(_, card, _)| lookup_keys(text(card, "question").unwrap_or("")))
        .collect();
    for card in &public {
        let hashes = comparison_keys(text(card, "question")?, texts(card, "match"));
        if hashes.iter().all(|hash| !mine.contains(hash)) {
            let id = text(card, "id")?.to_owned();
            match all.iter_mut().find(|(known, _, _)| *known == id) {
                Some((_, old, deck)) => {
                    *old = card.clone();
                    *deck = "public".into();
                }
                None => all.push((id, card.clone(), "public".into())),
            }
        }
    }
    let mut sources = SourceIds::default();
    for (_, card, deck) in &all {
        if deck != "public" {
            sources.include_private(text(card, "question")?);
        }
    }
    for card in public.iter().chain(&private) {
        sources.saved(text(card, "id")?, text(card, "question")?);
    }
    // Direct questions take precedence over saved links.
    let mut covered: HashMap<String, usize> = HashMap::new();
    for (at, card) in public.iter().enumerate() {
        for hash in texts(card, "match") {
            covered.insert(link_key(text(card, "question")?, hash), at);
        }
    }
    for (at, card) in public.iter().enumerate() {
        covered.insert(comparison_key(text(card, "question")?), at);
    }
    let private_done: HashSet<String> = private
        .iter()
        .flat_map(|card| {
            sources.private_links(
                text(card, "question").unwrap_or(""),
                texts(card, "match"),
                text(card, "source_key"),
            )
        })
        .collect();
    let mut items: Vec<Item> = Vec::new();
    let mut seen = HashSet::new();
    for (_, card, deck) in &all {
        if deck == "public" {
            continue;
        }
        let question = text(card, "question")?;
        let topic = text(card, "topic")?;
        let (hash, personal_skip) = sources.queue_source(question, |id| has_key(&skip, id));
        let keys = lookup_keys(question);
        if !seen.insert(keys[0].clone()) {
            continue;
        }
        if personal_skip {
            if !sources
                .private_keys(question, &keys)
                .iter()
                .any(|key| private_done.contains(key))
            {
                items.push(Item {
                    source_id: hash,
                    question: question.to_owned(),
                    topic: topic.to_owned(),
                    hint: String::new(),
                    reason: "personal: explain privately".into(),
                    rewrite: None,
                    private: true,
                });
            }
            continue;
        }
        match best_match(&keys, |key| covered.get(key)) {
            None => {
                let personal =
                    PERSONAL_TOPICS.contains(&careerbrew_tutor::casefold(topic).as_str());
                let hint = if personal {
                    String::new()
                } else {
                    careerbrew_policy::outputs::cut(text(card, "answer").unwrap_or(""), 1500, terms)
                };
                items.push(Item {
                    source_id: hash,
                    question: question.to_owned(),
                    topic: topic.to_owned(),
                    hint,
                    reason: "new".into(),
                    rewrite: None,
                    private: false,
                });
            }
            Some(&at) if lapses.get(text(card, "id")?).copied().unwrap_or(0) >= 3 => {
                let pub_card = &public[at];
                items.push(Item {
                    source_id: hash,
                    question: text(pub_card, "question")?.to_owned(),
                    topic: text(pub_card, "topic")?.to_owned(),
                    hint: String::new(),
                    reason: "learners keep failing it: make it clearer".into(),
                    rewrite: Some(text(pub_card, "id")?.to_owned()),
                    private: false,
                });
            }
            Some(_) => {}
        }
    }
    let rewrites =
        |items: &[Item], id: &str| items.iter().any(|item| item.rewrite.as_deref() == Some(id));
    for card in public.iter().chain(&private) {
        let id = text(card, "id")?;
        let Some(flag) = get(&flagged, id) else {
            continue;
        };
        if rewrites(&items, id) {
            continue;
        }
        if !plain_map(flag) {
            return None;
        }
        let note = text(flag, "note")?;
        items.push(Item {
            source_id: source_of(card, &sources),
            question: text(card, "question")?.to_owned(),
            topic: text(card, "topic")?.to_owned(),
            hint: String::new(),
            reason: format!("a reader reported: {note}"),
            rewrite: Some(id.to_owned()),
            private: id.starts_with("me-"),
        });
    }
    // Lint the same validated rows used for matching. A second read can
    // see a different deck and make the native command refuse the queue.
    for card in &public {
        let id = text(card, "id")?;
        // A public card names it `explainer`, a private one `prompt`.
        let written = get(card, "explainer").or_else(|| get(card, "prompt"));
        let current = matches!(written, Some(Canon::Str(prompt)) if *prompt == version);
        let why = if current {
            let problems =
                careerbrew_tutor::public::lint(&careerbrew_setup::value::from_canon(card));
            if problems.is_empty() {
                String::new()
            } else {
                format!("fails lint: {}", problems.join("; "))
            }
        } else {
            "written with an older prompt".into()
        };
        if !why.is_empty() && !rewrites(&items, id) {
            items.push(Item {
                source_id: source_of(card, &sources),
                question: text(card, "question")?.to_owned(),
                topic: text(card, "topic")?.to_owned(),
                hint: String::new(),
                reason: why,
                rewrite: Some(id.to_owned()),
                private: false,
            });
        }
    }
    let order = |item: &Item| u8::from(item.reason == "new") * 2;
    items.sort_by(|a, b| {
        order(a)
            .cmp(&order(b))
            .then_with(|| a.topic.cmp(&b.topic))
            .then_with(|| a.question.cmp(&b.question))
    });
    Some((items, version))
}

/// `cmd_cards_explain_queue`.
fn explain_queue_cmd(args: &Parsed, files: &Files, terms: &[String]) -> Option<Outcome> {
    use crate::args::Value;
    let count = args.int("count")?;
    let offset = match args.get("offset") {
        Value::Missing => 0,
        Value::Int(offset) => *offset,
        _ => return None,
    };
    let topic = match args.get("topic") {
        Value::Missing => "",
        Value::Text(topic) => topic.as_str(),
        _ => return None,
    };
    // Python's negative slice bounds count from the end: not served.
    let start = usize::try_from(offset).ok()?;
    let count = usize::try_from(count).ok()?;
    let (items, version) = explain_queue(files, terms)?;
    let mut out = String::new();
    if args.flag("json") {
        let folded = careerbrew_tutor::casefold(topic);
        let shown: Vec<&Item> = items
            .iter()
            .filter(|item| topic.is_empty() || item.topic == folded)
            .skip(start)
            .take(count)
            .collect();
        out.push_str(&items_json(&shown));
    } else {
        let mut by: std::collections::BTreeMap<&str, usize> = std::collections::BTreeMap::new();
        for item in &items {
            *by.entry(item.reason.as_str()).or_default() += 1;
        }
        let parts: Vec<String> = by
            .iter()
            .map(|(reason, n)| format!("{reason}: {n}"))
            .collect();
        out.push_str(&format!(
            "explain queue: {} card(s) {} · prompt {version}",
            items.len(),
            parts.join(", ")
        ));
    }
    out.push('\n');
    ok(out, 0)
}

// ---------- library ----------

/// `library/notion/index.json`: a list of maps with text `id`, `section`,
/// `title` and `file`.
fn library_entries(files: &Files) -> Option<Vec<Canon>> {
    let entries = match files.json("library/notion/index.json")? {
        Canon::Null => return Some(Vec::new()),
        Canon::List(items) => items,
        _ => return None,
    };
    for entry in &entries {
        if !plain_map(entry) {
            return None;
        }
        for key in ["id", "section", "title", "file"] {
            text(entry, key)?;
        }
    }
    Some(entries)
}

fn library_list(files: &Files) -> Option<Outcome> {
    let mut out = String::new();
    for entry in library_entries(files)? {
        let id: String = text(&entry, "id")?.chars().take(8).collect();
        out.push_str(&format!(
            "{} {id}  {}\n",
            left(text(&entry, "section")?, 9),
            text(&entry, "title")?
        ));
    }
    ok(out, 0)
}

fn library_show(args: &Parsed, files: &Files, ctx: &Ctx) -> Option<Outcome> {
    let id = args.text("id")?;
    let entries = library_entries(files)?;
    // `notion_import.page(id)` takes the first entry with an id: two entries
    // with one id could pick another file than the prefix match found.
    let mut ids = std::collections::BTreeSet::new();
    if !entries.iter().all(|entry| ids.insert(text(entry, "id"))) {
        return None;
    }
    let found = entries
        .iter()
        .find(|entry| text(entry, "id") == Some(id))
        .or_else(|| {
            entries
                .iter()
                .find(|entry| text(entry, "id").is_some_and(|known| known.starts_with(id)))
        });
    let Some(entry) = found else {
        let message = format!("no library page {id} (see careerbrew library list)");
        return ctx.python_key_error("library.show", &message);
    };
    let file = Path::new(text(entry, "file")?);
    let plain = !file.as_os_str().is_empty()
        && file
            .components()
            .all(|part| matches!(part, std::path::Component::Normal(_)));
    if !plain {
        return None;
    }
    let markdown = files
        .vault
        .store()
        .read_text(
            &files.root.join("library/notion").join(file),
            Some(""),
            false,
        )
        .ok()?
        .unwrap_or_default();
    ok(format!("# {}\n\n{markdown}\n", text(entry, "title")?), 0)
}

// ---------- drill ----------

/// `tutor.items()`: base topics, plugin knowledge, then generated gap items.
/// Plugin resource forms the native resolver cannot read go to Python.
fn drill_sources(repo: &Path, files: &Files) -> Option<Vec<(Vec<Canon>, String)>> {
    if repo.join("knowledge/knowledge").exists() {
        return None;
    }
    let mut sources = vec![(
        rows_of(&repo_yaml(&repo.join("knowledge/topics.yaml"))?, "items")?,
        "base".to_owned(),
    )];
    let plugins = careerbrew_setup::redaction::installed()?;
    for (origin, file) in careerbrew_setup::redaction::plugin_resources(&plugins, "knowledge")? {
        if matches!(
            file.extension().and_then(|ext| ext.to_str()),
            Some("yaml" | "yml")
        ) {
            sources.push((rows_of(&repo_yaml(&file)?, "items")?, origin));
        }
    }
    sources.push((
        rows_of(&files.yaml("tutor/gap-items.yaml")?, "items")?,
        "generated".to_owned(),
    ));
    Some(sources)
}

fn drill_list(files: &Files) -> Option<Outcome> {
    let mut items = std::collections::BTreeMap::new();
    let sources = drill_sources(&repo()?, files)?;
    for (rows, origin) in sources {
        for item in rows {
            let id = text(&item, "id")?.to_owned();
            let topic = text(&item, "topic")?.to_owned();
            let round = text(&item, "round")?.to_owned();
            items.insert(id, (topic, round, origin.clone()));
        }
    }
    let mut out = String::new();
    for (id, (topic, round, origin)) in items {
        out.push_str(&format!(
            "{} {} {} {origin}\n",
            left(&id, 28),
            left(&topic, 18),
            left(&round, 14)
        ));
    }
    ok(out, 0)
}

// ---------- drill next ----------

/// Python's truth value for a plain value.
fn falsy(value: &Canon) -> bool {
    match value {
        Canon::Null => true,
        Canon::Bool(value) => !value,
        Canon::Int(value) => value.to_string() == "0",
        Canon::Float(value) => *value == 0.0,
        Canon::Str(text) => text.is_empty(),
        Canon::List(items) => items.is_empty(),
        Canon::Map(pairs) => pairs.is_empty(),
        Canon::Date(_) | Canon::DateTime(_) => false,
    }
}

/// `YYYY-MM-DDTHH:MM[:SS]`, with `Z` or `+HH:MM` only after seconds: the
/// pinned clock forms Python and the domain crate read the same way.
/// Returns whether it carries an offset (then Python reads no zone).
fn pin_shape(pin: &str) -> Option<bool> {
    let b = pin.as_bytes();
    let digits = |range: std::ops::Range<usize>| b[range].iter().all(u8::is_ascii_digit);
    if b.len() < 16
        || !(digits(0..4)
            && b[4] == b'-'
            && digits(5..7)
            && b[7] == b'-'
            && digits(8..10)
            && b[10] == b'T'
            && digits(11..13)
            && b[13] == b':'
            && digits(14..16))
    {
        return None;
    }
    let seconds = b.len() >= 19 && b[16] == b':' && digits(17..19);
    let tail = &b[if seconds { 19 } else { 16 }..];
    match tail {
        [] => Some(false),
        _ if !seconds => None,
        [b'Z'] => Some(true),
        [sign, h1, h2, b':', m1, m2]
            if matches!(sign, b'+' | b'-')
                && [h1, h2, m1, m2].iter().all(|d| d.is_ascii_digit()) =>
        {
            Some(true)
        }
        _ => None,
    }
}

/// A zone name that Python's `ZoneInfo` (the system zone files) and the
/// domain crate both resolve to the same zone.
pub(super) fn zone_ok(name: &str, resolved: &str) -> bool {
    let plain = !name.is_empty()
        && !name.starts_with('/')
        && name.split('/').all(|part| {
            !part.is_empty()
                && part != "."
                && part != ".."
                && part
                    .chars()
                    .all(|ch| ch.is_ascii_alphanumeric() || "_-+".contains(ch))
        });
    plain && resolved == name && Path::new("/usr/share/zoneinfo").join(name).is_file()
}

const LOCALTIME: &str = "/etc/localtime";

/// `calendar.now()` reads without an error: a pinned clock in a form both
/// sides read, and a zone setting Python's `ZoneInfo` loads. None refuses.
fn clock_ok(files: &Files) -> Option<()> {
    let zone_read = match careerbrew_vault::clock::read() {
        Err(std::env::VarError::NotPresent) => true,
        Ok(pin) => !pin_shape(&pin)?,
        Err(_) => return None,
    };
    if zone_read {
        let settings = files.yaml("settings.yaml")?;
        let configured = if falsy(&settings) {
            None
        } else if plain_map(&settings) {
            match get(&settings, "timezone") {
                None | Some(Canon::Null) => None,
                Some(Canon::Str(name)) if name.is_empty() => None,
                Some(Canon::Str(name)) => Some(name.clone()),
                Some(_) => return None,
            }
        } else {
            return None;
        };
        match configured {
            Some(name) => {
                // A Mac finds the zone file whatever the case of its name.
                let zone = careerbrew_tutor::local_zone(&files.root).name();
                if !name.eq_ignore_ascii_case(zone) || !zone_ok(zone, zone) {
                    return None;
                }
            }
            None => {
                let tz = std::env::var("TZ").unwrap_or_default();
                let name = tz.trim_start_matches(':');
                // An empty `TZ` reads `/etc/localtime` on both sides.
                // `ZoneInfo` takes no path, so both sides warn and use UTC
                // for the clock; `stats` reads saved times in the file's zone.
                if !name.is_empty()
                    && name != LOCALTIME
                    && !zone_ok(name, careerbrew_tutor::system_zone().name())
                {
                    return None;
                }
            }
        }
    }
    // A pin the domain crate cannot read panics: `run` makes it a refusal.
    let _ = careerbrew_teacher::now_local(&files.root);
    Some(())
}

/// A value `json.dumps` writes the way `dump` does: text, whole numbers,
/// booleans, null, and lists and text-keyed maps of them.
fn dumpable(value: &Canon, floats: bool) -> bool {
    match value {
        // `render::py_string` escapes DEL, which `json.dumps` keeps.
        Canon::Str(text) => !text.contains('\u{7f}'),
        Canon::Null | Canon::Bool(_) | Canon::Int(_) => true,
        Canon::List(items) => items.iter().all(|item| dumpable(item, floats)),
        Canon::Map(pairs) => {
            plain_map(value)
                && pairs.iter().all(|(key, item)| {
                    matches!(key, Canon::Str(key) if !key.contains('\u{7f}'))
                        && dumpable(item, floats)
                })
        }
        Canon::Float(value) => floats && value.is_finite(),
        Canon::Date(_) | Canon::DateTime(_) => false,
    }
}

/// Preserve insertion order and the ASCII escaping of Python's default encoder.
pub(super) fn indented_json(value: &Canon) -> Option<String> {
    checked_indented_json(value, false)
}

pub(super) fn indented_json_with_finite_floats(value: &Canon) -> Option<String> {
    checked_indented_json(value, true)
}

fn checked_indented_json(value: &Canon, floats: bool) -> Option<String> {
    if !dumpable(value, floats) {
        return None;
    }
    let mut json = String::new();
    dump(value, 0, &mut json);
    Some(json)
}

/// `json.dumps(value, indent=2)` (ASCII only) for a `dumpable` value.
fn dump(value: &Canon, level: usize, out: &mut String) {
    let pad = |level: usize| "  ".repeat(level);
    match value {
        Canon::Null => out.push_str("null"),
        Canon::Bool(true) => out.push_str("true"),
        Canon::Bool(false) => out.push_str("false"),
        Canon::Int(value) => out.push_str(&value.to_string()),
        Canon::Str(text) => crate::render::py_string(text, out),
        Canon::List(items) if items.is_empty() => out.push_str("[]"),
        Canon::List(items) => {
            out.push_str("[\n");
            for (at, item) in items.iter().enumerate() {
                out.push_str(&pad(level + 1));
                dump(item, level + 1, out);
                out.push_str(if at + 1 < items.len() { ",\n" } else { "\n" });
            }
            out.push_str(&pad(level));
            out.push(']');
        }
        Canon::Map(pairs) if pairs.is_empty() => out.push_str("{}"),
        Canon::Map(pairs) => {
            out.push_str("{\n");
            for (at, (key, item)) in pairs.iter().enumerate() {
                out.push_str(&pad(level + 1));
                if let Canon::Str(key) = key {
                    crate::render::py_string(key, out);
                }
                out.push_str(": ");
                dump(item, level + 1, out);
                out.push_str(if at + 1 < pairs.len() { ",\n" } else { "\n" });
            }
            out.push_str(&pad(level));
            out.push('}');
        }
        Canon::Float(value) => {
            out.push_str(&careerbrew_vault::json_yaml::python_json_float(*value))
        }
        Canon::Date(_) | Canon::DateTime(_) => {}
    }
}

/// `tutor.rubrics()`: base files followed by plugin files. The last file wins.
fn rubrics(repo: &Path) -> Option<Vec<(String, Canon)>> {
    let dir = repo.join("knowledge/rubrics");
    let mut out: Vec<(String, Canon)> = Vec::new();
    let mut names = Vec::new();
    if dir.is_dir() {
        for entry in std::fs::read_dir(&dir).ok()? {
            let entry = entry.ok()?;
            let name = entry.file_name().into_string().ok()?;
            if !(name.ends_with(".yaml") || name.ends_with(".yml")) {
                continue;
            }
            // A hidden name's suffix differs in `pathlib`; such a file goes to
            // Python.
            if name.starts_with('.') {
                return None;
            }
            if entry.path().is_file() {
                names.push(name);
            }
        }
    }
    names.sort();
    let mut paths: Vec<_> = names.iter().map(|name| dir.join(name)).collect();
    let plugins = careerbrew_setup::redaction::installed()?;
    paths.extend(
        careerbrew_setup::redaction::plugin_resources(&plugins, "rubrics")?
            .into_iter()
            .map(|(_, path)| path)
            .filter(|path| {
                matches!(
                    path.extension().and_then(|ext| ext.to_str()),
                    Some("yaml" | "yml")
                )
            }),
    );
    for path in paths {
        let data = repo_yaml(&path)?;
        let data = if falsy(&data) {
            Canon::Map(Vec::new())
        } else if plain_map(&data) {
            data
        } else {
            return None;
        };
        let stem = path.file_stem()?.to_str()?;
        let id = match get(&data, "id") {
            None => stem.to_owned(),
            Some(Canon::Str(id)) => id.clone(),
            Some(_) => return None,
        };
        match out.iter_mut().find(|(known, _)| *known == id) {
            Some((_, old)) => *old = data,
            None => out.push((id, data)),
        }
    }
    Some(out)
}

/// Return the selected id and mode. Keep the original ordered fields
/// for Python's JSON output. Never create a key while reading history.
fn next_drill(
    files: &Files,
    items: &[(String, Canon)],
    focus: &[String],
    ai: bool,
    history: [bool; 2],
) -> Option<Option<(String, String)>> {
    use careerbrew_setup::value::from_canon;
    let mut cards = std::collections::BTreeMap::new();
    let mut attempts = Vec::new();
    if history[0] {
        let raw = files.json("tutor/cards.json")?;
        if !plain_map(&raw) {
            return None;
        }
        let Canon::Map(rows) = raw else {
            return None;
        };
        for (id, row) in rows {
            let Canon::Str(id) = id else {
                return None;
            };
            let card = fsrs::CardState::from_json(&from_canon(&row)).ok()?;
            cards.insert(id, card);
        }
    }
    if history[1] {
        for row in files.jsonl("tutor/attempts.jsonl")? {
            text(&row, "item")?;
            let attempt = from_canon(&row);
            if !(0.0..=1.0).contains(&attempt["score"].as_f64()?) {
                return None;
            }
            attempts.push(attempt);
        }
    }
    let bank = items
        .iter()
        .map(|(id, item)| (id.clone(), from_canon(item)))
        .collect();
    // AI lessons use the bank's file order to put the worked example first.
    let order = items.iter().map(|(id, _)| id.clone()).collect::<Vec<_>>();
    let selected = careerbrew_tutor::engine::select_next(
        &bank,
        &order,
        &cards,
        focus,
        careerbrew_tutor::now(),
        || Ok(ai),
        || Ok(attempts),
    )
    .ok()?;
    match selected {
        None => Some(None),
        Some(item) => Some(Some((
            item["id"].as_str()?.to_owned(),
            item["mode"].as_str()?.to_owned(),
        ))),
    }
}

/// Sessions use the learner's target topics without the job strategy.
pub(super) fn session_drill(
    vault: &careerbrew_vault::transfer::Context,
    items: &[(String, Canon)],
) -> Option<Option<(String, String)>> {
    let files = Files {
        root: vault.root.clone(),
        vault,
    };
    scheduled_drill(&files, items, &Canon::Null)
}

fn scheduled_drill(
    files: &Files,
    items: &[(String, Canon)],
    plan: &Canon,
) -> Option<Option<(String, String)>> {
    clock_ok(files)?;
    let present = |name: &str| match files.root.join(name).symlink_metadata() {
        Ok(meta) if meta.is_file() => Some(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(false),
        _ => None,
    };
    let history = [
        present("tutor/cards.json")?,
        present("tutor/attempts.jsonl")?,
    ];
    let ai = super::rust21::drill_ai_goal(files.vault)?;
    let settings = files.yaml("settings.yaml")?;
    if !matches!(settings, Canon::Null) && !plain_map(&settings) {
        return None;
    }
    let layers;
    let saved = match get(&settings, "target_level") {
        Some(value) => Some(value),
        None => {
            layers = careerbrew_career::strategy::team_layers(&files.root)?;
            layers.get("target_level").map(|(value, _)| value)
        }
    };
    let level = match saved {
        None => "",
        Some(Canon::Str(level)) => level.as_str(),
        _ => return None,
    };
    let mut focus = careerbrew_tutor::engine::target_topics(level);
    if !falsy(plan) {
        if !plain_map(plan) {
            return None;
        }
        match get(plan, "skill_gaps") {
            None => {}
            Some(Canon::List(gaps)) => {
                for gap in gaps {
                    match gap {
                        Canon::List(pair) if pair.len() == 2 => match &pair[0] {
                            Canon::Str(skill) => focus.push(skill.clone()),
                            _ => return None,
                        },
                        _ => return None,
                    }
                }
            }
            Some(_) => return None,
        }
    }
    next_drill(files, items, &focus, ai, history)
}

fn drill_next(args: &Parsed, files: &Files) -> Option<Outcome> {
    let repo = repo()?;
    let tutor = files.root.join("tutor");
    match tutor.symlink_metadata() {
        Ok(meta) if meta.is_dir() => {}
        // A linked folder is read and written through, as Python does.
        Ok(meta) if meta.is_symlink() && tutor.is_dir() => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        _ => return None,
    }
    // A later item with a known id replaces the value in place.
    let mut items: Vec<(String, Canon)> = Vec::new();
    let sources = drill_sources(&repo, files)?;
    for (rows, origin) in sources {
        for item in rows {
            let id = text(&item, "id")?.to_owned();
            text(&item, "topic")?;
            let Canon::Map(mut pairs) = item else {
                return None;
            };
            set(&mut pairs, "origin", Canon::Str(origin.clone()));
            let item = Canon::Map(pairs);
            match items.iter_mut().find(|(known, _)| *known == id) {
                Some((_, old)) => *old = item,
                None => items.push((id, item)),
            }
        }
    }
    // Python looks up an explicit item before it loads any scheduling data.
    if let Some(id) = args.text("item").filter(|id| !id.is_empty()) {
        let (out, code) = match items.iter().find(|(key, _)| key == id) {
            Some((_, item)) => (drill_item(args, &repo, id, item, "learn")?, 0),
            None => ("unknown item (see `careerbrew drill list`)\n".to_owned(), 1),
        };
        std::fs::create_dir_all(tutor).ok()?;
        return ok(out, code);
    }
    let selected = scheduled_drill(files, &items, &files.json("jobs/strategy.json")?)?;
    let out = match selected {
        None => "nothing due and no new items. Come back when reviews are due.\n".to_owned(),
        Some((id, mode)) => {
            let (_, item) = items.iter().find(|(key, _)| *key == id)?;
            drill_item(args, &repo, &id, item, &mode)?
        }
    };
    // `paths.sub` makes the parents of the files Python reads; after every
    // check, so a refusal never follows it.
    for dir in ["jobs", "tutor"] {
        std::fs::create_dir_all(files.root.join(dir)).ok()?;
    }
    ok(out, 0)
}

/// The printed next item: `json.dumps` with `--json`, else `_print_item`
/// and the grading hint.
fn drill_item(args: &Parsed, repo: &Path, id: &str, item: &Canon, mode: &str) -> Option<String> {
    let Canon::Map(mut pairs) = item.clone() else {
        return None;
    };
    set(&mut pairs, "mode", Canon::Str(mode.into()));
    let rubric_id = text(item, "rubric")?;
    let rubrics = rubrics(repo)?;
    let (_, rubric) = rubrics.iter().find(|(known, _)| known == rubric_id)?;
    let Some(Canon::List(criteria)) = get(rubric, "criteria") else {
        return None;
    };
    if args.flag("json") {
        let mut public = Vec::new();
        for criterion in criteria {
            let mut fields = Vec::new();
            for key in ["id", "text"] {
                set(&mut fields, key, Canon::Str(text(criterion, key)?.into()));
            }
            public.push(Canon::Map(fields));
        }
        set(&mut pairs, "criteria", Canon::List(public));
    }
    let item = Canon::Map(pairs);
    if args.flag("json") {
        let mut out = indented_json(&item)?;
        out.push('\n');
        return Some(out);
    }
    let mut out = String::new();
    let topic = text(&item, "topic")?;
    let round = text(&item, "round")?;
    let prompt = text(&item, "prompt")?;
    let teach = match get(&item, "teach") {
        None | Some(Canon::Null) => None,
        Some(Canon::Str(teach)) if teach.is_empty() => None,
        Some(Canon::Str(teach)) => Some(teach.as_str()),
        Some(_) => return None,
    };
    let mut parts = Vec::new();
    for criterion in criteria {
        if !plain_map(criterion) {
            return None;
        }
        parts.push(format!(
            "{}: {}",
            text(criterion, "id")?,
            text(criterion, "text")?
        ));
    }
    out.push_str(&format!(
        "[{mode}] {id} \u{b7} topic: {topic} \u{b7} round: {round}\n"
    ));
    if let Some(teach) = teach.filter(|_| mode == "learn") {
        out.push_str(&format!("Lesson: {teach}\n"));
    }
    out.push_str(&format!("Question: {prompt}\n"));
    out.push_str(&format!("Rubric (binary): {}\n", parts.join("; ")));
    out.push_str(&format!(
        "grade with: careerbrew drill answer {id} --met <criterion,ids>\n"
    ));
    Some(out)
}

// ---------- notion import check ----------

/// `notion_import.KINDS` with each kind's `REQUIRED` keys.
const NOTION_KINDS: &[(&str, &[&str])] = &[
    ("pages", &["id", "title"]),
    ("jobs", &["id", "title"]),
    ("flashcards", &["id"]),
    ("plan", &["id", "goal"]),
    ("skills", &["id", "name"]),
    ("stories", &["id", "title"]),
    ("past_job", &["id", "title"]),
];

/// A falsy document read as `x or []` / `x or {}`.
fn empty_doc(value: &Canon) -> bool {
    matches!(value, Canon::Null)
        || matches!(value, Canon::List(items) if items.is_empty())
        || matches!(value, Canon::Map(pairs) if pairs.is_empty())
}

/// `notion_import.load(folder)`: the rows of each kind, in the shape `check`
/// reads the same way here (a map with each required key and a text `id`),
/// or the message of the error Python raises for a damaged bundle. None for
/// what neither covers: Python reads it.
fn notion_bundle(files: &Files, folder: &Path) -> Option<Result<Vec<Vec<Canon>>, String>> {
    let read = |name: &str| {
        files
            .vault
            .store()
            .read_json(&folder.join(name), Canon::Null, false)
            .ok()
    };
    let manifest = read("manifest.json")?;
    if !matches!(manifest, Canon::Map(_)) {
        let name = folder.file_name()?.to_str()?;
        return Some(Err(format!(
            "no manifest.json in {name}/ (the notion-import skill writes it)"
        )));
    }
    if !plain_map(&manifest) {
        return None;
    }
    let counts = match get(&manifest, "counts") {
        Some(counts @ Canon::Map(_)) if plain_map(counts) => Some(counts),
        Some(Canon::Map(_)) => return None,
        _ => None,
    };
    let count = |kind: &str| counts.and_then(|counts| get(counts, kind));
    let missing: Vec<&str> = NOTION_KINDS
        .iter()
        .map(|(kind, _)| *kind)
        .filter(|kind| count(kind).is_none())
        .collect();
    if !missing.is_empty() {
        return Some(Err(format!(
            "manifest counts must list every kind (missing: {}); write 0 for a kind with no rows",
            missing.join(", ")
        )));
    }
    let mut out = Vec::new();
    for (kind, required) in NOTION_KINDS {
        // A whole count only: `want != len(rows)` reads `True` or `2.0`
        // as numbers too.
        let Some(Canon::Int(want)) = count(kind) else {
            return None;
        };
        let want: i64 = want.to_string().parse().ok()?;
        let name = format!("{kind}.json");
        if want != 0 && !folder.join(&name).exists() {
            return Some(Err(format!(
                "{name} is missing but the manifest counts {want} rows"
            )));
        }
        let rows = match read(&name)? {
            Canon::Null if !folder.join(&name).exists() => Vec::new(),
            Canon::List(items) => items,
            _ => return Some(Err(format!("{name} must be a list"))),
        };
        for (at, row) in rows.iter().enumerate() {
            if matches!(row, Canon::Map(_)) && !plain_map(row) {
                return None;
            }
            let lacking: Vec<&str> = required
                .iter()
                .copied()
                .filter(|key| get(row, key).is_none())
                .collect();
            if !lacking.is_empty() {
                return Some(Err(format!(
                    "{name} row {} lacks {} (rerun the notion-import skill)",
                    at + 1,
                    lacking.join(", ")
                )));
            }
        }
        if usize::try_from(want).ok() != Some(rows.len()) {
            return Some(Err(format!(
                "{kind}: manifest says {want}, file has {} (the fetch is incomplete; rerun the notion-import skill)",
                rows.len()
            )));
        }
        out.push(rows);
    }
    // Python takes any id; this port only text. Checked after every error
    // Python raises, so none of them is hidden behind this refusal.
    for row in out.iter().flatten() {
        text(row, "id")?;
    }
    let ids = out[import::FLASHCARDS]
        .iter()
        .map(|row| text(row, "id"))
        .collect::<Option<Vec<_>>>()?;
    if let Err(error) = careerbrew_tutor::notion::check_flashcard_ids(ids) {
        return Some(Err(error.message));
    }
    Some(Ok(out))
}

/// A list of maps with a text `id` (`library()`, `jobs_board()`), read as
/// `x or []`.
fn id_rows(value: Canon) -> Option<Vec<Canon>> {
    if empty_doc(&value) {
        return Some(Vec::new());
    }
    let Canon::List(items) = value else {
        return None;
    };
    for item in &items {
        if !plain_map(item) {
            return None;
        }
        text(item, "id")?;
    }
    Some(items)
}

/// The ids `cards.all_cards()` files under the `notion` deck: the last deck
/// file that holds an id names its deck, and a public card the owner does
/// not have replaces it with `public`.
fn notion_deck_ids(files: &Files) -> Option<std::collections::BTreeSet<String>> {
    let public = public_dir()?;
    files.decks_ok()?;
    files.public_ok(&public)?;
    let mut deck: std::collections::HashMap<String, (String, String)> = Default::default();
    for path in yaml_files(&files.root.join("tutor/decks"))? {
        let stem = path.file_stem()?.to_str()?.to_owned();
        for card in rows_of(&files.yaml_at(&path)?, "cards")? {
            let id = text(&card, "id")?.to_owned();
            deck.insert(id, (stem.clone(), text(&card, "question")?.to_owned()));
        }
    }
    let mine: std::collections::BTreeSet<String> = deck
        .values()
        .flat_map(|(_, question)| lookup_keys(question))
        .collect();
    let links = careerbrew_tutor::links::read(&files.root, &public).ok()?;
    for path in yaml_files(&public)? {
        for mut card in rows_of(&repo_yaml(&path)?, "cards")? {
            careerbrew_tutor::links::overlay_canon(&mut card, &links);
            let question = text(&card, "question")?;
            let hashes = comparison_keys(question, texts(&card, "match"));
            if hashes.iter().all(|hash| !mine.contains(hash)) {
                deck.insert(
                    text(&card, "id")?.to_owned(),
                    ("public".into(), question.to_owned()),
                );
            }
        }
    }
    Some(
        deck.into_iter()
            .filter(|(_, (name, _))| name == "notion")
            .map(|(id, _)| id)
            .collect(),
    )
}

/// The casefolded skill names of `profile.yaml`, read as
/// `(profile or {}).get("skills") or {}` with text keys only.
fn profile_skills(files: &Files) -> Option<std::collections::BTreeSet<String>> {
    let profile = files.yaml("profile.yaml")?;
    let mut skills = std::collections::BTreeSet::new();
    if empty_doc(&profile) {
        return Some(skills);
    }
    if !plain_map(&profile) {
        return None;
    }
    let Some(value) = get(&profile, "skills").filter(|value| !falsy(value)) else {
        return Some(skills);
    };
    if !plain_map(value) {
        return None;
    }
    let Canon::Map(pairs) = value else {
        return None;
    };
    for (key, _) in pairs {
        let Canon::Str(key) = key else {
            return None;
        };
        skills.insert(careerbrew_tutor::casefold(key));
    }
    Some(skills)
}

/// The ids of `prep.stories()` with `origin: notion`.
fn notion_story_ids(files: &Files) -> Option<std::collections::BTreeSet<String>> {
    let doc = files.yaml("prep/stories.yaml")?;
    let mut ids = std::collections::BTreeSet::new();
    if empty_doc(&doc) {
        return Some(ids);
    }
    if !plain_map(&doc) {
        return None;
    }
    let list = match get(&doc, "stories") {
        None => Vec::new(),
        Some(Canon::List(items)) => items.clone(),
        Some(_) => return None,
    };
    for story in &list {
        if !plain_map(story) {
            return None;
        }
        let id = text(story, "id")?;
        if matches!(get(story, "origin"), Some(Canon::Str(origin)) if origin == "notion") {
            ids.insert(id.to_owned());
        }
    }
    Some(ids)
}

/// `cmd_import_notion --check`: `notion_import.check(folder)` as one line,
/// exit 0 when every item is present, else 1. Without `--check` the import
/// itself runs in `import::run`.
fn import_notion(args: &Parsed, files: &Files, ctx: &Ctx) -> Option<Outcome> {
    let given = args.text("dir").filter(|dir| !dir.is_empty());
    let folder = match given {
        Some(dir) => PathBuf::from(dir),
        None => files.root.join("imports/notion"),
    };
    // Both forms load the manifest first.
    let manifest = std::fs::symlink_metadata(folder.join("manifest.json"));
    if manifest.is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound) {
        let name = folder.file_name()?.to_str()?;
        args.accept(&["check"]); // There is nothing to check or import.
        return ctx.python_error(
            "import.notion",
            "importerror_",
            &format!("no manifest.json in {name}/ (the notion-import skill writes it)"),
        );
    }
    if !args.flag("check") {
        let data = match notion_bundle(files, &folder)? {
            Ok(data) => data,
            Err(message) => return ctx.python_error("import.notion", "importerror_", &message),
        };
        return import::run(files, &folder, data);
    }
    let bundle = match notion_bundle(files, &folder)? {
        Ok(bundle) => bundle,
        Err(message) => return ctx.python_error("import.notion", "importerror_", &message),
    };
    let library = id_rows(files.json("library/notion/index.json")?)?;
    let deck = notion_deck_ids(files)?;
    let board = id_rows(files.json("jobs/notion-board.json")?)?;
    let skills = profile_skills(files)?;
    let stories = notion_story_ids(files)?;

    // `str(c.get("question") or "").strip()` for text or null only.
    let mut blank = 0usize;
    let mut filled = Vec::new();
    for card in &bundle[2] {
        let question = match get(card, "question") {
            None | Some(Canon::Null) => "",
            Some(Canon::Str(question)) if !odd_space(question) => question.as_str(),
            Some(_) => return None,
        };
        if question.trim().is_empty() {
            blank += 1;
        } else {
            filled.push(text(card, "id")?.to_owned());
        }
    }
    let mut names = Vec::new();
    for skill in &bundle[4] {
        names.push(careerbrew_tutor::casefold(text(skill, "name")?));
    }

    let board_ids: std::collections::BTreeSet<&str> =
        board.iter().filter_map(|e| text(e, "id")).collect();
    let in_set = |rows: &[Canon], set: &std::collections::BTreeSet<&str>| {
        rows.iter()
            .filter(|row| text(row, "id").is_some_and(|id| set.contains(id)))
            .count()
    };
    let notion_in = |rows: &[String], set: &std::collections::BTreeSet<String>| {
        rows.iter()
            .filter(|id| set.contains(&format!("notion-{id}")))
            .count()
    };
    let story_ids: Vec<String> = bundle[5]
        .iter()
        .filter_map(|row| text(row, "id").map(str::to_owned))
        .collect();
    // A page is present when the file of its index row holds its text: two
    // rows can point at one file, and then one text is gone.
    let store = files.vault.store();
    let lines = |text: &str| text.replace("\r\n", "\n").replace('\r', "\n");
    let holds = |entry: &Canon, file: &str| {
        let path = files.root.join("library/notion").join(file);
        !file.contains(['/', '\0'])
            && matches!(store.read_text(&path, None, false), Ok(Some(saved))
                if lines(&saved) == lines(import::opt_text(entry, "markdown").unwrap_or_default()))
    };
    let pages_in = |rows: &[Canon]| {
        rows.iter()
            .filter(|row| {
                library.iter().any(|entry| {
                    text(entry, "id") == text(row, "id")
                        && text(entry, "file").is_some_and(|file| holds(row, file))
                })
            })
            .count()
    };
    let present = [
        pages_in(&bundle[0]),
        in_set(&bundle[1], &board_ids),
        notion_in(&filled, &deck),
        pages_in(&bundle[3]),
        names.iter().filter(|name| skills.contains(*name)).count(),
        notion_in(&story_ids, &stories),
        pages_in(&bundle[6]),
    ];
    let mut expected: Vec<usize> = bundle.iter().map(Vec::len).collect();
    expected[2] -= blank;
    let have: usize = present.iter().sum();
    let want: usize = expected.iter().sum();
    let by_kind: Vec<String> = NOTION_KINDS
        .iter()
        .enumerate()
        .map(|(at, (kind, _))| format!("{kind} {}/{}", present[at], expected[at]))
        .collect();
    let line = format!(
        "notion import: {have}/{want} items present ({}); blank cards skipped: {blank}",
        by_kind.join(", ")
    );
    // `say` redacts: serve only a line no term matches.
    let terms = print_terms(files)?;
    if careerbrew_policy::redact(&line, &terms) != line {
        return None;
    }
    // `paths.sub` makes each store's parent folder as `check` reads it.
    let mut dirs = vec!["library", "tutor", "jobs", "prep"];
    if given.is_none() {
        dirs.insert(0, "imports");
    }
    for dir in dirs {
        std::fs::create_dir_all(files.root.join(dir)).ok()?;
    }
    ok(format!("{line}\n"), i32::from(have != want))
}

/// The terms the printed lines of `import notion` are checked against,
/// installed plugins included.
fn print_terms(files: &Files) -> Option<Vec<String>> {
    crate::say_terms(&files.root)
}

// ---------- cards grade (rust-28d) ----------

const LEECH_LAPSES: i64 = 8;

/// One py-fsrs `Card` as `Card.to_dict` writes it; times in UTC
/// microseconds.
#[derive(Clone, Debug, PartialEq)]
struct FsrsCard {
    card_id: Canon,
    state: i64,
    step: Option<i64>,
    stability: Option<f64>,
    difficulty: Option<f64>,
    due: i64,
    last_review: Option<i64>,
}

impl FsrsCard {
    fn to_canon(&self) -> Canon {
        let float = |value: Option<f64>| value.map_or(Canon::Null, Canon::Float);
        Canon::Map(vec![
            (Canon::Str("card_id".into()), self.card_id.clone()),
            (Canon::Str("difficulty".into()), float(self.difficulty)),
            (Canon::Str("due".into()), Canon::Str(utc_iso(self.due))),
            (
                Canon::Str("last_review".into()),
                self.last_review
                    .map_or(Canon::Null, |at| Canon::Str(utc_iso(at))),
            ),
            (Canon::Str("stability".into()), float(self.stability)),
            (Canon::Str("state".into()), Canon::Int(self.state.into())),
            (
                Canon::Str("step".into()),
                self.step
                    .map_or(Canon::Null, |step| Canon::Int(step.into())),
            ),
        ])
    }

    /// `Card.from_dict` for a state `to_dict` writes back unchanged: the
    /// seven keys in the sorted order careerbrew saves, UTC stamps, and no
    /// value `from_dict` would change (a zero, a whole-number stability, a text id). None refuses.
    fn from_canon(value: &Canon) -> Option<Self> {
        let Canon::Map(pairs) = value else {
            return None;
        };
        let keys = CARD_KEYS;
        if pairs.len() != keys.len()
            || pairs
                .iter()
                .zip(keys)
                .any(|((key, _), want)| !matches!(key, Canon::Str(key) if key == want))
        {
            return None;
        }
        let field = |at: usize| &pairs[at].1;
        let card_id = match field(0) {
            Canon::Int(id) if id.to_string().parse::<u64>().is_ok() => field(0).clone(),
            _ => return None,
        };
        let state = match field(5) {
            Canon::Int(state) => state
                .to_string()
                .parse::<i64>()
                .ok()
                .filter(|s| (1..=3).contains(s))?,
            _ => return None,
        };
        let step = match field(6) {
            Canon::Null => None,
            Canon::Int(step) => Some(step.to_string().parse::<i64>().ok().filter(|s| *s >= 0)?),
            _ => return None,
        };
        // A Learning card with no step reads back as step 0, and a
        // Relearning card with none fails in py-fsrs.
        if step.is_none() && state != 2 {
            return None;
        }
        let number = |at: usize| -> Option<Option<f64>> {
            match field(at) {
                Canon::Null => Some(None),
                Canon::Float(value) if value.is_finite() && *value != 0.0 => Some(Some(*value)),
                _ => None,
            }
        };
        let stability = number(4)?;
        let difficulty = number(1)?;
        // Review and Relearning need both; py-fsrs asserts them.
        if state != 1 && (stability.is_none() || difficulty.is_none()) {
            return None;
        }
        let stamp = |value: &Canon| -> Option<i64> {
            let Canon::Str(text) = value else {
                return None;
            };
            let micros = micros_of(text)?;
            (utc_iso(micros) == *text).then_some(micros)
        };
        let due = stamp(field(2))?;
        let last_review = match field(3) {
            Canon::Null => None,
            value => Some(stamp(value)?),
        };
        // A card with memory but no review time reads retrievability 0 in
        // py-fsrs; leave that shape to Python.
        if last_review.is_none() && stability.is_some() {
            return None;
        }
        Some(Self {
            card_id,
            state,
            step,
            stability,
            difficulty,
            due,
            last_review,
        })
    }
}

/// py-fsrs `Scheduler().review_card` with the default settings, by the tutor
/// crate's scheduler. `draw` is the fuzz draw, used only when the card ends
/// in Review. None for a time chrono cannot hold.
fn review_card(old: &FsrsCard, rating: u32, at: i64, draw: f64) -> Option<FsrsCard> {
    let time = |micros| Some(chrono::DateTime::from_timestamp_micros(micros)?.fixed_offset());
    let state = fsrs::CardState {
        // The scheduler never reads the id; `old.card_id` is kept as written.
        card_id: 0,
        phase: match old.state {
            2 => fsrs::Phase::Review,
            3 => fsrs::Phase::Relearning,
            _ => fsrs::Phase::Learning,
        },
        step: match old.step {
            Some(step) => Some(usize::try_from(step).ok()?),
            None => None,
        },
        stability: old.stability,
        difficulty: old.difficulty,
        due: time(old.due)?,
        last_review: match old.last_review {
            Some(last) => Some(time(last)?),
            None => None,
        },
    };
    let at_time = time(at)?;
    let next = fsrs::next_state(Some(&state), rating, at_time).ok()?;
    let next = fsrs::fuzz_with(next, at_time, draw);
    Some(FsrsCard {
        card_id: old.card_id.clone(),
        state: next.phase.code() as i64,
        step: next.step.map(|step| step as i64),
        stability: next.stability,
        difficulty: next.difficulty,
        due: next.due.timestamp_micros(),
        last_review: Some(at),
    })
}

/// What one saved grade prints.
struct Graded {
    due_day: chrono::NaiveDate,
    leech: bool,
}

/// `lapse_base` of the card metadata, when it has one.
fn lapse_base(meta: &Canon) -> Option<Option<&Canon>> {
    let base = get(meta, "lapse_base");
    if let Some(Canon::Map(pairs)) = base {
        if !pairs.iter().all(|(_, v)| matches!(v, Canon::Int(_))) {
            return None;
        }
    }
    Some(base)
}

/// `tutor/card-state.json`: missing or a map of states `to_dict` writes back
/// unchanged.
const CARD_KEYS: [&str; 7] = [
    "card_id",
    "difficulty",
    "due",
    "last_review",
    "stability",
    "state",
    "step",
];

/// One saved state without the keys `Card.from_dict` does not read.
fn card_fields(value: &Canon) -> Option<Canon> {
    let Canon::Map(pairs) = value else {
        return None;
    };
    let known = |key: &Canon| matches!(key, Canon::Str(key) if CARD_KEYS.contains(&key.as_str()));
    Some(Canon::Map(
        pairs
            .iter()
            .filter(|(key, _)| known(key))
            .cloned()
            .collect(),
    ))
}

fn card_states(files: &Files) -> Option<Vec<(String, FsrsCard)>> {
    let raw = files.json("tutor/card-state.json")?;
    let mut states: Vec<(String, FsrsCard)> = Vec::new();
    match &raw {
        Canon::Null => {}
        Canon::Map(pairs) => {
            for (key, value) in pairs {
                let Canon::Str(key) = key else {
                    return None;
                };
                if states.iter().any(|(seen, _)| seen == key) {
                    return None;
                }
                // `Card.from_dict` reads its own seven keys and drops the
                // rest, and a save writes those seven only (#1995).
                let value = card_fields(value)?;
                let state = FsrsCard::from_canon(&value)?;
                if state.to_canon() != value {
                    return None;
                }
                states.push((key.clone(), state));
            }
        }
        _ => return None,
    }
    Some(states)
}

fn cards_grade(args: &Parsed, files: &Files, ctx: &Ctx) -> Option<Outcome> {
    let id = args.text("id")?;
    let name = args.text("rating")?;
    let rating = match name {
        "again" => 1,
        "hard" => 2,
        "good" => 3,
        "easy" => 4,
        _ => return None,
    };
    let graded = match grade_card(files, ctx, id, name, rating)? {
        Ok(graded) => graded,
        Err(failed) => return Some(failed),
    };
    let suffix = if graded.leech {
        " (leech: suspended)"
    } else {
        ""
    };
    ok(
        format!("{id}: {name}; next review {}{suffix}\n", graded.due_day),
        0,
    )
}

const STATE: &str = "tutor/card-state.json";
const PENDING: &str = "_careerbrew_pending_grade_v1";

fn blocked(path: &str) -> Option<Outcome> {
    ok(format!("error: check {path} before continuing.\n"), 1)
}

fn pending(files: &Files) -> bool {
    matches!(files.json(STATE), Some(Canon::Map(rows)) if rows.iter().any(|(_,card)|get(card,PENDING).is_some()))
}

// Under the tutor folder lock, finish the grade stored with its new schedule.
// The history offset distinguishes an interrupted cleanup from a second,
// intentional submission with the same rating and timestamp.
fn finish_grade(files: &Files) -> Result<Option<(String, String)>, &'static str> {
    const META: &str = "tutor/card-meta.json";
    const LOG: &str = "tutor/card-reviews.jsonl";
    for path in [STATE, META, LOG] {
        if files.root.join(path).is_symlink() {
            return Err(path);
        }
    }
    let mut state = files.json(STATE).ok_or(STATE)?;
    let Canon::Map(entries) = &mut state else {
        return Ok(None);
    };
    let Some((Canon::Str(id), Canon::Map(card))) = entries
        .iter_mut()
        .find(|(_, card)| get(card, PENDING).is_some())
    else {
        return Ok(None);
    };
    let pos = card
        .iter()
        .position(|(key, _)| matches!(key,Canon::Str(k) if k==PENDING))
        .ok_or(STATE)?;
    let Canon::List(parts) = card.remove(pos).1 else {
        return Err(STATE);
    };
    let [Canon::Int(n), row] = parts.as_slice() else {
        return Err(STATE);
    };
    let offset = n.to_string().parse::<usize>().map_err(|_| STATE)?;
    let id = id.clone();
    let rating = text(row, "rating").ok_or(STATE)?.to_owned();
    if text(row, "card") != Some(id.as_str()) {
        return Err(STATE);
    }
    let Some(Canon::Bool(leech)) = get(row, "leech") else {
        return Err(STATE);
    };
    let reviews = files.reviews_ok().ok_or(LOG)?;
    if reviews.len() != offset && reviews.get(offset) != Some(row) {
        return Err(LOG);
    }
    let store = files.vault.store();
    if *leech {
        let meta = files.meta().ok_or(META)?;
        let mut suspended: std::collections::BTreeSet<_> =
            texts(&meta, "suspended").into_iter().collect();
        if suspended.insert(id.clone()) {
            let Canon::Map(mut pairs) = meta else {
                return Err(META);
            };
            set(
                &mut pairs,
                "suspended",
                Canon::List(suspended.into_iter().map(Canon::Str).collect()),
            );
            store
                .write_json(&files.root.join(META), &Canon::Map(pairs))
                .map_err(|_| META)?;
        }
    }
    if reviews.len() == offset {
        store
            .append_jsonl(&files.root.join(LOG), std::slice::from_ref(row))
            .map_err(|_| LOG)?;
    }
    store
        .write_json(&files.root.join(STATE), &state)
        .map_err(|_| STATE)?;
    Ok(Some((id, rating)))
}

/// `cards.review(id, rating)` saved as Python saves it. py-fsrs
/// fuzzes a Review interval of 3 days or more with `random()`, and a first
/// review takes a wall-clock `card_id`: this port draws its own fuzz from
/// the same range and takes its own wall-clock id, so the parity test
/// compares those two fields by range and every other byte exactly.
fn grade_card(
    files: &Files,
    ctx: &Ctx,
    id: &str,
    rating_name: &str,
    rating: u32,
) -> Option<Result<Graded, Outcome>> {
    clock_ok(files)?;
    let public = public_dir()?;
    files.decks_ok()?;
    files.public_ok(&public)?;
    // Grade writes state directly. Serialize with web and Python reviews.
    let state_path = files.root.join("tutor/card-state.json");
    let _review = careerbrew_vault::lock::acquire_parent(&state_path).ok()?;
    if pending(files) {
        match finish_grade(files) {
            Err(path) => return blocked(path).map(Err),
            Ok(Some((card, rating))) if card == id && rating == rating_name => {
                return ok("Finished saving the interrupted grade.\n".into(), 0).map(Err);
            }
            _ => {}
        }
    }
    let meta = files.meta()?;
    let reviews = files.reviews_ok()?;
    for row in &reviews {
        // `r["card"]` on every row, and `lapse` read as a truth value.
        text(row, "card")?;
    }
    // A bad state must stop the grade before a reader caches public links.
    let mut states = card_states(files)?;
    let base = match lapse_base(&meta)?.and_then(|base| get(base, id)) {
        None => None,
        Some(Canon::Int(value)) => Some(value.to_string().parse::<i64>().ok()?),
        Some(_) => return None,
    };
    let cards = careerbrew_tutor::cards::all_cards(&files.root, &public).ok()?;
    let Some(card) = cards.get(id) else {
        return ctx
            .python_key_error("cards.grade", &format!("unknown card {id}"))
            .map(Err);
    };
    let topic = card.get("topic")?.as_str()?.to_owned();
    if texts(&meta, "suspended").iter().any(|known| known == id) {
        return ctx
            .python_error(
                "cards.grade",
                "valueerror",
                &format!("card {id} is suspended as a leech; rewrite it, then `careerbrew cards unsuspend {id}`"),
            )
            .map(Err);
    }
    let now = careerbrew_tutor::now();
    let at = now.timestamp() * 1_000_000 + i64::from(now.timestamp_subsec_micros());
    let old = states
        .iter()
        .find(|(key, _)| key == id)
        .map(|(_, s)| s.clone());
    let first = old.is_none();
    let lapse = rating == 1 && old.as_ref().is_some_and(|state| state.state == 2);
    let old = match old {
        Some(state) => state,
        None => {
            // py-fsrs `Card()`: a wall-clock id in milliseconds, then a 1 ms
            // wait; `due` is the wall clock too, but a Learning card's
            // review never reads it.
            let wall = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .ok()?;
            let id_ms = wall.as_millis() as u64;
            std::thread::sleep(std::time::Duration::from_millis(1));
            FsrsCard {
                card_id: Canon::Int(id_ms.into()),
                state: 1,
                step: Some(0),
                stability: None,
                difficulty: None,
                due: wall.as_micros() as i64,
                last_review: None,
            }
        }
    };
    let next = review_card(&old, rating, at, fsrs::random_unit().ok()?)?;
    match states.iter_mut().find(|(key, _)| key == id) {
        Some((_, state)) => *state = next.clone(),
        None => states.push((id.to_owned(), next.clone())),
    }
    let state_json = Canon::Map(
        states
            .iter()
            .map(|(key, state)| (Canon::Str(key.clone()), state.to_canon()))
            .collect(),
    );
    let lapses = reviews
        .iter()
        .filter(|row| text(row, "card") == Some(id))
        .filter(|row| matches!(get(row, "lapse"), Some(Canon::Bool(true))))
        .count() as i64
        + i64::from(lapse);
    let threshold = base.map_or(LEECH_LAPSES, |base| base + LEECH_LAPSES / 2);
    let leech = lapse && lapses >= threshold;
    let due_day = chrono::DateTime::from_timestamp_micros(next.due)?
        .with_timezone(&careerbrew_tutor::local_zone(&files.root))
        .date_naive();
    let store = files.vault.store();
    let at_stamp = utc_iso(at.div_euclid(1_000_000) * 1_000_000);
    let due_stamp = utc_iso(next.due.div_euclid(1_000_000) * 1_000_000);
    let row = Canon::Map(vec![
        (Canon::Str("card".into()), Canon::Str(id.to_owned())),
        (Canon::Str("topic".into()), Canon::Str(topic)),
        (
            Canon::Str("rating".into()),
            Canon::Str(rating_name.to_owned()),
        ),
        (Canon::Str("first".into()), Canon::Bool(first)),
        (Canon::Str("at".into()), Canon::Str(at_stamp)),
        (Canon::Str("due".into()), Canon::Str(due_stamp)),
        (Canon::Str("seconds".into()), Canon::Null),
        (Canon::Str("lapse".into()), Canon::Bool(lapse)),
        (Canon::Str("lapses".into()), Canon::Int(lapses.into())),
        (Canon::Str("leech".into()), Canon::Bool(leech)),
    ]);
    let mut staged = state_json;
    if let Canon::Map(entries) = &mut staged {
        let (_, Canon::Map(card)) = entries
            .iter_mut()
            .find(|(key, _)| matches!(key,Canon::Str(k) if k==id))?
        else {
            return None;
        };
        set(
            card,
            PENDING,
            Canon::List(vec![Canon::Int(reviews.len().into()), row]),
        );
    }
    if store.write_json(&state_path, &staged).is_err() {
        return blocked(STATE).map(Err);
    }
    if let Err(path) = finish_grade(files) {
        return blocked(path).map(Err);
    }
    emit(&files.root, "cards.review", rating_name);
    Some(Ok(Graded { due_day, leech }))
}
