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
//! `jobs` and `prep` are personal-only: on a corporate machine Python raises
//! `RoleError` and logs `cli.error`, so those runs refuse. Every refusal comes
//! before any write. YAML is written only where it is built from plain
//! words this module checks (the first story); any other YAML write stays
//! Python, as the vault emitter indents lists differently from
//! `yaml.safe_dump`.
use super::rust18::{emit, ok, py_now, py_now_utc, read_map_yaml, same_repo, zone_name};
use super::{say_text, Ctx, Said};
use crate::args::Parsed;
use crate::Outcome;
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
    if !personal(ctx) {
        return None;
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
        "jobs.unchoose" => (jobs_unchoose(args, &io)?, Said::One),
        "prep.story" => (prep_story(args, ctx, &io)?, Said::One),
        // One `say` text, the whole guide with `--show`.
        "interview" if same_repo() => (interview(args, ctx, &io)?, Said::One),
        "interview-patterns" if same_repo() => (interview_patterns(args, &io)?, listing),
        "research.stale" if same_repo() => (research_stale(args, ctx, &io)?, Said::Unknown),
        "jobs.interview-gaps" if same_repo() => (jobs_interview_gaps(&io)?, Said::Unknown),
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

/// `machine.guard(group)` passes: the role reads as personal. A truthy
/// `machine.yaml` that is not a mapping crashes `machine.info()` in Python.
/// Shared with `rust28b2` (`indie run`).
pub(super) fn personal(ctx: &Ctx) -> bool {
    read_map_yaml(&ctx.root.join("machine.yaml")).is_some()
        && careerbrew_setup::machine::role().is_ok_and(|role| role != "corporate")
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

/// Python truthiness of a stored value.
fn truthy(value: &Canon) -> bool {
    match value {
        Canon::Null => false,
        Canon::Bool(b) => *b,
        Canon::Int(n) => n.to_string() != "0",
        Canon::Float(f) => *f != 0.0,
        Canon::Str(s) | Canon::Date(s) | Canon::DateTime(s) => !s.is_empty(),
        Canon::List(items) => !items.is_empty(),
        Canon::Map(items) => !items.is_empty(),
    }
}

/// True when `pathlib.Path` prints `path` unchanged (copied from
/// `crate::routed`, which keeps it private).
fn plain_path(path: &str) -> bool {
    !(path.contains("//")
        || path.contains("/./")
        || path.starts_with("./")
        || path.ends_with("/.")
        || (path.len() > 1 && path.ends_with('/'))
        || path == ".")
}

/// `value or {}` as mapping pairs, or None for a truthy non-mapping.
fn pairs(value: Canon) -> Option<Vec<(Canon, Canon)>> {
    match value {
        Canon::Map(items) => Some(items),
        other if !truthy(&other) => Some(Vec::new()),
        _ => None,
    }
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
    let at = stage_at(args.text("date"), ctx)?;
    let path = io.sub(&["jobs", "applications.jsonl"])?;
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
    store.append_jsonl(&path, &[row]).ok()?;
    emit(
        ctx,
        "jobs.application",
        &[("status", stage), ("tier", tier)],
    );
    ok(format!("logged {tier} {stage}\n"), 0)
}

/// `strategy._stage_at`: now, or local noon of a past `YYYY-MM-DD` day,
/// stored in UTC. A future day, a bad date or another ISO spelling refuses,
/// so Python prints its error.
fn stage_at(day: Option<&str>, ctx: &Ctx) -> Option<String> {
    use careerbrew_career::when;
    let now = py_now_utc(ctx)?;
    let Some(day) = day.filter(|day| !day.is_empty()) else {
        return Some(when::iso_seconds(&now));
    };
    let day = when::date(day).ok()?;
    let today = py_now(ctx)?.date_naive();
    if day > today {
        return None;
    }
    if day == today {
        return Some(when::iso_seconds(&now));
    }
    let noon = when::attach(
        day.and_hms_opt(12, 0, 0)?,
        when::zone(&zone_name(ctx)?).ok()?,
    );
    Some(when::iso_seconds(&when::into(
        &noon,
        when::zone("UTC").ok()?,
    )))
}

// ---------- jobs choose, jobs unchoose ----------

const COOLDOWN_DAYS: i64 = 365;
const TIERS: &[&str] = &["dream", "target", "practice"];

/// `career_ops.report_id`: the number without its padding (`007` is `7`),
/// else the stripped text. None for text Python would strip, test or print
/// another way (anything but printable ASCII without quotes or backslashes,
/// so the `KeyError` text keeps its plain repr), or a number too long for
/// `int()` to read.
fn report_id(value: &str) -> Option<String> {
    if !printable(value) || value.contains(['\'', '"', '\\']) {
        return None;
    }
    let v = value.trim_matches(' ').trim_start_matches('#');
    Some(digits_id(v)?.unwrap_or_else(|| v.to_owned()))
}

/// `str(int(v))` for ASCII digits (`Some(Some(..))`), `Some(None)` for
/// other text, and None past Python's 4,300-digit `int()` limit.
fn digits_id(v: &str) -> Option<Option<String>> {
    if v.is_empty() || !v.bytes().all(|b| b.is_ascii_digit()) {
        return Some(None);
    }
    if v.len() > 4000 {
        return None;
    }
    let trimmed = v.trim_start_matches('0');
    Some(Some(
        if trimmed.is_empty() { "0" } else { trimmed }.to_owned(),
    ))
}

/// Python's `\s` on the lines this port reads: other whitespace refuses
/// the whole report folder first (`report_text`).
fn ws(c: char) -> bool {
    c == ' ' || c == '\t'
}

/// The company and role of one `_HEADS` pattern on one line, in the order Python's
/// backtracking finds it: `^#\s+(?:[^:\n—–]*:\s*)?(.+?)\s+SEP\s+(.+?)\s*$`.
/// A match can have an empty company after stripping whitespace.
fn head_company(line: &[char], sep: &[&[char]]) -> Option<(String, String)> {
    if line.first() != Some(&'#') {
        return None;
    }
    let run = |from: usize| line[from..].iter().take_while(|c| ws(**c)).count();
    let lead = run(1);
    // `\s+` after `#`, greedy: the longest run first.
    for j in (2..=1 + lead).rev() {
        let mut starts = Vec::new();
        // The optional prefix, tried first: only the full run of
        // `[^:\n—–]` can be followed by `:`.
        let m = line[j..]
            .iter()
            .take_while(|c| !matches!(c, ':' | '\n' | '—' | '–'))
            .count();
        if line.get(j + m) == Some(&':') {
            let after = j + m + 1;
            for w in (0..=run(after)).rev() {
                starts.push(after + w);
            }
        }
        starts.push(j);
        for p in starts {
            // `(.+?)` lazy: the shortest company first.
            for q in p + 1..line.len() {
                let r = run(q);
                if r == 0 {
                    continue;
                }
                let s = q + r;
                for kind in sep {
                    let end = s + kind.len();
                    if line.get(s..end) == Some(*kind)
                        && line.get(end).is_some_and(|c| ws(*c))
                        && line.len() > end + 1
                    {
                        let company: String = line[p..q].iter().collect();
                        let role: String = line[end..].iter().collect();
                        return Some((
                            company.trim_matches(ws).to_owned(),
                            role.trim_matches(ws).to_owned(),
                        ));
                    }
                }
            }
        }
    }
    None
}

/// `_heading(line) groups, stripped`: the first `_HEADS` kind that matches.
fn heading(line: &[char]) -> Option<(String, String)> {
    let kinds: [&[&[char]]; 3] = [&[&['—'], &['–']], &[&['-', '-']], &[&['-']]];
    kinds.iter().find_map(|sep| head_company(line, sep))
}

/// True when Python's `str.splitlines`, `\s` and `strip` read `text` as this
/// port does: no line break but `\n`, no control character but tab, and no
/// whitespace outside ASCII space and tab.
fn report_text(text: &str) -> bool {
    text.chars().all(|c| {
        c == '\n'
            || c == '\t'
            || c == ' '
            || !(c.is_control() || c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c))
    })
}

struct ReportFile {
    name: String,
    id: String,
    company: String,
    title: String,
    text: String,
}

/// The inputs of `career_ops.reports()`: every `reports/*.md` file named
/// `{digits}-…` whose first 40 lines hold a heading with a company. None
/// where Python would crash (a `*.md` entry that is no plain file, or a
/// read error) or might read the file another way (not UTF-8, another line
/// break or whitespace, a name outside ASCII or a `.MD` case variant).
fn report_files(ctx: &Ctx) -> Option<Vec<ReportFile>> {
    let folder = ctx.root.join("career-ops").join("reports");
    let Ok(entries) = std::fs::read_dir(&folder) else {
        // A missing folder globs nothing; another error stays Python.
        return (!folder.exists() && !folder.is_symlink()).then(Vec::new);
    };
    let mut files = Vec::new();
    let mut entries = entries.collect::<Result<Vec<_>, _>>().ok()?;
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let name = entry.file_name().into_string().ok()?;
        if !name.is_ascii() || name.chars().any(char::is_control) {
            return None;
        }
        if !name.ends_with(".md") {
            if name.to_ascii_lowercase().ends_with(".md") {
                return None;
            }
            continue;
        }
        if !entry.file_type().ok()?.is_file() {
            return None;
        }
        let text = String::from_utf8(std::fs::read(entry.path()).ok()?).ok()?;
        if !report_text(&text) {
            return None;
        }
        let digits: String = name.chars().take_while(char::is_ascii_digit).collect();
        if digits.is_empty() || !name[digits.len()..].starts_with('-') {
            continue;
        }
        let id = digits_id(&digits)??;
        let found = text.lines().take(40).find_map(|line| {
            let chars: Vec<char> = line.chars().collect();
            heading(&chars).filter(|(company, _)| !company.is_empty())
        });
        if let Some((company, title)) = found {
            files.push(ReportFile {
                name,
                id,
                company,
                title,
                text: text.lines().take(40).collect::<Vec<_>>().join("\n"),
            });
        }
    }
    Some(files)
}

/// `strategy.chosen()`: `store.read_json(path, {}) or {}`, as pairs.
fn chosen(io: &Io) -> Option<(PathBuf, Pairs)> {
    let path = io.sub(&["jobs", "chosen.json"])?;
    let picks = pairs(io.read_json(&path)?)?;
    unique(&picks).then_some((path, picks))
}

fn jobs_choose(args: &Parsed, ctx: &Ctx, io: &Io) -> Option<Outcome> {
    let posting = args.text("posting")?;
    let tier = args.text("tier")?;
    if !TIERS.contains(&tier) {
        return None;
    }
    let rid = report_id(posting)?;
    let files = report_files(ctx)?;
    let matching: Vec<_> = files.iter().filter(|file| file.id == rid).collect();
    let Some(report) = matching.first() else {
        // `say(str(KeyError(msg)).strip("'\""))`: the message itself.
        return ok(
            format!(
                "unknown career-ops report {posting} (evaluate the job first: `careerbrew ops mode oferta`)\n"
            ),
            1,
        );
    };
    if matching.len() > 1 {
        let names = matching
            .iter()
            .map(|file| file.name.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        return ok(
            format!("reports {names} share number {rid}, so it cannot name one job; give one of them a free number, then choose again\n"),
            1,
        );
    }
    if strategy::report_score(report)?.is_none() {
        return ok(
            format!("report {rid} has no score yet, so it would never show in a tier; finish its evaluation first (`careerbrew ops mode oferta`)\n"),
            1,
        );
    }
    if strategy::used_this_season(ctx, io, &files, &report.company)? {
        return ok(
            format!("report {rid}: its company used its interview loop this season (a screen or later in the last {COOLDOWN_DAYS} days), so it would never show in a tier\n"),
            1,
        );
    }
    let (path, mut picks) = chosen(io)?;
    let value = Canon::Str(tier.to_owned());
    match picks
        .iter_mut()
        .find(|(key, _)| matches!(key, Canon::Str(k) if *k == rid))
    {
        Some((_, old)) => *old = value,
        None => picks.push((Canon::Str(rid), value)),
    }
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

fn jobs_unchoose(args: &Parsed, io: &Io) -> Option<Outcome> {
    let posting = args.text("posting")?;
    let rid = report_id(posting)?;
    let (path, picks) = chosen(io)?;
    let kept: Pairs = picks
        .into_iter()
        .filter(|(key, _)| !matches!(key, Canon::Str(k) if *k == rid))
        .collect();
    let count = kept.len();
    io.write_json(&path, &Canon::Map(kept))?;
    ok(format!("removed {posting}; {count} job(s) chosen\n"), 0)
}

// ---------- prep story ----------

/// True when PyYAML writes `text` as a plain scalar on one line, unquoted:
/// ASCII letters, digits and single spaces, starting with a letter and
/// ending with a letter or digit, short, and no YAML 1.1 bool or null word.
fn plain_word(text: &str) -> bool {
    let bytes = text.as_bytes();
    let (Some(first), Some(last)) = (bytes.first(), bytes.last()) else {
        return false;
    };
    let words = ["yes", "no", "true", "false", "on", "off", "null", "y", "n"];
    text.len() <= 50
        && first.is_ascii_alphabetic()
        && last.is_ascii_alphanumeric()
        && !text.contains("  ")
        && bytes
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || *b == b' ')
        && !words.contains(&text.to_ascii_lowercase().as_str())
}

/// A story field: `''` when empty, else the plain word.
fn scalar(text: &str) -> Option<String> {
    if text.is_empty() {
        Some("''".into())
    } else if plain_word(text) {
        Some(text.to_owned())
    } else {
        None
    }
}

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
        let label = careerbrew_tutor::casefold(label);
        if !competencies.contains(&label) {
            competencies.push(label);
        }
    }
    competencies
}

fn prep_story(args: &Parsed, ctx: &Ctx, io: &Io) -> Option<Outcome> {
    let path = io.sub(&["prep", "stories.yaml"])?;
    // Only the first story is served: the YAML of stories already in the
    // bank is re-dumped by PyYAML, which stays Python.
    if path.exists() || path.is_symlink() {
        return None;
    }
    let title = scalar(args.text("title")?)?;
    if title == "''" {
        return None;
    }
    let competencies = normalize_competencies(args.text("competencies").unwrap_or("").split(','));
    if competencies.iter().any(|label| !plain_word(label)) {
        return None;
    }
    let field = |name: &str| scalar(args.text(name).unwrap_or(""));
    let (situation, action, result) = (field("situation")?, field("action")?, field("result")?);
    let added = careerbrew_career::when::strftime(&py_now_utc(ctx)?, "%Y-%m-%d");
    let comps = if competencies.is_empty() {
        " []\n".to_owned()
    } else {
        competencies
            .iter()
            .map(|c| format!("\n  - {c}"))
            .collect::<String>()
            + "\n"
    };
    let text = format!(
        "stories:\n- id: s01\n  title: {title}\n  competencies:{comps}  situation: {situation}\n  action: {action}\n  result: {result}\n  added: '{added}'\n"
    );
    io.write_text(&path, &text)?;
    ok("story s01 saved (1 in the bank)\n".into(), 0)
}

// ---------- interview knowledge (interview.py, research.py) ----------

type Pairs = Vec<(Canon, Canon)>;

/// `paths.REPO_ROOT / "knowledge"` of the checkout this binary was built from.
fn knowledge() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../knowledge")
}

/// `paths.extra_knowledge()`.
fn extra_knowledge() -> bool {
    std::env::var("CAREERBREW_EXTRA_KNOWLEDGE").map_or(true, |value| value != "0")
}

/// A dict lookup by text key (the maps hold each key once, as a dict does).
fn get<'a>(pairs: &'a [(Canon, Canon)], key: &str) -> Option<&'a Canon> {
    pairs.iter().find_map(|(k, v)| match k {
        Canon::Str(name) if name == key => Some(v),
        _ => None,
    })
}

/// `repr(float)` for a finite value Python prints without an exponent;
/// None for any other value.
fn float_repr(value: f64) -> Option<String> {
    if value == 0.0 {
        return Some(
            if value.is_sign_negative() {
                "-0.0"
            } else {
                "0.0"
            }
            .into(),
        );
    }
    if !(1e-4..1e16).contains(&value.abs()) {
        return None;
    }
    let text = format!("{value}");
    Some(if text.contains('.') {
        text
    } else {
        text + ".0"
    })
}

/// `str(value)` in an f-string, for the scalars whose text is certain.
fn py_text(value: &Canon) -> Option<String> {
    Some(match value {
        Canon::Null => "None".into(),
        Canon::Bool(true) => "True".into(),
        Canon::Bool(false) => "False".into(),
        Canon::Int(n) => n.to_string(),
        Canon::Float(f) => float_repr(*f)?,
        Canon::Str(s) | Canon::Date(s) => s.clone(),
        _ => return None,
    })
}

/// `str(d.get(key, default))`.
fn text_or(pairs: &[(Canon, Canon)], key: &str, default: &str) -> Option<String> {
    match get(pairs, key) {
        None => Some(default.to_owned()),
        Some(value) => py_text(value),
    }
}

/// A list of text items (`d.get(key, [])` iterated as text); a missing key is
/// empty, any other shape refuses.
fn texts(value: Option<&Canon>) -> Option<Vec<String>> {
    match value {
        None => Some(Vec::new()),
        Some(Canon::List(items)) => items
            .iter()
            .map(|item| match item {
                Canon::Str(s) => Some(s.clone()),
                _ => None,
            })
            .collect(),
        _ => None,
    }
}

/// A list of mappings (`d.get(key, [])` iterated as dicts).
fn maps(value: Option<&Canon>) -> Option<Vec<&Pairs>> {
    match value {
        None => Some(Vec::new()),
        Some(Canon::List(items)) => items
            .iter()
            .map(|item| match item {
                Canon::Map(pairs) => Some(pairs),
                _ => None,
            })
            .collect(),
        _ => None,
    }
}

/// `(d.get(key) or {})` as a mapping.
fn map_or_empty(value: Option<&Canon>) -> Option<Pairs> {
    match value {
        None => Some(Vec::new()),
        Some(value) => pairs(value.clone()),
    }
}

/// Text Python casefolds the same way as ASCII lowercase.
fn ascii_fold(text: &str) -> Option<String> {
    text.is_ascii().then(|| text.to_ascii_lowercase())
}

/// `store.read_yaml(path, {}) or {}` as a mapping (a knowledge file).
fn yaml_map(io: &Io, path: &Path) -> Option<Pairs> {
    let value = io
        .ctx
        .store()
        .read_yaml(path, Canon::Map(Vec::new()), true)
        .ok()?;
    pairs(value)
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

/// `interview._company_files()`: sorted base files, then plugin resources.
fn company_files() -> Option<Vec<PathBuf>> {
    let base = knowledge();
    // `plugins.resources("knowledge")` also lists this base folder.
    if base.join("knowledge").symlink_metadata().is_ok() {
        return None;
    }
    let dirs: &[&str] = if extra_knowledge() {
        &["companies-extra", "companies"]
    } else {
        &["companies"]
    };
    let mut found: Vec<(String, String)> = Vec::new();
    for dir in dirs {
        let path = base.join(dir);
        match std::fs::metadata(&path) {
            Ok(meta) if meta.is_dir() => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            _ => return None,
        }
        for entry in std::fs::read_dir(&path).ok()? {
            let name = entry.ok()?.file_name().into_string().ok()?;
            if !name.ends_with(".yaml") {
                continue;
            }
            // A dot name has an odd `Path.stem`; a folder or a broken link
            // named `*.yaml` makes Python fail.
            if name.starts_with('.') || !std::fs::metadata(path.join(&name)).ok()?.is_file() {
                return None;
            }
            found.push(((*dir).to_owned(), name));
        }
    }
    found.sort();
    let mut files: Vec<_> = found
        .into_iter()
        .map(|(dir, name)| base.join(dir).join(name))
        .collect();
    let plugins = careerbrew_setup::redaction::installed()?;
    let knowledge = careerbrew_setup::redaction::plugin_resources(&plugins, "knowledge")?;
    files.extend(knowledge.into_iter().map(|(_, path)| path).filter(|path| {
        path.parent()
            .and_then(Path::file_name)
            .is_some_and(|name| name == "companies")
            || path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("company-"))
    }));
    Some(files)
}

/// `interview.companies()`: casefolded id to company mapping.
fn companies(io: &Io) -> Option<Vec<(String, Pairs)>> {
    let mut out: Vec<(String, Pairs)> = Vec::new();
    for file in company_files()? {
        let data = yaml_map(io, &file)?;
        if !get(&data, "loop").is_some_and(truthy) {
            continue;
        }
        let id = match get(&data, "id") {
            None => file.file_stem()?.to_str()?.to_owned(),
            Some(Canon::Str(id)) => id.clone(),
            Some(Canon::Int(id)) => id.to_string(),
            _ => return None,
        };
        let key = ascii_fold(&id)?;
        match out.iter_mut().find(|(have, _)| *have == key) {
            Some(slot) => slot.1 = data,
            None => out.push((key, data)),
        }
    }
    Some(out)
}

/// `interview.find_company(name)`: Some(None) when no company matches.
fn find_company<'a>(cs: &'a [(String, Pairs)], name: &str) -> Option<Option<&'a Pairs>> {
    let key = ascii_fold(name)?;
    let key = key.trim_matches(' ');
    if let Some((_, c)) = cs.iter().find(|(k, _)| k == key) {
        return Some(Some(c));
    }
    let mut exact = None;
    let mut matched = None;
    let mut ambiguous = false;
    let wanted = company_key(key);
    for (id, c) in cs {
        let folded = match get(c, "name") {
            None => String::new(),
            Some(Canon::Str(name)) => ascii_fold(name)?,
            _ => return None,
        };
        if folded == key && exact.replace(c).is_some() {
            return None;
        }
        let mut aliases = texts(get(c, "aliases"))?;
        if aliases.iter().any(|alias| !alias.is_ascii()) {
            return None;
        }
        aliases.push(id.clone());
        aliases.push(folded);
        if !wanted.is_empty() && aliases.iter().any(|alias| company_key(alias) == wanted) {
            ambiguous |= matched.replace(c).is_some();
        }
    }
    if exact.is_none() && ambiguous {
        return None;
    }
    Some(exact.or(matched))
}

// Match the ASCII subset of interview.find_company. Other names use Python.
fn company_key(name: &str) -> String {
    let lower = name.to_ascii_lowercase();
    let mut key = lower.trim().trim_end_matches('.');
    while let Some((head, suffix)) = key.rsplit_once([' ', ',']) {
        let short = head.trim_end_matches([' ', ',', '.']);
        if short.is_empty()
            || !matches!(
                suffix,
                "inc"
                    | "incorporated"
                    | "llc"
                    | "ltd"
                    | "limited"
                    | "corp"
                    | "corporation"
                    | "co"
                    | "company"
                    | "gmbh"
                    | "ag"
                    | "sa"
                    | "plc"
                    | "bv"
                    | "oy"
                    | "ab"
                    | "pty"
            )
        {
            break;
        }
        key = short;
    }
    key.chars().filter(char::is_ascii_alphanumeric).collect()
}

/// The step ids of a company loop (`[s["step"] for s in c["loop"]]`).
fn loop_steps(c: &[(Canon, Canon)]) -> Option<Vec<(String, &Pairs)>> {
    maps(Some(get(c, "loop")?))?
        .into_iter()
        .map(|s| match get(s, "step") {
            Some(Canon::Str(step)) => Some((step.clone(), s)),
            _ => None,
        })
        .collect()
}

/// `round(k / n, 2)`, or None on a decimal tie at the third place (where
/// Python's half-even rounding of the exact value needs care).
fn round2(k: usize, n: usize) -> Option<f64> {
    let scaled = k * 200;
    if scaled.is_multiple_of(n) && !(scaled / n).is_multiple_of(2) {
        return None;
    }
    format!("{:.2}", k as f64 / n as f64).parse().ok()
}

struct Patterns {
    companies: usize,
    share: Vec<(String, f64)>,
    typical: Vec<String>,
    transitions: Vec<(String, String, i64)>,
    ai: Vec<(String, i64)>,
    shared: Canon,
}

fn bump<K: PartialEq>(counts: &mut Vec<(K, i64)>, key: K) {
    match counts.iter_mut().find(|(k, _)| *k == key) {
        Some(slot) => slot.1 += 1,
        None => counts.push((key, 1)),
    }
}

/// `interview.patterns(0.4)`.
fn patterns(io: &Io) -> Option<Patterns> {
    let cs = companies(io)?;
    let n = cs.len().max(1);
    let mut freq: Vec<(String, i64)> = Vec::new();
    let mut positions: Vec<(String, Vec<f64>)> = Vec::new();
    let mut pairs_seen: Vec<((String, String), i64)> = Vec::new();
    let mut ai: Vec<(String, i64)> = Vec::new();
    for (_, c) in &cs {
        let steps: Vec<String> = loop_steps(c)?.into_iter().map(|(s, _)| s).collect();
        let denom = steps.len().saturating_sub(1).max(1) as f64;
        let mut unique: Vec<&String> = Vec::new();
        for step in &steps {
            if !unique.contains(&step) {
                unique.push(step);
            }
        }
        for (i, step) in unique.iter().enumerate() {
            bump(&mut freq, (*step).clone());
            let at = i as f64 / denom;
            match positions.iter_mut().find(|(k, _)| k == *step) {
                Some(slot) => slot.1.push(at),
                None => positions.push(((*step).clone(), vec![at])),
            }
        }
        for pair in steps.windows(2) {
            bump(&mut pairs_seen, (pair[0].clone(), pair[1].clone()));
        }
        let policy = match get(c, "ai_policy") {
            Some(value) if truthy(value) => match value {
                Canon::Map(policy) => text_or(policy, "allowed", "unknown")?,
                _ => return None,
            },
            _ => "unknown".to_owned(),
        };
        bump(&mut ai, policy);
    }
    let mut ranked = freq.clone();
    ranked.sort_by_key(|(_, count)| -count);
    let median = |step: &str| -> f64 {
        let mut values = positions
            .iter()
            .find(|(k, _)| k == step)
            .map(|(_, v)| v.clone())
            .unwrap_or_default();
        values.sort_by(|a, b| a.total_cmp(b));
        values[values.len() / 2]
    };
    let mut typical: Vec<(String, f64)> = ranked
        .iter()
        .filter(|(_, count)| *count as f64 / n as f64 >= 0.4)
        .map(|(step, _)| (step.clone(), median(step)))
        .collect();
    typical.sort_by(|a, b| a.1.total_cmp(&b.1));
    let share = ranked
        .iter()
        .map(|(step, count)| Some((step.clone(), round2(*count as usize, n)?)))
        .collect::<Option<Vec<_>>>()?;
    pairs_seen.sort_by_key(|(_, count)| -count);
    let transitions = pairs_seen
        .into_iter()
        .take(8)
        .map(|((a, b), k)| (a, b, k))
        .collect();
    let strategy = yaml_map(io, &knowledge().join("strategy.yaml"))?;
    let shared = get(&strategy, "ai_shared_patterns")
        .cloned()
        .unwrap_or(Canon::List(Vec::new()));
    Some(Patterns {
        companies: cs.len(),
        share,
        typical: typical.into_iter().map(|(s, _)| s).collect(),
        transitions,
        ai,
        shared,
    })
}

const DEFAULT_LOOP: &[&str] = &[
    "recruiter-screen",
    "technical-phone-screen",
    "coding-onsite",
    "system-design",
    "behavioral",
    "offer-negotiation",
];

/// `interview.ROUNDS`: the kinds of round study prepares for, and their steps.
const ROUNDS: &[(&str, &[&str])] = &[
    (
        "coding",
        &[
            "technical-phone-screen",
            "coding-onsite",
            "online-assessment",
            "pair-programming",
            "take-home",
        ],
    ),
    ("system design", &["system-design"]),
    (
        "behavioral",
        &["behavioral", "hiring-manager", "bar-raiser"],
    ),
];

/// `interview.uncovered(steps, seniority)`: default-loop steps for a kind of
/// round the sourced loop does not name (issue #780).
fn uncovered(pt: &Patterns, steps: &[String], seniority: i64) -> Vec<String> {
    let have: Vec<&str> = ROUNDS
        .iter()
        .filter(|(_, ids)| ids.iter().any(|id| steps.iter().any(|s| s == id)))
        .map(|(kind, _)| *kind)
        .collect();
    default_loop(pt, seniority)
        .into_iter()
        .filter(|s| {
            ROUNDS
                .iter()
                .any(|(kind, ids)| ids.contains(&s.as_str()) && !have.contains(kind))
        })
        .collect()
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

/// `interview.default_loop(seniority)` from computed patterns.
fn default_loop(pt: &Patterns, seniority: i64) -> Vec<String> {
    let order: Vec<String> = if pt.typical.is_empty() {
        DEFAULT_LOOP.iter().map(|s| (*s).to_owned()).collect()
    } else {
        pt.typical.clone()
    };
    let mut out: Vec<String> = order
        .into_iter()
        .filter(|s| s != "offer-negotiation" && (seniority >= 3 || s != "system-design"))
        .collect();
    if seniority >= 3 && !out.iter().any(|s| s == "system-design") {
        let at = out.len().saturating_sub(1);
        out.insert(at, "system-design".to_owned());
    }
    out.push("offer-negotiation".to_owned());
    out
}

/// `json.dumps(value, indent=2)` (insertion order, `ensure_ascii`).
enum J {
    Int(String),
    Float(f64),
    Str(String),
    Bool(bool),
    Null,
    List(Vec<J>),
    Map(Vec<(String, J)>),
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

fn j_write(value: &J, level: usize, out: &mut String) -> Option<()> {
    let pad = |level: usize| "  ".repeat(level);
    match value {
        J::Null => out.push_str("null"),
        J::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        J::Int(n) => out.push_str(n),
        J::Float(f) => out.push_str(&float_repr(*f)?),
        J::Str(s) => crate::render::py_string(s, out),
        J::List(items) if items.is_empty() => out.push_str("[]"),
        J::Map(items) if items.is_empty() => out.push_str("{}"),
        J::List(items) => {
            out.push_str("[\n");
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push_str(",\n");
                }
                out.push_str(&pad(level + 1));
                j_write(item, level + 1, out)?;
            }
            out.push('\n');
            out.push_str(&pad(level));
            out.push(']');
        }
        J::Map(items) => {
            out.push_str("{\n");
            for (i, (key, item)) in items.iter().enumerate() {
                if i > 0 {
                    out.push_str(",\n");
                }
                out.push_str(&pad(level + 1));
                crate::render::py_string(key, out);
                out.push_str(": ");
                j_write(item, level + 1, out)?;
            }
            out.push('\n');
            out.push_str(&pad(level));
            out.push('}');
        }
    }
    Some(())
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
            out.push(ascii_fold(company)?);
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

fn research_stale(args: &Parsed, ctx: &Ctx, io: &Io) -> Option<Outcome> {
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
        if checked.starts_with("0000") {
            return None;
        }
        let date = careerbrew_career::when::date(&checked).ok()?;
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
                in_pipeline |= pipeline.contains(&ascii_fold(name)?);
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
    let mut out = format!("{} source(s) older than {days} days\n", rows.len());
    for r in head(&rows, top) {
        let flag = if r.in_pipeline { " [pipeline]" } else { "" };
        let names = r.companies.join(", ");
        let names = if names.is_empty() { "strategy" } else { &names };
        out += &format!("  {}d  {}{flag}  {}  ({names})\n", r.age, r.id, r.url);
    }
    if !rows.is_empty() {
        out.push_str(
            "re-check with the browser-research skill, then rerun scripts/import-research.py\n",
        );
    }
    ok(out, 0)
}

// ---------- jobs interview-gaps ----------

/// True for printable ASCII: Python's `strip` and `casefold` then act as
/// trimming spaces and ASCII lowercase.
fn printable(text: &str) -> bool {
    text.bytes().all(|b| (b' '..=b'~').contains(&b))
}

fn jobs_interview_gaps(io: &Io) -> Option<Outcome> {
    let path = io.sub(&["jobs", "strategy.json"])?;
    let plan = pairs(io.read_json(&path)?)?;
    let tiers = map_or_empty(get(&plan, "tiers"))?;
    let mut tiered: Vec<(&str, String, String)> = Vec::new();
    for tier in ["dream", "target", "practice"] {
        for row in maps(get(&tiers, tier))? {
            let Some(Canon::Str(company)) = get(row, "company") else {
                return None;
            };
            if !printable(company) {
                return None;
            }
            tiered.push((tier, company.clone(), text_or(row, "want", "0")?));
        }
    }
    // Python handles an empty plan using scored career-ops reports.
    if tiered.is_empty() {
        return None;
    }
    let cs = companies(io)?;
    let mut seen: Vec<String> = Vec::new();
    let mut missing: Vec<(&str, String, String)> = Vec::new();
    for (tier, company, want) in tiered {
        let key = company.to_ascii_lowercase();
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

/// `{**all_steps.get(step, {}), "id": step, ...}`.
fn merged_step(all: &[(Canon, Canon)], step: &str, notes: Canon, srcs: Canon) -> Option<Pairs> {
    let mut out = match get(all, step) {
        None => Vec::new(),
        Some(Canon::Map(fields)) => fields.clone(),
        Some(_) => return None,
    };
    let s = |text: &str| Canon::Str(text.to_owned());
    careerbrew_vault::canon::insert(&mut out, s("id"), s(step));
    careerbrew_vault::canon::insert(&mut out, s("company_notes"), notes);
    careerbrew_vault::canon::insert(&mut out, s("company_sources"), srcs);
    Some(out)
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
        lines.push("No sourced loop for this company yet: this is the shared default for the level, built from the steps most sourced companies use (see `careerbrew interview-patterns`). Run the careerbrew-company-research skill to add one.".into());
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

/// True when `settings.yaml` holds a `pro_data_url` that is not empty.
fn pro_data_url_set(ctx: &Ctx, io: &Io) -> Option<bool> {
    let value = io
        .store()
        .read_yaml(
            &ctx.root.join("settings.yaml"),
            Canon::Map(Vec::new()),
            false,
        )
        .ok()?;
    let settings = pairs(value)?;
    Some(get(&settings, "pro_data_url").is_some_and(truthy))
}

fn interview(args: &Parsed, ctx: &Ctx, io: &Io) -> Option<Outcome> {
    let raw = args.text("company")?;
    if !printable(raw) {
        return None;
    }
    let company = raw.trim_matches(' ');
    // An empty name raises ValueError in Python.
    if company.is_empty() {
        return None;
    }
    let level = args.int("level")?;
    let show = args.flag("show");
    let with_sources = !args.flag("no_sources");
    // A set `pro_data_url` adds one link line (issue #306): only Python writes it.
    if pro_data_url_set(ctx, io)? {
        return None;
    }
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
    let text = render(&info, &src, with_sources)?;
    let slug: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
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
// It is served only where the tutor readiness is certain: no tutor card,
// attempt or gap-item file exists, so every item is unseen and
// `tutor.readiness(...)` is 0.0. Any tutor file sends the run to Python, as
// FSRS retrievability is a float this module does not recompute.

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

/// True when no key repeats (Python's dict holds each key once).
fn unique(pairs: &[(Canon, Canon)]) -> bool {
    pairs
        .iter()
        .enumerate()
        .all(|(i, (key, _))| !pairs[..i].iter().any(|(have, _)| have == key))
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

/// `format(x, ".0%")` for a finite value in `0..1e9`: `x * 100` in binary,
/// then rounded half to even on its exact value, as Python formats it.
fn pct(x: f64) -> Option<String> {
    if !x.is_finite() || !(0.0..1e9).contains(&x) {
        return None;
    }
    let p = x * 100.0;
    let floor = p.floor();
    let rest = p - floor;
    let n = if rest > 0.5 || (rest == 0.5 && floor % 2.0 != 0.0) {
        floor + 1.0
    } else {
        floor
    };
    Some(format!("{}%", n as u64))
}

/// A stored score as a number: an int Python formats as a float, or a float.
fn score_of(value: &Canon) -> Option<(f64, J)> {
    match value {
        Canon::Int(n) => {
            let n: i64 = n.to_string().parse().ok()?;
            if !(0..1_000_000).contains(&n) {
                return None;
            }
            Some((n as f64, J::Int(n.to_string())))
        }
        Canon::Float(f) => {
            pct(*f)?;
            float_repr(*f)?;
            Some((*f, J::Float(*f)))
        }
        _ => None,
    }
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
        let Canon::Map(items) = careerbrew_vault::json_yaml::json_read(&text).ok()? else {
            return None;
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
        if !yes.is_ascii() {
            return None;
        }
        for part in yes.split(',') {
            let id = part.trim_matches(PY_ASCII_SPACE);
            if !id.is_empty() {
                set_answer(&mut out, id, true);
            }
        }
    }
    Some(out)
}

/// `interview.loop_for(company, seniority)`: the company name, whether its
/// loop is known, and the merged steps.
fn loop_for(io: &Io, company: &str, level: i64) -> Option<(String, bool, Vec<Pairs>)> {
    let cs = companies(io)?;
    let steps_file = yaml_map(io, &knowledge().join("interview").join("steps.yaml"))?;
    let all = match get(&steps_file, "steps") {
        None => Vec::new(),
        Some(Canon::Map(all)) => all.clone(),
        Some(_) => return None,
    };
    let empty = || Canon::Str(String::new());
    match find_company(&cs, company)? {
        Some(c) => {
            let mut steps = Vec::new();
            for (step, s) in loop_steps(c)? {
                let notes = get(s, "notes").cloned().unwrap_or_else(empty);
                let srcs = get(s, "sources")
                    .cloned()
                    .unwrap_or(Canon::List(Vec::new()));
                steps.push(merged_step(&all, &step, notes, srcs)?);
            }
            let name = match get(c, "name") {
                None => company.to_owned(),
                Some(Canon::Str(name)) => name.clone(),
                Some(_) => return None,
            };
            Some((name, true, steps))
        }
        None => {
            let pt = patterns(io)?;
            let steps = default_loop(&pt, level)
                .iter()
                .map(|id| merged_step(&all, id, empty(), Canon::List(Vec::new())))
                .collect::<Option<Vec<_>>>()?;
            Some((company.to_owned(), false, steps))
        }
    }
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

/// `prep.history_path(company)`'s slug for printable ASCII.
fn prep_slug(company: &str) -> String {
    let slug: String = company
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let slug = slug.trim_matches('-');
    if slug.is_empty() {
        "company".to_owned()
    } else {
        slug.to_owned()
    }
}

/// Guard the native tutor reader's permissive defaults for plugin items.
/// Python needs both keys before it can calculate mastery.
fn plugin_tutor_knowledge() -> Option<Vec<(String, PathBuf)>> {
    let plugins = careerbrew_setup::redaction::installed()?;
    let resources = careerbrew_setup::redaction::plugin_resources(&plugins, "knowledge")?;
    for (_, path) in &resources {
        if !matches!(
            path.extension().and_then(|ext| ext.to_str()),
            Some("yaml" | "yml")
        ) {
            continue;
        }
        let data = careerbrew_tutor::read_yaml_abs(path, serde_json::json!({})).ok()?;
        if data.is_null() {
            continue;
        }
        if let Some(items) = data.as_object()?.get("items") {
            for item in items.as_array()? {
                item.get("id")?.as_str()?;
                item.get("topic")?.as_str()?;
            }
        }
    }
    Some(resources)
}

/// `prep check` without the terminal prompts (`--yes`, `--answers`, or a
/// run whose stdin is not a terminal).
fn prep_check(args: &Parsed, ctx: &Ctx, io: &Io, terms: &[String]) -> Option<Outcome> {
    use std::io::IsTerminal;
    let raw = args.text("company")?;
    if !printable(raw) {
        return None;
    }
    let company = raw.trim_matches(' ');
    // An empty name raises ValueError in Python.
    if company.is_empty() {
        return None;
    }
    plugin_tutor_knowledge()?;
    let level = args.int("level")?;
    let top = args.int("top")?;
    let json = args.flag("json");
    if io.store().encryption_enabled() {
        return None;
    }
    let mut answers = load_answers(args)?;
    // `sys.stdin` is None when descriptor 0 is closed; a terminal with no
    // answers asks each item with `input()`. Both stay Python.
    if !Path::new("/dev/fd/0").exists()
        || std::io::stdin().is_terminal() && !json && answers.is_empty()
    {
        return None;
    }
    let (name, known, steps) = loop_for(io, company, level)?;
    let folded = ascii_fold(&name)?;
    let stale_path = io.sub(&["prep", "stale.json"])?;
    let marks = pairs(io.read_json(&stale_path)?)?;
    if !unique(&marks) {
        return None;
    }
    let mark = marks
        .iter()
        .find(|(key, _)| matches!(key, Canon::Str(k) if *k == folded))
        .map(|(_, value)| value);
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
    for st in &steps {
        let Some(Canon::Str(sid)) = get(st, "id") else {
            return None;
        };
        if let Some((_, topic)) = STEP_TOPICS.iter().find(|(id, _)| id == sid) {
            let is_blank = match blank {
                Some(b) => b,
                None => *blank.insert(tutor_blank(io)?),
            };
            if !is_blank {
                return None;
            }
            items.push(PrepItem {
                id: format!("{sid}:readiness"),
                text: format!("Drill readiness on {topic} is at least 70% (now 0%)"),
                weight: 3,
                step: sid.clone(),
                auto: true,
                action: format!(
                    "Run `careerbrew drill session` focused on {topic} until readiness reaches 70%."
                ),
                done: false,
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
    let mut items = grouped;
    // Refuse before writing so Python can print the full list of valid answers.
    if answers
        .iter()
        .any(|(id, _)| !items.iter().any(|it| !it.auto && it.id == *id))
    {
        return None;
    }
    let slug = prep_slug(&name);
    if slug == "stale" {
        return None;
    }
    let hist_path = io.sub(&["prep", &format!("{slug}.json")])?;
    let stored = io.read_json(&hist_path)?;
    let s = |text: &str| Canon::Str(text.to_owned());
    let mut hist = if truthy(&stored) {
        match stored {
            Canon::Map(fields) if unique(&fields) => fields,
            _ => return None,
        }
    } else {
        vec![(s("runs"), Canon::List(Vec::new()))]
    };
    let Some(Canon::List(mut runs)) = get(&hist, "runs").cloned() else {
        return None;
    };
    let last: Pairs = match runs.last() {
        None => Vec::new(),
        Some(Canon::Map(row)) => match get(row, "answers") {
            Some(Canon::Map(last)) if unique(last) => last.clone(),
            _ => return None,
        },
        Some(_) => return None,
    };
    for it in items.iter_mut().filter(|it| !it.auto) {
        let done = match answer(&answers, &it.id) {
            Some(done) => done,
            None => get(&last, &it.id).is_some_and(truthy),
        };
        it.done = done;
        set_answer(&mut answers, &it.id, done);
    }
    let total: i64 = items.iter().map(|it| it.weight).sum();
    let got: i64 = items.iter().filter(|it| it.done).map(|it| it.weight).sum();
    let score = round3(got as usize, total.max(1) as usize)?;
    let mut gaps: Vec<&PrepItem> = items.iter().filter(|it| !it.done).collect();
    gaps.sort_by_key(|item| (item.id != "company:changed", std::cmp::Reverse(item.weight)));
    let mut new_marks = None;
    if answer(&answers, "company:changed") == Some(true) {
        if let Some(at) = marks
            .iter()
            .position(|(key, _)| matches!(key, Canon::Str(k) if *k == folded))
        {
            if marks[at].1 != Canon::Null {
                let mut kept = marks.clone();
                kept.remove(at);
                new_marks = Some(kept);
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Each line with the `_heading(line).group(1).strip()` Python 3.12
    /// printed for it (None: no `_HEADS` kind matches).
    #[test]
    fn headings_read_the_company_python_reads() {
        let cases: &[(&str, Option<&str>)] = &[
            ("# Evaluation: Acme — Staff Engineer", Some("Acme")),
            ("# Acme -- Staff", Some("Acme")),
            ("# Acme - Staff - Platform", Some("Acme")),
            ("# Acme — Staff Engineer - Platform", Some("Acme")),
            ("#   — x", Some("")),
            ("#    — x", Some("")),
            ("# A:B — C", Some("B")),
            ("# Evaluation: Acme—Role", None),
            ("# Acme —  ", Some("Acme")),
            ("# Acme —   ", Some("Acme")),
            ("#Acme — Role", None),
            ("# Evaluation: — Role x", Some("Evaluation:")),
            ("# a: b: c — d", Some("b: c")),
            ("# x:   — y", Some("")),
            ("#\tAcme\t–\tRole", Some("Acme")),
            ("# Acme Inc. -- Role -- Team", Some("Acme Inc.")),
            ("## Acme — Role", None),
            ("# Evaluation:  Acme  —  Role  ", Some("Acme")),
            ("# :  — y", Some("")),
            ("# Evaluation: Acme -  Role", Some("Acme")),
        ];
        for (line, want) in cases {
            let chars: Vec<char> = line.chars().collect();
            assert_eq!(heading(&chars).map(|h| h.0).as_deref(), *want, "{line:?}");
        }
    }

    #[test]
    fn report_ids_drop_padding_like_python() {
        for (value, want) in [
            (" 007 ", Some("7")),
            ("#12", Some("12")),
            ("000", Some("0")),
            ("ab", Some("ab")),
            (" #7", Some("7")),
            ("", Some("")),
            ("7'", None),
            ("٣", None),
        ] {
            assert_eq!(report_id(value).as_deref(), want, "{value:?}");
        }
        assert!(report_text("# A — B\n\tx\n") && !report_text("# A — B\r\n"));
        assert!(!report_text("a\u{a0}b") && !report_text("a\u{1c}b") && !report_text("a\u{2028}"));
    }

    #[test]
    fn plain_words_are_only_the_unquoted_ones() {
        assert!(plain_word("Shipped thing") && plain_word("design") && plain_word("a1"));
        for text in [
            "", "yes", "Off", "1a", "a:b", "a  b", " a", "a ", "naïve", "a-b",
        ] {
            assert!(!plain_word(text), "{text:?}");
        }
    }
}
