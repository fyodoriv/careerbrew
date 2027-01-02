//! Native CLI handlers owned by `rust-19` (see `steps/mod.rs`): the
//! season strategy, application log, the chosen jobs (`jobs choose`, `jobs unchoose`), the
//! first story of the prep bank, the prep check, and
//! the interview knowledge readers (`interview`, `interview-patterns`,
//! `research stale`, `jobs interview-gaps`).
//!
//! The knowledge readers read the tracked `knowledge/` files of the checkout
//! this binary was built from (`rust18::same_repo`), then company files
//! provided by installed plugins. A value Python would print, sort or
//! compare differently goes to Python.
//!
//! Python prints every line through `say`, which redacts the terms of
//! `sensitive-terms.txt`, `profile.yaml`, and installed plugins. The `--json` texts here are
//! `say` texts too. `run` reads those terms before any write and redacts the
//! same way (`steps::said`). `jobs strategy` and `prep check` print more
//! than one text after a write, so they redact each text inside the
//! handler. A reader whose lines do not show where one text ends refuses
//! when a term matches across two lines.
//!
//! Personal commands return the role error on a corporate machine. Public
//! research on that role stays with Python. Every handover comes
//! before any write. YAML is written only where it is built from plain
//! words this module checks (the first story); any other YAML write stays
//! Python, as the vault emitter indents lists differently from
//! `yaml.safe_dump`.
use super::rust18::{emit, ok, py_now, py_now_utc, same_repo, zone_name};
use super::{say_text, Ctx, Said};
use crate::args::Parsed;
use crate::handover::blame;
use crate::Outcome;
use careerbrew_career::career_ops::plugin_tutor_knowledge;
use careerbrew_career::stored::{j_write, pct, plain_path, score_of, unique, J};
use careerbrew_career::strategy::{self as strategy_core, Choice, TIERS};
use careerbrew_policy::text::is_alnum;
use careerbrew_teacher::interview::{
    self, default_loop, extra_knowledge, find_company, float_repr, get, loop_steps, map_or_empty,
    maps, merged_step, pairs, py_text, text_or, texts, truthy, uncovered, Pairs, Patterns, ROUNDS,
};
use careerbrew_tutor::casefold;
use careerbrew_vault::canon::Canon;
use std::path::{Path, PathBuf};

#[path = "rust19_strategy.rs"]
mod strategy;
pub(super) use strategy::prepare_page_strategy;

/// The route keys this module serves. Each one must be routed `native` in
/// `config/native-routes.txt` and have a parity case in
/// `crates/cbcli/tests/step_rust19.rs`.
pub const COMMANDS: &[&str] = &[
    "jobs.strategy",
    "jobs.log",
    "jobs.choose",
    "jobs.unchoose",
    "prep.story",
    "interview",
    "interview-patterns",
    "research.stale",
    "jobs.interview-gaps",
    "prep.check",
];

/// This module's entry in `super::STEPS`, collected by `build.rs`.
pub const STEP: super::Step = super::Step {
    id: "rust-19",
    commands: COMMANDS,
    run,
};

/// Runs one of `COMMANDS`; None refuses (exit 64) and Python runs it.
pub fn run(name: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    // Python guards only the personal-only groups: `research` runs on a work
    // machine too.
    if corporate(ctx)? && name != "research.stale" {
        if name == "interview" {
            // A role refusal never displays the guide or its sources.
            args.accept(&["show", "no_sources"]);
        }
        return role_error(ctx, name);
    }
    // Read before any write: a refusal here leaves the home as it was.
    let terms = ctx.say_terms()?;
    let store_ctx = careerbrew_vault::transfer::Context::from_env().ok()?;
    let io = Io { ctx: &store_ctx };
    let json = args.flag("json");
    let listing = if json { Said::One } else { Said::Unknown };
    let (out, how) = match name {
        "jobs.strategy" if same_repo() => {
            let out = strategy::run(args, ctx, &io, &terms)?;
            // The text of a saved plan is redacted inside, text by text.
            if !json && out.code == 0 {
                return Some(out);
            }
            (out, Said::One)
        }
        "jobs.log" => (jobs_log(args, ctx, &io)?, Said::One),
        "jobs.choose" => (jobs_choose(args, ctx, &io)?, Said::One),
        "jobs.unchoose" => (jobs_unchoose(args, ctx, &io)?, Said::One),
        "prep.story" => (prep_story(args, ctx, &io)?, Said::One),
        // One `say` text, the whole guide with `--show`.
        "interview" if same_repo() => (interview(args, ctx, &io)?, Said::One),
        "interview-patterns" if same_repo() => (interview_patterns(args, &io)?, listing),
        // Each line is redacted inside. It writes nothing, so what it cannot
        // read is an answer of its own.
        "research.stale" if same_repo() => {
            return Some(
                research_stale(args, ctx, &io, &terms).unwrap_or_else(|| Outcome {
                    stdout: String::new(),
                    stderr: RESEARCH_UNREADABLE.into(),
                    code: 2,
                    emit_event: false,
                }),
            );
        }
        "jobs.interview-gaps" if same_repo() => {
            (jobs_interview_gaps(args, ctx, &io)?, Said::Unknown)
        }
        "prep.check" if same_repo() => {
            let out = prep_check(args, ctx, &io, &terms)?;
            // The text form is redacted inside, after its writes.
            if !json {
                return Some(out);
            }
            (out, Said::One)
        }
        _ => return None,
    };
    super::said(out, &terms, how)
}

/// Read the role once, without creating a key on an uncertain handover.
pub(super) fn corporate(ctx: &Ctx) -> Option<bool> {
    let info = super::rust18::peek_map_yaml(&ctx.root.join("machine.yaml"))?;
    match info.get("role") {
        Some(role) => Some(role.as_str()? == "corporate"),
        None => Some(false),
    }
}

/// Public research has no personal-only rule, so keep its existing handover.
pub(super) fn role_error(ctx: &Ctx, name: &str) -> Option<Outcome> {
    let group = name.split('.').next()?;
    let message = careerbrew_setup::machine::guard_decision(group, "corporate")?;
    ctx.python_error(name, "roleerror", &message)
}

pub(super) fn personal(ctx: &Ctx) -> bool {
    corporate(ctx) == Some(false)
}

struct Io<'a> {
    ctx: &'a careerbrew_vault::transfer::Context,
}

impl Io<'_> {
    /// The data store of this context.
    fn store(&self) -> careerbrew_vault::store::Store<'_> {
        self.ctx.store()
    }

    /// `paths.sub(*parts)`: the parent folder is made even for a read.
    fn sub(&self, parts: &[&str]) -> Option<PathBuf> {
        let mut path = self.ctx.root.clone();
        for part in parts {
            path.push(part);
        }
        std::fs::create_dir_all(path.parent()?).ok()?;
        Some(path)
    }

    fn read_json(&self, path: &Path) -> Option<Canon> {
        self.ctx
            .store()
            .read_json(path, Canon::Map(Vec::new()), true)
            .ok()
    }

    fn write_json(&self, path: &Path, value: &Canon) -> Option<()> {
        self.ctx.store().write_json(path, value).ok()
    }

    fn write_text(&self, path: &Path, text: &str) -> Option<()> {
        self.ctx.store().write_text(path, text).ok()
    }
}

/// A damaged search file or folder: refused before the first write.
fn jobs_stop() -> Option<Outcome> {
    Some(Outcome {
        stdout: String::new(),
        stderr: "error: a saved career-ops report or job-search file cannot be read; check a file with `careerbrew data show <file> --keys`, then fix it with `careerbrew data edit <file>`\n".into(),
        code: 2,
        emit_event: false,
    })
}

// ---------- jobs log ----------

const STAGES: &[&str] = &[
    "applied",
    "screen",
    "onsite",
    "offer",
    "rejected",
    "withdrawn",
];

fn jobs_log(args: &Parsed, ctx: &Ctx, io: &Io) -> Option<Outcome> {
    let company = args.text("company")?;
    let tier = args.text("tier")?;
    let stage = args.text("stage")?;
    if !STAGES.contains(&stage) || !["practice", "target", "dream"].contains(&tier) {
        return None;
    }
    let at = match stage_at(args.text("date"), ctx)? {
        Ok(at) => at,
        Err(message) => return ctx.python_error("jobs.log", "valueerror", &message),
    };
    let Some(path) = io.sub(&["jobs", "applications.jsonl"]) else {
        return jobs_stop();
    };
    let s = |text: &str| Canon::Str(text.to_owned());
    let row = Canon::Map(vec![
        (s("company"), s(company)),
        (s("tier"), s(tier)),
        (s("stage"), s(stage)),
        (s("at"), s(&at)),
        (s("origin"), s("user")),
    ]);
    let context = io.ctx;
    let store = context.store();
    if store.append_jsonl(&path, &[row]).is_err() {
        return jobs_stop();
    }
    emit(
        ctx,
        "jobs.application",
        &[("status", stage), ("tier", tier)],
    );
    ok(format!("logged {tier} {stage}\n"), 0)
}

/// `strategy._stage_at`: now, or local noon of a past day, stored in UTC.
/// `Err` is the message Python raises for a bad or a future date.
fn stage_at(day: Option<&str>, ctx: &Ctx) -> Option<Result<String, String>> {
    use careerbrew_career::when;
    let now = py_now_utc(ctx)?;
    let Some(text) = day.filter(|day| !day.is_empty()) else {
        return Some(Ok(when::iso_seconds(&now)));
    };
    let Some(day) = iso_day(text) else {
        return Some(Err(format!(
            "not a date: use YYYY-MM-DD (got {})",
            careerbrew_career::py::repr(text)
        )));
    };
    let today = py_now(ctx)?.date_naive();
    if day > today {
        return Some(Err(format!(
            "{text} is in the future: log a stage on the day it happened or later"
        )));
    }
    if day == today {
        return Some(Ok(when::iso_seconds(&now)));
    }
    let noon = when::attach(
        day.and_hms_opt(12, 0, 0)?,
        when::zone(&zone_name(ctx)?).ok()?,
    );
    Some(Ok(when::iso_seconds(&when::into(
        &noon,
        when::zone("UTC").ok()?,
    ))))
}

/// `date.fromisoformat`: `YYYY-MM-DD`, `YYYYMMDD`, and the ISO week forms
/// `YYYY-Www[-D]` and `YYYYWww[D]`.
fn iso_day(text: &str) -> Option<chrono::NaiveDate> {
    let shape: String = text
        .chars()
        .map(|c| if c.is_ascii_digit() { '0' } else { c })
        .collect();
    if !matches!(
        shape.as_str(),
        "0000-00-00" | "00000000" | "0000-W00" | "0000-W00-0" | "0000W00" | "0000W000"
    ) {
        return None;
    }
    let digits: String = text.chars().filter(char::is_ascii_digit).collect();
    let year: i32 = digits.get(..4)?.parse().ok()?;
    if year == 0 {
        return None;
    }
    if !shape.contains('W') {
        return chrono::NaiveDate::from_ymd_opt(
            year,
            digits.get(4..6)?.parse().ok()?,
            digits.get(6..)?.parse().ok()?,
        );
    }
    let week: u32 = digits.get(4..6)?.parse().ok()?;
    let day = match digits.get(6..)? {
        "" | "1" => chrono::Weekday::Mon,
        "2" => chrono::Weekday::Tue,
        "3" => chrono::Weekday::Wed,
        "4" => chrono::Weekday::Thu,
        "5" => chrono::Weekday::Fri,
        "6" => chrono::Weekday::Sat,
        "7" => chrono::Weekday::Sun,
        _ => return None,
    };
    chrono::NaiveDate::from_isoywd_opt(year, week, day)
}

// ---------- jobs choose, jobs unchoose ----------

fn jobs_choose(args: &Parsed, ctx: &Ctx, io: &Io) -> Option<Outcome> {
    let posting = args.text("posting")?;
    let tier = args.text("tier")?;
    if !TIERS.contains(&tier) {
        return None;
    }
    // A clock pin Python reads another way stays with it.
    py_now_utc(ctx)?;
    let _lock = careerbrew_vault::lock::acquire_parent(&ctx.root.join("jobs/chosen.json")).ok()?;
    let Some(choice) = strategy_core::choose(&ctx.root, io.ctx, posting, tier) else {
        return jobs_stop();
    };
    let (path, picks) = match choice {
        // `say(str(KeyError(msg)).strip("'\""))`: the message itself.
        Choice::Unknown(message) | Choice::Refused(message) => {
            return ok(format!("{message}\n"), 1)
        }
        Choice::Picked(path, picks) => (path, picks),
    };
    let count = picks.len();
    io.write_json(&path, &Canon::Map(picks))?;
    emit(ctx, "jobs.choose", &[("status", "ok"), ("tier", tier)]);
    ok(
        format!(
            "chosen: {posting} as {tier} ({count} job(s) chosen). Run `careerbrew jobs strategy` to re-plan.\n"
        ),
        0,
    )
}

fn jobs_unchoose(args: &Parsed, ctx: &Ctx, io: &Io) -> Option<Outcome> {
    let posting = args.text("posting")?;
    let _lock = careerbrew_vault::lock::acquire_parent(&ctx.root.join("jobs/chosen.json")).ok()?;
    let Some((path, kept)) = strategy_core::unchoose(&ctx.root, io.ctx, posting) else {
        return jobs_stop();
    };
    let count = kept.len();
    io.write_json(&path, &Canon::Map(kept))?;
    ok(format!("removed {posting}; {count} job(s) chosen\n"), 0)
}

// ---------- prep story ----------

fn trim_story_text(text: &str) -> &str {
    text.trim_matches(|c: char| c.is_whitespace() || PY_ASCII_SPACE.contains(&c))
}

fn normalize_competencies<'a>(labels: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let mut competencies = Vec::new();
    for label in labels {
        let label = trim_story_text(label);
        if label.is_empty() {
            continue;
        }
        let label = casefold(label);
        if !competencies.contains(&label) {
            competencies.push(label);
        }
    }
    competencies
}

const STORIES_UNREADABLE: &str = "error: prep/stories.yaml cannot be read as a list of stories; fix it with careerbrew data edit prep/stories.yaml (breaks US-105)\n";

fn prep_story(args: &Parsed, ctx: &Ctx, io: &Io) -> Option<Outcome> {
    let path = io.sub(&["prep", "stories.yaml"])?;
    let damaged = || {
        Some(Outcome {
            stdout: String::new(),
            stderr: STORIES_UNREADABLE.into(),
            code: 2,
            emit_event: false,
        })
    };
    // `import notion` saves the bank too: read and save under one lock (#3142).
    let Ok(_bank) = careerbrew_vault::lock::acquire_parent(&path) else {
        return damaged();
    };
    // Python reads a file with a second byte-order mark, so it answers.
    let saved = io.store().read_text(&path, None, true).ok().flatten();
    if saved.is_some_and(|text| careerbrew_vault::json_yaml::stray_mark(&text)) {
        return None;
    }
    // `(read_yaml(path, {}) or {}).get("stories", [])`.
    let Ok(bank) = io.store().read_yaml(&path, Canon::Null, true) else {
        return damaged();
    };
    let mut stories = match &bank {
        Canon::Null => Vec::new(),
        Canon::Map(pairs) => match get(pairs, "stories") {
            None => Vec::new(),
            Some(Canon::List(stories)) => stories.clone(),
            Some(_) => return damaged(),
        },
        _ => return damaged(),
    };
    let title = args.text("title")?;
    let competencies = normalize_competencies(args.text("competencies").unwrap_or("").split(','));
    let field = |name: &str| Canon::Str(args.text(name).unwrap_or("").into());
    let added = careerbrew_career::when::strftime(&py_now_utc(ctx)?, "%Y-%m-%d");
    let ident = format!("s{:02}", stories.len() + 1);
    let key = |name: &str| Canon::Str(name.into());
    stories.push(Canon::Map(vec![
        (key("id"), Canon::Str(ident.clone())),
        (key("title"), Canon::Str(title.into())),
        (
            key("competencies"),
            Canon::List(competencies.into_iter().map(Canon::Str).collect()),
        ),
        (key("situation"), field("situation")),
        (key("action"), field("action")),
        (key("result"), field("result")),
        (key("added"), Canon::Str(added)),
    ]));
    let count = stories.len();
    let data = Canon::Map(vec![(key("stories"), Canon::List(stories))]);
    let Some(text) = crate::pyyaml::safe_dump(&data) else {
        return damaged();
    };
    io.write_text(&path, &text)?;
    ok(format!("story {ident} saved ({count} in the bank)\n"), 0)
}

// ---------- interview knowledge (interview.py, research.py) ----------

/// The shared readers of `careerbrew_teacher::interview`, over this run's data.
fn yaml_map(io: &Io, path: &Path) -> Option<Pairs> {
    interview::yaml_map(io.ctx, path)
}

fn companies(io: &Io) -> Option<Vec<(String, Pairs)>> {
    interview::companies(io.ctx, &knowledge())
}

fn patterns(io: &Io) -> Option<Patterns> {
    interview::patterns(io.ctx, &knowledge())
}

fn loop_for(io: &Io, company: &str, level: i64) -> Option<(String, bool, Vec<Pairs>)> {
    interview::loop_for(io.ctx, &knowledge(), company, level)
}

/// `paths.REPO_ROOT / "knowledge"` of the checkout this binary was built from.
fn knowledge() -> PathBuf {
    careerbrew_vault::checkout::program().join("knowledge")
}

/// `interview.sources()`: id to source mapping, later files overriding.
fn sources(io: &Io) -> Option<Vec<(String, Pairs)>> {
    let files: &[&str] = if extra_knowledge() {
        &["sources-extra.yaml", "sources.yaml"]
    } else {
        &["sources.yaml"]
    };
    let mut out: Vec<(String, Pairs)> = Vec::new();
    for file in files {
        let data = yaml_map(io, &knowledge().join(file))?;
        for (key, value) in map_or_empty(get(&data, "sources"))? {
            let (Canon::Str(key), Canon::Map(value)) = (key, value) else {
                return None;
            };
            match out.iter_mut().find(|(have, _)| *have == key) {
                Some(slot) => slot.1 = value,
                None => out.push((key, value)),
            }
        }
    }
    Some(out)
}

/// `interview.missing_rounds(info)`: the kinds of round in `uncovered`, in
/// `ROUNDS` order.
fn missing_rounds(uncovered: &[String]) -> Vec<&'static str> {
    ROUNDS
        .iter()
        .filter(|(_, ids)| uncovered.iter().any(|s| ids.contains(&s.as_str())))
        .map(|(kind, _)| *kind)
        .collect()
}

/// A stored value as JSON, or None for one `json.dumps(default=list)` would
/// write differently or fail on (a date, a float, a non-text key).
fn j_of(value: &Canon) -> Option<J> {
    Some(match value {
        Canon::Null => J::Null,
        Canon::Bool(b) => J::Bool(*b),
        Canon::Int(n) => J::Int(n.to_string()),
        Canon::Str(s) => J::Str(s.clone()),
        Canon::List(items) => J::List(items.iter().map(j_of).collect::<Option<_>>()?),
        Canon::Map(pairs) => J::Map(
            pairs
                .iter()
                .map(|(k, v)| match k {
                    Canon::Str(k) => Some((k.clone(), j_of(v)?)),
                    _ => None,
                })
                .collect::<Option<_>>()?,
        ),
        _ => return None,
    })
}

fn interview_patterns(args: &Parsed, io: &Io) -> Option<Outcome> {
    let pt = patterns(io)?;
    if args.flag("json") {
        let s = |text: &str| J::Str(text.to_owned());
        let value = J::Map(vec![
            ("companies".into(), J::Int(pt.companies.to_string())),
            (
                "step_share".into(),
                J::Map(
                    pt.share
                        .iter()
                        .map(|(k, v)| (k.clone(), J::Float(*v)))
                        .collect(),
                ),
            ),
            (
                "typical_order".into(),
                J::List(pt.typical.iter().map(|t| s(t)).collect()),
            ),
            (
                "transitions".into(),
                J::List(
                    pt.transitions
                        .iter()
                        .map(|(a, b, k)| J::List(vec![s(a), s(b), J::Int(k.to_string())]))
                        .collect(),
                ),
            ),
            (
                "ai_policy".into(),
                J::Map(
                    pt.ai
                        .iter()
                        .map(|(k, v)| (k.clone(), J::Int(v.to_string())))
                        .collect(),
                ),
            ),
            ("ai_shared_patterns".into(), j_of(&pt.shared)?),
        ]);
        let mut out = String::new();
        j_write(&value, 0, &mut out)?;
        out.push('\n');
        return ok(out, 0);
    }
    let shared = maps(Some(&pt.shared))?
        .into_iter()
        .map(|p| py_text(get(p, "text")?))
        .collect::<Option<Vec<_>>>()?;
    let mut out = format!("shared across {} sourced companies:\n", pt.companies);
    let share: Vec<String> = pt
        .share
        .iter()
        .map(|(s, v)| format!("{s} {:.0}%", v * 100.0))
        .collect();
    out += &format!("  how many companies use each step: {}\n", share.join(", "));
    out += &format!("  typical order: {}\n", pt.typical.join(" → "));
    let transitions: Vec<String> = pt
        .transitions
        .iter()
        .map(|(a, b, k)| format!("{a} → {b} ({k})"))
        .collect();
    out += &format!("  common transitions: {}\n", transitions.join("; "));
    let mut ai = pt.ai.clone();
    ai.sort();
    let ai: Vec<String> = ai.iter().map(|(k, v)| format!("{k}={v}")).collect();
    out += &format!("  AI tools allowed: {}\n", ai.join(", "));
    for text in shared {
        out += &format!("  AI pattern: {text}\n");
    }
    out += &format!(
        "  default loop for unknown companies (level 3): {}\n",
        default_loop(&pt, 3).join(" → ")
    );
    ok(out, 0)
}

// ---------- research stale ----------

/// `rows[:top]` with Python's slice bounds.
fn head<T>(rows: &[T], top: i64) -> &[T] {
    let len = rows.len() as i64;
    let end = if top >= 0 {
        top.min(len)
    } else {
        (len + top).max(0)
    };
    &rows[..end as usize]
}

/// The casefolded company names of `jobs/strategy.json` tiers.
fn pipeline(io: &Io) -> Option<Vec<String>> {
    let path = io.sub(&["jobs", "strategy.json"])?;
    let plan = pairs(io.read_json(&path)?)?;
    let mut out = Vec::new();
    for (_, rows) in map_or_empty(get(&plan, "tiers"))? {
        for row in maps(Some(&rows))? {
            let Some(Canon::Str(company)) = get(row, "company") else {
                return None;
            };
            out.push(casefold(company));
        }
    }
    Some(out)
}

struct StaleRow {
    id: String,
    url: String,
    age: i64,
    companies: Vec<String>,
    in_pipeline: bool,
}

const RESEARCH_UNREADABLE: &str = "error: the saved plan, a research file or an installed plugin cannot be read; rebuild the plan with careerbrew jobs strategy or restore the plugin (breaks US-103)\n";

fn research_stale(args: &Parsed, ctx: &Ctx, io: &Io, terms: &[String]) -> Option<Outcome> {
    let days = args.int("days")?;
    let top = args.int("top")?;
    let today = py_now(ctx)?.date_naive();
    let srcs = sources(io)?;
    let mut used_by: Vec<(String, Vec<String>)> = Vec::new();
    for (cid, c) in companies(io)? {
        let mut ids = texts(get(&c, "sources"))?;
        ids.extend(texts(get(&map_or_empty(get(&c, "ai_policy"))?, "sources"))?);
        for s in maps(get(&c, "loop"))? {
            ids.extend(texts(get(s, "sources"))?);
        }
        let name = match get(&c, "name") {
            None => cid.clone(),
            Some(Canon::Str(name)) => name.clone(),
            _ => return None,
        };
        for id in ids {
            match used_by.iter_mut().find(|(have, _)| *have == id) {
                Some(slot) => slot.1.push(name.clone()),
                None => used_by.push((id, vec![name.clone()])),
            }
        }
    }
    let pipeline = pipeline(io)?;
    let mut rows: Vec<StaleRow> = Vec::new();
    for (sid, s) in &srcs {
        let checked = text_or(s, "checked", "1970-01-01")?;
        // `date.fromisoformat` also takes the compact and the week forms.
        let date = super::rust16::iso_date(&checked)?
            .parse::<chrono::NaiveDate>()
            .ok()?;
        let age = (today - date).num_days();
        if age > days {
            let url = py_text(get(s, "url")?)?;
            let mut names = used_by
                .iter()
                .find(|(have, _)| have == sid)
                .map(|(_, names)| names.clone())
                .unwrap_or_default();
            names.sort();
            names.dedup();
            let mut in_pipeline = false;
            for name in &names {
                in_pipeline |= pipeline.contains(&casefold(name));
            }
            rows.push(StaleRow {
                id: sid.clone(),
                url,
                age,
                companies: names,
                in_pipeline,
            });
        }
    }
    rows.sort_by_key(|r| (!r.in_pipeline, -r.age));
    // One `say` per line.
    let say = |text: &str| say_text(text, terms);
    let mut out = say(&format!("{} source(s) older than {days} days", rows.len()));
    for r in head(&rows, top) {
        let flag = if r.in_pipeline { " [pipeline]" } else { "" };
        let names = r.companies.join(", ");
        let names = if names.is_empty() { "strategy" } else { &names };
        out += &say(&format!(
            "  {}d  {}{flag}  {}  ({names})",
            r.age, r.id, r.url
        ));
    }
    if !rows.is_empty() {
        out.push_str(&say(
            "re-check with the browser-research skill, then rerun cargo xtask import-research",
        ));
    }
    ok(out, 0)
}

// ---------- jobs interview-gaps ----------

fn jobs_interview_gaps(args: &Parsed, ctx: &Ctx, io: &Io) -> Option<Outcome> {
    let path = io.sub(&["jobs", "strategy.json"])?;
    let plan = pairs(io.read_json(&path)?)?;
    let tiers = map_or_empty(get(&plan, "tiers"))?;
    let mut tiered: Vec<(&str, String, String)> = Vec::new();
    for tier in ["dream", "target", "practice"] {
        for row in maps(get(&tiers, tier))? {
            let Some(Canon::Str(company)) = get(row, "company") else {
                return None;
            };
            tiered.push((tier, company.clone(), text_or(row, "want", "0")?));
        }
    }
    // An empty plan: the best scored reports, as `strategy.report_rows()`.
    if tiered.is_empty() {
        let top = args.int("top").unwrap_or(20);
        let mut rows = careerbrew_career::strategy::scored_companies(&ctx.root)?;
        rows.sort_by(|a, b| b.1.total_cmp(&a.1));
        // Python's `rows[:top]`: a negative count drops from the end.
        let count = usize::try_from(top.unsigned_abs()).ok()?;
        let keep = if top < 0 {
            rows.len().saturating_sub(count)
        } else {
            count
        };
        for (company, want) in rows.into_iter().take(keep) {
            tiered.push(("unplanned", company, careerbrew_reports::py_repr(want)));
        }
    } else {
        args.accept(&["top"]); // It limits the empty-plan reports only.
    }
    let cs = companies(io)?;
    let mut seen: Vec<String> = Vec::new();
    let mut missing: Vec<(&str, String, String)> = Vec::new();
    for (tier, company, want) in tiered {
        let key = casefold(&company);
        if seen.contains(&key) {
            continue;
        }
        seen.push(key);
        if find_company(&cs, &company)?.is_none() {
            missing.push((tier, company, want));
        }
    }
    let mut out = format!(
        "{}/{} pipeline companies have a sourced interview loop\n",
        seen.len() - missing.len(),
        seen.len()
    );
    for (tier, company, want) in missing {
        out += &format!("  research next: {company} ({tier}, Want {want}) -> ask your agent: research how {company} interviews (company-research skill)\n");
    }
    ok(out, 0)
}

// ---------- interview ----------

struct Info<'a> {
    company: String,
    known: bool,
    steps: Vec<Pairs>,
    uncovered: Vec<String>,
    company_tips: Option<&'a Canon>,
    values: Option<&'a Canon>,
    remote_policy: Option<&'a Canon>,
    presence_local: Option<&'a Canon>,
    ai_policy: Option<&'a Canon>,
    ai_shared: Option<Canon>,
    checked: Option<&'a Canon>,
}

/// `cite(ids)` of `interview.render`.
fn cite(
    ids: Option<&Canon>,
    with_sources: bool,
    src: &[(String, Pairs)],
    order: &mut Vec<String>,
) -> Option<String> {
    if !with_sources {
        return Some(String::new());
    }
    let mut nums = Vec::new();
    for id in texts(ids)? {
        if src.iter().any(|(k, _)| *k == id) {
            if !order.contains(&id) {
                order.push(id.clone());
            }
            let at = order.iter().position(|k| *k == id)?;
            nums.push((at + 1).to_string());
        }
    }
    Some(if nums.is_empty() {
        String::new()
    } else {
        format!(" [{}]", nums.join(","))
    })
}

fn truthy_map(value: Option<&Canon>) -> Option<Option<&Pairs>> {
    match value {
        Some(value) if truthy(value) => match value {
            Canon::Map(fields) => Some(Some(fields)),
            _ => None,
        },
        _ => Some(None),
    }
}

/// `interview.render(info, with_sources)`.
fn render(info: &Info, src: &[(String, Pairs)], with_sources: bool) -> Option<String> {
    let mut order: Vec<String> = Vec::new();
    let o = &mut order;
    let mut lines: Vec<String> = vec![format!("# Interview loop: {}", info.company), String::new()];
    if !info.known {
        lines.push("No sourced loop for this company yet: this is the shared default for the level, built from the steps that more than half of the sourced companies use, with room for system design from level 3 and offer negotiation. We trim the default to the median length of complete loops unless that would drop a kind of round (see `careerbrew interview-patterns`). Run the careerbrew-company-research skill to add one.".into());
        lines.push(String::new());
    } else if !missing_rounds(&info.uncovered).is_empty() {
        let kinds = missing_rounds(&info.uncovered).join(" or ");
        lines.push(format!("Partial loop: the sources name no {kinds} round. Your study plan keeps {kinds} practice from the shared default loop."));
        lines.push(String::new());
    }
    if let Some(checked) = info.checked.filter(|v| truthy(v)) {
        lines.push(format!("Loop checked: {}", py_text(checked)?));
        lines.push(String::new());
    }
    if let Some(rp) = truthy_map(info.remote_policy)? {
        let text = text_or(rp, "text", "")?;
        let c = cite(get(rp, "sources"), with_sources, src, o)?;
        lines.push(format!("Remote policy: {text}{c}"));
    }
    if let Some(tp) = truthy_map(info.presence_local)? {
        let value = text_or(tp, "value", "None")?;
        let note = text_or(tp, "note", "")?;
        let c = cite(get(tp, "sources"), with_sources, src, o)?;
        lines.push(format!("Local presence: {value}. {note}{c}"));
    }
    if let Some(ap) = truthy_map(info.ai_policy)? {
        let allowed = text_or(ap, "allowed", "unknown")?;
        let summary = text_or(ap, "summary", "")?;
        let checked = text_or(ap, "checked", "?")?;
        let c = cite(get(ap, "sources"), with_sources, src, o)?;
        lines.push(format!(
            "AI tools in this process: {allowed}. {summary} (checked {checked}){c}"
        ));
    }
    if let Some(shared) = info.ai_shared.as_ref().filter(|v| truthy(v)) {
        lines.push(String::new());
        lines.push("AI tools: this company has no sourced AI rule yet. Ask the recruiter. What sourced companies share:".into());
        for p in maps(Some(shared))? {
            let text = py_text(get(p, "text")?)?;
            let c = cite(get(p, "sources"), with_sources, src, o)?;
            lines.push(format!("- {text}{c}"));
        }
    }
    if let Some(values) = info.values.filter(|v| truthy(v)) {
        lines.push(format!(
            "Published values or principles: {}",
            texts(Some(values))?.join("; ")
        ));
    }
    for (n, st) in info.steps.iter().enumerate() {
        let id = py_text(get(st, "id")?)?;
        let name = text_or(st, "name", &id)?;
        let minutes = text_or(st, "typical_minutes", "?")?;
        let description = match get(st, "description") {
            None => String::new(),
            Some(Canon::Str(text)) => text.clone(),
            Some(_) => return None,
        };
        let c = cite(get(st, "sources"), with_sources, src, o)?;
        lines.push(String::new());
        lines.push(format!("## {}. {name} (~{minutes} min)", n + 1));
        lines.push(description + &c);
        if get(st, "company_notes").is_some_and(truthy) {
            let notes = py_text(get(st, "company_notes")?)?;
            let c = cite(get(st, "company_sources"), with_sources, src, o)?;
            lines.push(format!("At {}: {notes}{c}", info.company));
        }
        if let Some(evaluated) = get(st, "evaluated").filter(|v| truthy(v)) {
            let parts: Vec<String> = texts(Some(evaluated))?
                .iter()
                .map(|e| format!("{}.", e.trim_end_matches('.')))
                .collect();
            lines.push(format!("They evaluate: {}", parts.join(" ")));
        }
        for t in maps(get(st, "tips"))? {
            let c = cite(get(t, "sources"), with_sources, src, o)?;
            lines.push(format!("- Tip: {}{c}", py_text(get(t, "text")?)?));
        }
        for t in maps(get(st, "traps"))? {
            let c = cite(get(t, "sources"), with_sources, src, o)?;
            lines.push(format!("- Avoid: {}{c}", py_text(get(t, "text")?)?));
        }
    }
    if let Some(tips) = info.company_tips.filter(|v| truthy(v)) {
        lines.push(String::new());
        lines.push("## Company tips".into());
        for t in maps(Some(tips))? {
            let text = py_text(get(t, "text")?)?;
            let c = cite(get(t, "sources"), with_sources, src, o)?;
            lines.push(format!("- {text}{c}"));
        }
    }
    if with_sources && !o.is_empty() {
        lines.push(String::new());
        lines.push("## Sources".into());
        for (k, id) in o.iter().enumerate() {
            let (_, s) = src.iter().find(|(have, _)| have == id)?;
            let title = py_text(get(s, "title")?)?;
            let url = py_text(get(s, "url")?)?;
            lines.push(format!("{}. {title}: {url}", k + 1));
        }
    }
    Some(lines.join("\n") + "\n")
}

/// `runs.pro_data_link()`: the set `pro_data_url`, else empty. None for a
/// value that is not text.
fn pro_data_link(ctx: &Ctx, io: &Io) -> Option<String> {
    let value = io
        .store()
        .read_yaml(
            &ctx.root.join("settings.yaml"),
            Canon::Map(Vec::new()),
            false,
        )
        .ok()?;
    let settings = pairs(value)?;
    match get(&settings, "pro_data_url") {
        Some(Canon::Str(url)) => Some(url.clone()),
        Some(other) if truthy(other) => None,
        _ => Some(String::new()),
    }
}

fn interview(args: &Parsed, ctx: &Ctx, io: &Io) -> Option<Outcome> {
    let raw = args.text("company")?;
    let level = args.int("level");
    let show = args.flag("show");
    let with_sources = !args.flag("no_sources");
    if raw.chars().any(char::is_control) {
        return blame("company name holds a control character");
    }
    let company = raw.trim();
    if company.is_empty() {
        return Some(value_error(ctx, "interview", NO_COMPANY));
    }
    let level = level?;
    // A set `pro_data_url` adds one link line (issue #306).
    let pro_url = pro_data_link(ctx, io)?;
    let cs = companies(io)?;
    let steps_file = yaml_map(io, &knowledge().join("interview").join("steps.yaml"))?;
    let all = match get(&steps_file, "steps") {
        None => Vec::new(),
        Some(Canon::Map(all)) => all.clone(),
        Some(_) => return None,
    };
    let info = match find_company(&cs, company)? {
        Some(c) => {
            let mut steps = Vec::new();
            let mut ids = Vec::new();
            for (step, s) in loop_steps(c)? {
                ids.push(step.clone());
                let notes = get(s, "notes")
                    .cloned()
                    .unwrap_or(Canon::Str(String::new()));
                let srcs = get(s, "sources")
                    .cloned()
                    .unwrap_or(Canon::List(Vec::new()));
                steps.push(merged_step(&all, &step, notes, srcs)?);
            }
            // `[] if c.get("complete") is True else uncovered(...)`.
            let uncovered = match get(c, "complete") {
                Some(Canon::Bool(true)) => Vec::new(),
                _ => uncovered(&patterns(io)?, &ids, level),
            };
            Info {
                company: text_or(c, "name", company)?,
                known: true,
                steps,
                uncovered,
                company_tips: get(c, "company_tips"),
                values: get(c, "values_or_principles"),
                remote_policy: get(c, "remote_policy"),
                presence_local: get(c, "local_presence"),
                ai_policy: get(c, "ai_policy"),
                ai_shared: None,
                checked: get(c, "checked"),
            }
        }
        None => {
            let pt = patterns(io)?;
            let steps = default_loop(&pt, level)
                .iter()
                .map(|id| merged_step(&all, id, Canon::Str(String::new()), Canon::List(Vec::new())))
                .collect::<Option<Vec<_>>>()?;
            Info {
                company: company.to_owned(),
                known: false,
                steps,
                uncovered: Vec::new(),
                company_tips: None,
                values: None,
                remote_policy: None,
                presence_local: None,
                ai_policy: None,
                ai_shared: Some(pt.shared),
                checked: None,
            }
        }
    };
    let src = sources(io)?;
    let mut text = render(&info, &src, with_sources)?;
    if !pro_url.is_empty() {
        text.push_str(&format!(
            "\nMaintained interview loops and ladders: join the Pro data waitlist at {pro_url}\n"
        ));
    }
    // `cli.cmd_interview`: the casefolded name, other characters as `-`.
    let slug: String = casefold(raw)
        .chars()
        .map(|c| if is_alnum(c) { c } else { '-' })
        .collect();
    if !show && !plain_path(ctx.root.to_str()?) {
        return None;
    }
    let dir = ctx.root.join("out");
    std::fs::create_dir_all(&dir).ok()?;
    let path = dir.join(format!("interview-{slug}.md"));
    let shown = path.to_str()?.to_owned();
    std::fs::write(&path, &text).ok()?;
    let stdout = if show {
        text + "\n"
    } else {
        format!(
            "{}: {} step(s) ({}); full guide with tips and sources: {shown}\n",
            info.company,
            info.steps.len(),
            if info.known && !info.uncovered.is_empty() {
                "partial sourced company loop"
            } else if info.known {
                "sourced company loop"
            } else {
                "shared default loop"
            }
        )
    };
    ok(stdout, 0)
}

// ---------- prep check (prep.py) ----------
//
// With no tutor card, attempt or gap-item file every item is unseen and
// `tutor.readiness(...)` is 0.0; else the tutor engine computes it.

/// The characters Python's `str.strip()` removes from ASCII text.
const PY_ASCII_SPACE: &[char] = &[
    ' ', '\t', '\n', '\r', '\x0b', '\x0c', '\x1c', '\x1d', '\x1e', '\x1f',
];

/// `prep.GLOBAL_ASK`: id, text, weight, action.
const GLOBAL_ASK: &[(&str, &str, i64, &str)] = &[
    (
        "logistics",
        "Date, time zone, interviewer names, and the call or onsite link are confirmed",
        2,
        "Reply to the recruiter to confirm the schedule and ask who you will meet.",
    ),
    (
        "environment",
        "Camera, mic, IDE or coding pad, and internet are tested in the same setup",
        1,
        "Do a 10-minute test call and open the coding tool they named.",
    ),
    (
        "company-research",
        "You can explain the product, the team's mission, and two recent company events",
        2,
        "Read the careers page, the engineering blog, and the latest company news; write 5 bullet notes.",
    ),
    (
        "questions",
        "You have at least 3 questions to ask each interviewer type",
        1,
        "Write 3 questions per interviewer: about the team, the work, and how success is measured.",
    ),
    (
        "why-company",
        "You have a 60-second, specific answer to 'why this company'",
        2,
        "Draft it from your Want score reasons and the company's mission; say it out loud twice.",
    ),
];

/// `interview.STEP_TOPICS`.
const STEP_TOPICS: &[(&str, &str)] = &[
    ("technical-phone-screen", "data structures"),
    ("coding-onsite", "data structures"),
    ("online-assessment", "data structures"),
    ("pair-programming", "data structures"),
    ("system-design", "system design"),
    ("behavioral", "behavioral"),
    ("bar-raiser", "behavioral"),
    ("hiring-manager", "behavioral"),
];

/// The tutor files `tutor.readiness` reads (through `items`, `cards` and
/// `attempts`).
const TUTOR_FILES: &[&str] = &["gap-items.yaml", "cards.json", "attempts.jsonl"];

/// The key order of one checklist item as Python builds the dict.
#[derive(Clone, Copy)]
enum Shape {
    /// `{**g, "step": "all", "auto": False}`, then `done`.
    Global,
    /// `_auto_items`: `done` before `auto`, then `step`.
    Auto,
    /// The other items: `step`, `auto`, `action`, then `done`.
    Plain,
}

struct PrepItem {
    id: String,
    text: String,
    weight: i64,
    step: String,
    auto: bool,
    action: String,
    done: bool,
    shape: Shape,
}

impl PrepItem {
    fn plain(id: &str, text: String, weight: i64, step: &str, action: String) -> PrepItem {
        PrepItem {
            id: id.to_owned(),
            text,
            weight,
            step: step.to_owned(),
            auto: false,
            action,
            done: false,
            shape: Shape::Plain,
        }
    }

    fn json(&self) -> J {
        let s = |text: &str| J::Str(text.to_owned());
        let id = ("id", s(&self.id));
        let text = ("text", s(&self.text));
        let weight = ("weight", J::Int(self.weight.to_string()));
        let step = ("step", s(&self.step));
        let auto = ("auto", J::Bool(self.auto));
        let action = ("action", s(&self.action));
        let done = ("done", J::Bool(self.done));
        let fields = match self.shape {
            Shape::Global => [id, text, weight, action, step, auto, done],
            Shape::Auto => [id, text, weight, done, auto, action, step],
            Shape::Plain => [id, text, weight, step, auto, action, done],
        };
        J::Map(
            fields
                .into_iter()
                .map(|(key, value)| (key.to_owned(), value))
                .collect(),
        )
    }
}

/// `d[key] = value` on ordered text keys.
fn set_answer(answers: &mut Vec<(String, bool)>, key: &str, value: bool) {
    match answers.iter_mut().find(|(have, _)| have == key) {
        Some(slot) => slot.1 = value,
        None => answers.push((key.to_owned(), value)),
    }
}

fn answer(answers: &[(String, bool)], key: &str) -> Option<bool> {
    answers
        .iter()
        .find(|(have, _)| have == key)
        .map(|(_, v)| *v)
}

/// `round(k / n, 3)` for counts, or None on a decimal tie at the fourth
/// place (where the binary value of `k / n` decides the rounding).
fn round3(k: usize, n: usize) -> Option<f64> {
    let (k, n) = (k as u64, n as u64);
    if n == 0 {
        return None;
    }
    let scaled = k * 1000;
    let (q, r) = (scaled / n, scaled % n);
    if 2 * r == n {
        return None;
    }
    let m = if 2 * r > n { q + 1 } else { q };
    Some(m as f64 / 1000.0)
}

/// True when no tutor file exists (`paths.sub` makes the folder, as Python
/// does when it reads them).
fn tutor_blank(io: &Io) -> Option<bool> {
    for name in TUTOR_FILES {
        let path = io.sub(&["tutor", name])?;
        if path.exists() || path.is_symlink() {
            return Some(false);
        }
    }
    Some(true)
}

/// One `events.emit` row whose values are already JSON text (numbers or
/// quoted ids), keys sorted as `json.dumps(sort_keys=True)` writes them.
fn emit_json(ctx: &Ctx, event: &str, fields: &[(&str, String)]) {
    use std::io::Write;
    if !ctx.env.caps.events_on {
        return;
    }
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let quote = |text: &str| {
        let mut out = String::new();
        crate::render::py_string(text, &mut out);
        out
    };
    let mut pairs: Vec<(&str, String)> = vec![
        ("event", quote(event)),
        ("ts", quote(&crate::events::stamp(secs))),
        ("v", quote(crate::events::version())),
    ];
    pairs.extend(fields.iter().map(|(k, v)| (*k, v.clone())));
    pairs.sort_by(|a, b| a.0.cmp(b.0));
    let mut line = String::from("{");
    for (i, (key, value)) in pairs.iter().enumerate() {
        if i > 0 {
            line.push_str(", ");
        }
        crate::render::py_string(key, &mut line);
        line.push_str(": ");
        line.push_str(value);
    }
    line.push_str("}\n");
    let logs = ctx.root.join("logs");
    if std::fs::create_dir_all(&logs).is_err() {
        return;
    }
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(logs.join("events.jsonl"))
    {
        let _ = file.write_all(line.as_bytes());
    }
}

/// `prep.load_answers(path, yes)`. The file is read relative to the working
/// folder, as `Path(path)` reads it; any read or parse error refuses.
fn load_answers(args: &Parsed) -> Option<Vec<(String, bool)>> {
    let mut out = Vec::new();
    if let Some(path) = args.text("answers").filter(|path| !path.is_empty()) {
        if !std::fs::metadata(path).ok()?.is_file() {
            return None;
        }
        let text = String::from_utf8(std::fs::read(path).ok()?).ok()?;
        if text.starts_with('\u{feff}') {
            return None;
        }
        let Ok(Canon::Map(items)) = careerbrew_vault::json_yaml::json_read(&text) else {
            return blame("answers file is not a JSON object");
        };
        if !unique(&items) {
            return None;
        }
        for (key, value) in &items {
            let Canon::Str(key) = key else { return None };
            set_answer(&mut out, key, truthy(value));
        }
    }
    if let Some(yes) = args.text("yes") {
        for part in yes.split(',') {
            let id = part.trim_matches(careerbrew_policy::text::is_space);
            if !id.is_empty() {
                set_answer(&mut out, id, true);
            }
        }
    }
    Some(out)
}

/// Read and normalize stored competency labels, as for a new story.
pub(super) fn stored_story_competencies(value: Option<&Canon>) -> Option<Vec<String>> {
    let labels: Vec<&str> = match value {
        None => return Some(Vec::new()),
        Some(value) if !truthy(value) => return Some(Vec::new()),
        Some(Canon::List(items)) => items
            .iter()
            .map(|item| match item {
                Canon::Str(s) => Some(s.as_str()),
                _ => None,
            })
            .collect::<Option<_>>()?,
        _ => return None,
    };
    Some(normalize_competencies(labels))
}

/// Count complete STAR stories and their distinct competencies.
fn story_counts(io: &Io) -> Option<(usize, usize)> {
    let path = io.sub(&["prep", "stories.yaml"])?;
    let data = yaml_map(io, &path)?;
    let stories = match get(&data, "stories") {
        None => return Some((0, 0)),
        Some(Canon::List(items)) => items,
        Some(_) => return None,
    };
    let mut complete = 0;
    let mut comps = std::collections::BTreeSet::new();
    for story in stories {
        let Canon::Map(fields) = story else {
            return None;
        };
        if !unique(fields) {
            return None;
        }
        if ["situation", "action", "result"].iter().all(
            |field| matches!(get(fields, field), Some(Canon::Str(text)) if !trim_story_text(text).is_empty()),
        ) {
            complete += 1;
            comps.extend(stored_story_competencies(get(fields, "competencies"))?);
        }
    }
    Some((complete, comps.len()))
}

/// `prep.history_path(company)`'s slug.
fn prep_slug(company: &str) -> String {
    let slug: String = casefold(company)
        .chars()
        .map(|c| if is_alnum(c) { c } else { '-' })
        .collect();
    let slug = slug.trim_matches('-');
    if slug.is_empty() {
        "company".to_owned()
    } else {
        slug.to_owned()
    }
}

const NO_COMPANY: &str = "name a company, e.g. careerbrew interview Stripe";

fn value_error(ctx: &Ctx, command: &str, message: &str) -> Outcome {
    super::rust14::cli_error(ctx, command, "valueerror", message)
}

/// `say` for the text form of `prep check`; `run` redacts the JSON form.
fn redacted(mut out: Outcome, json: bool, terms: &[String]) -> Outcome {
    if !json {
        let text = out.stdout.strip_suffix('\n').unwrap_or(&out.stdout);
        out.stdout = say_text(text, terms);
    }
    out
}

/// `str(Path(path))`: empty and `.` parts dropped.
fn pathlib_text(path: &str) -> String {
    let parts: Vec<&str> = path
        .split('/')
        .filter(|part| !part.is_empty() && *part != ".")
        .collect();
    let root = if path.starts_with('/') { "/" } else { "" };
    match format!("{root}{}", parts.join("/")) {
        text if text.is_empty() => ".".to_owned(),
        text => text,
    }
}

/// `input()` for one checklist item: None when the input ends.
fn ask_item(step: &str, text: &str, default: &str) -> Option<String> {
    use std::io::Write;
    let mut out = std::io::stdout().lock();
    write!(out, "[{step}] {text}? (y/n, Enter={default}) ").ok()?;
    out.flush().ok()?;
    let mut reply = String::new();
    (std::io::stdin().read_line(&mut reply).ok()? > 0).then_some(reply)
}

/// Read the complete checklist in a fixture process before the CLI hides completed items.
#[doc(hidden)]
pub fn prep_checklist_probe(company: &str) -> Option<Vec<(String, String, bool)>> {
    let vault = careerbrew_vault::transfer::Context::from_env().ok()?;
    let io = Io { ctx: &vault };
    let (name, _, steps) = loop_for(&io, company, 3)?;
    Some(
        checklist(&io, &name, &steps, None)?
            .into_iter()
            .map(|item| (item.id, item.text, item.done))
            .collect(),
    )
}

fn checklist(io: &Io, name: &str, steps: &[Pairs], mark: Option<&Canon>) -> Option<Vec<PrepItem>> {
    let mut items: Vec<PrepItem> = GLOBAL_ASK
        .iter()
        .map(|(id, text, weight, action)| PrepItem {
            shape: Shape::Global,
            ..PrepItem::plain(id, (*text).to_owned(), *weight, "all", (*action).to_owned())
        })
        .collect();
    if let Some(mark) = mark.filter(|mark| truthy(mark)) {
        let Canon::Map(fields) = mark else {
            return None;
        };
        let at = py_text(get(fields, "at")?)?;
        let reason = py_text(get(fields, "reason")?)?;
        items.insert(
            0,
            PrepItem::plain(
                "company:changed",
                format!("{name}'s interview process or sources changed on {at} ({reason}); you re-read the loop with `careerbrew interview {name} --show`"),
                4,
                "all",
                format!("Re-read the updated loop: careerbrew interview \"{name}\" --show"),
            ),
        );
    }
    let mut stories: Option<(usize, usize)> = None;
    let mut blank: Option<bool> = None;
    let context = io.ctx;
    let now = careerbrew_career::clock::py_now_utc(&context.root)?;
    for st in steps {
        let Some(Canon::Str(sid)) = get(st, "id") else {
            return None;
        };
        if let Some((_, topic)) = STEP_TOPICS.iter().find(|(id, _)| id == sid) {
            let is_blank = match blank {
                Some(b) => b,
                None => *blank.insert(tutor_blank(io)?),
            };
            let ready = if is_blank {
                0.0
            } else {
                careerbrew_tutor::engine::readiness(
                    &context.root,
                    knowledge().parent()?,
                    &careerbrew_career::career_ops::plugin_tutor_knowledge()?,
                    &[],
                    &[(*topic).to_owned()],
                    now,
                )
                .ok()?
            };
            items.push(PrepItem {
                id: format!("{sid}:readiness"),
                text: format!(
                    "Drill readiness on {topic} is at least 70% (now {:.0}%)",
                    ready * 100.0
                ),
                weight: 3,
                step: sid.clone(),
                auto: true,
                action: format!(
                    "Run `careerbrew drill session` focused on {topic} until readiness reaches 70%."
                ),
                done: ready >= 0.7,
                shape: Shape::Auto,
            });
        }
        if ["behavioral", "bar-raiser", "hiring-manager"].contains(&sid.as_str()) {
            let (n, c) = match stories {
                Some(counts) => counts,
                None => *stories.insert(story_counts(io)?),
            };
            items.push(PrepItem {
                id: format!("{sid}:stories"),
                text: format!("Story bank has >= 6 STAR stories over >= 4 competencies (now {n} stories, {c} competencies)"),
                weight: 3,
                step: sid.clone(),
                auto: true,
                action: "Add stories with `careerbrew prep story \"<title>\" --competencies a,b --situation \"...\" --action \"...\" --result \"...\"` (leadership, conflict, failure, impact, ambiguity, ownership).".into(),
                done: n >= 6 && c >= 4,
                shape: Shape::Auto,
            });
        }
        let preps: &[Canon] = match get(st, "prep") {
            None => &[],
            Some(value) if !truthy(value) => &[],
            Some(Canon::List(list)) => list,
            Some(_) => return None,
        };
        for (n, p) in preps.iter().enumerate() {
            let text = match p {
                Canon::Str(text) => text.clone(),
                Canon::Map(fields) => match get(fields, "text") {
                    None => String::new(),
                    Some(Canon::Str(text)) => text.clone(),
                    Some(_) => return None,
                },
                _ => return None,
            };
            items.push(PrepItem::plain(
                &format!("{sid}:prep{}", n + 1),
                text.clone(),
                1,
                sid,
                text,
            ));
        }
        if sid == "offer-negotiation" {
            items.push(PrepItem::plain(
                "offer:range",
                "You know the market salary range for this level and city from at least two sources".into(),
                2,
                sid,
                "Check levels.fyi and your country's public wage data for the role in your city; write your walk-away number.".into(),
            ));
        }
    }
    let mut grouped: Vec<PrepItem> = Vec::new();
    for item in items {
        let existing = grouped.iter_mut().find(|other| {
            if item.auto {
                other.auto && other.text == item.text
            } else {
                other.id == item.id
            }
        });
        if let Some(previous) = existing {
            previous.weight += item.weight;
            if matches!(item.step.as_str(), "coding-onsite" | "behavioral") {
                previous.id = item.id;
                previous.step = item.step;
            }
        } else {
            grouped.push(item);
        }
    }
    Some(grouped)
}

/// The saved checks of one company: the whole document and its runs.
fn history(io: &Io, path: &Path) -> Option<(Pairs, Vec<Canon>)> {
    let stored = io.read_json(path)?;
    let hist = if truthy(&stored) {
        match stored {
            Canon::Map(fields) if unique(&fields) => fields,
            _ => return None,
        }
    } else {
        vec![(Canon::Str("runs".to_owned()), Canon::List(Vec::new()))]
    };
    let Some(Canon::List(runs)) = get(&hist, "runs").cloned() else {
        return None;
    };
    Some((hist, runs))
}

/// `prep check`. A terminal run without answers asks each item.
fn prep_check(args: &Parsed, ctx: &Ctx, io: &Io, terms: &[String]) -> Option<Outcome> {
    use std::io::IsTerminal;
    let raw = args.text("company")?;
    if raw.chars().any(char::is_control) {
        return blame("company name holds a control character");
    }
    let company = raw.trim();
    let json = args.flag("json");
    // Python reads the answers file before it looks at the company.
    if let Some(path) = args.text("answers").filter(|path| !path.is_empty()) {
        let shown = pathlib_text(path);
        if std::fs::metadata(&shown).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound) {
            let message = format!(
                "[Errno 2] No such file or directory: {}",
                careerbrew_career::py::repr(&shown)
            );
            let out = super::rust14::cli_error(ctx, "prep.check", "filenotfounderror", &message);
            return Some(redacted(out, json, terms));
        }
    }
    if company.is_empty() {
        let out = value_error(ctx, "prep.check", NO_COMPANY);
        return Some(redacted(out, json, terms));
    }
    plugin_tutor_knowledge()?;
    let level = args.int("level")?;
    let top = args.int("top")?;
    let mut answers = load_answers(args)?;
    // `sys.stdin` is None when descriptor 0 is closed: that stays Python.
    if !Path::new("/dev/fd/0").exists() {
        return None;
    }
    let ask = std::io::stdin().is_terminal() && !json && answers.is_empty();
    let (name, known, steps) = loop_for(io, company, level)?;
    let folded = casefold(&name);
    let stale_path = io.sub(&["prep", "stale.json"])?;
    let marks = pairs(io.read_json(&stale_path)?)?;
    if !unique(&marks) {
        return None;
    }
    let mark = marks
        .iter()
        .find(|(key, _)| matches!(key, Canon::Str(k) if *k == folded))
        .map(|(_, value)| value);
    let mut items = checklist(io, &name, &steps, mark)?;
    let asked = |id: &str| items.iter().any(|it| !it.auto && it.id == id);
    let mut unknown: Vec<&str> = answers
        .iter()
        .map(|(id, _)| id.as_str())
        .filter(|id| !asked(id))
        .collect();
    if !unknown.is_empty() {
        unknown.sort_unstable();
        let valid: Vec<&str> = items
            .iter()
            .filter(|it| !it.auto)
            .map(|it| it.id.as_str())
            .collect();
        let message = format!(
            "Unknown or automatic answers {}, valid answers are {}",
            unknown.join(", "),
            valid.join(", ")
        );
        let out = value_error(ctx, "prep.check", &message);
        return Some(redacted(out, json, terms));
    }
    let slug = prep_slug(&name);
    if slug == "stale" {
        return blame("company name stale is reserved");
    }
    let hist_path = io.sub(&["prep", &format!("{slug}.json")])?;
    let s = |text: &str| Canon::Str(text.to_owned());
    let (_, asked_after) = history(io, &hist_path)?;
    let last: Pairs = match asked_after.last() {
        None => Vec::new(),
        Some(Canon::Map(row)) => match get(row, "answers") {
            Some(Canon::Map(last)) if unique(last) => last.clone(),
            _ => return None,
        },
        Some(_) => return None,
    };
    // Nothing may send the run to Python after a question, so the stored
    // scores of the trend are read first.
    let scored = |run: &Canon| {
        matches!(run, Canon::Map(fields)
            if get(fields, "score").and_then(score_of).and_then(|(x, _)| pct(x)).is_some())
    };
    if !asked_after.iter().rev().take(4).all(scored) {
        return None;
    }
    for it in items.iter_mut().filter(|it| !it.auto) {
        let previous = get(&last, &it.id).is_some_and(truthy);
        let done = match answer(&answers, &it.id) {
            Some(done) => done,
            None if ask => {
                let default = if previous { "y" } else { "n" };
                let Some(reply) = ask_item(&it.step, &it.text, default) else {
                    return ok(
                        "\nprep check stopped: the input ended, so nothing was saved\n".into(),
                        1,
                    );
                };
                let reply = reply.trim();
                if reply.is_empty() {
                    previous
                } else {
                    reply.starts_with(['y', 'Y'])
                }
            }
            None => previous,
        };
        it.done = done;
        set_answer(&mut answers, &it.id, done);
    }
    let total: i64 = items.iter().map(|it| it.weight).sum();
    let got: i64 = items.iter().filter(|it| it.done).map(|it| it.weight).sum();
    let score = round3(got as usize, total.max(1) as usize)?;
    let mut gaps: Vec<&PrepItem> = items.iter().filter(|it| !it.done).collect();
    gaps.sort_by_key(|item| (item.id != "company:changed", std::cmp::Reverse(item.weight)));
    // The questions can take minutes. Both files are read again under the
    // folder lock that `changes` takes to mark a company, and only this run
    // and the mark the person confirmed change (#3142).
    let saved = careerbrew_vault::lock::acquire_parent(&stale_path)
        .ok()
        .and_then(|lock| {
            let (hist, runs) = history(io, &hist_path)?;
            let fresh = pairs(io.read_json(&stale_path)?)?;
            let readable = unique(&fresh) && runs.iter().rev().take(4).all(scored);
            readable.then_some((lock, hist, runs, fresh))
        });
    let Some((lock, mut hist, mut runs, mut fresh)) = saved else {
        return ok(
            "\nprep check stopped: the saved files cannot be read now, so nothing was saved\n"
                .into(),
            1,
        );
    };
    let mut new_marks = None;
    if answer(&answers, "company:changed") == Some(true) {
        if let Some(at) = fresh
            .iter()
            .position(|(key, _)| matches!(key, Canon::Str(k) if *k == folded))
        {
            // A newer change of this company is not the one confirmed.
            if fresh[at].1 != Canon::Null && Some(&fresh[at].1) == mark {
                fresh.remove(at);
                new_marks = Some(fresh);
            }
        }
        // A new change must be confirmed again.
        answers.retain(|(key, _)| key != "company:changed");
    }
    let at = careerbrew_career::when::iso_seconds(&py_now_utc(ctx)?);
    runs.push(Canon::Map(vec![
        (s("at"), s(&at)),
        (s("score"), Canon::Float(score)),
        (
            s("answers"),
            Canon::Map(
                answers
                    .iter()
                    .map(|(key, value)| (s(key), Canon::Bool(*value)))
                    .collect(),
            ),
        ),
    ]));
    let mut trend = Vec::new();
    for run in &runs[runs.len().saturating_sub(5)..] {
        let Canon::Map(fields) = run else {
            return None;
        };
        trend.push(score_of(get(fields, "score")?)?);
    }
    let score_text = pct(score)?;
    let score_json = float_repr(score)?;
    let trend_text = trend
        .iter()
        .map(|(x, _)| pct(*x))
        .collect::<Option<Vec<_>>>()?
        .join(" → ");
    if let Some(slot) = hist
        .iter_mut()
        .find(|(key, _)| matches!(key, Canon::Str(k) if k == "runs"))
    {
        slot.1 = Canon::List(runs);
    }
    if let Some(kept) = new_marks {
        io.write_json(&stale_path, &Canon::Map(kept))?;
    }
    io.write_json(&hist_path, &Canon::Map(hist))?;
    drop(lock);
    emit_json(
        ctx,
        "prep.check",
        &[
            ("status", "\"ok\"".to_owned()),
            ("score", score_json),
            ("gaps", gaps.len().to_string()),
        ],
    );
    if json {
        let value = J::Map(vec![
            ("company".into(), J::Str(name)),
            ("known_loop".into(), J::Bool(known)),
            ("score".into(), J::Float(score)),
            (
                "trend".into(),
                J::List(trend.into_iter().map(|(_, j)| j).collect()),
            ),
            (
                "gaps".into(),
                J::List(gaps.iter().map(|it| it.json()).collect()),
            ),
        ]);
        let mut out = String::new();
        j_write(&value, 0, &mut out)?;
        out.push('\n');
        return ok(out, 0);
    }
    // One `say` per text; a gap is one text of two lines.
    let say = |text: &str| say_text(text, terms);
    let mut out = say(&format!(
        "prep for {name}: {score_text} ready (trend {trend_text}); {} gap(s)",
        gaps.len()
    ));
    for g in head(&gaps, top) {
        out.push_str(&say(&format!(
            "  [{}] {}\n      → {}",
            g.step, g.text, g.action
        )));
    }
    out.push_str(&say("answer items non-interactively: careerbrew prep check <company> --yes id,id   (ids via --json)"));
    ok(out, 0)
}
