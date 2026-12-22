//! Native CLI handler owned by `rust-28e3` (see `steps/mod.rs`):
//! `metrics weekly`, with and without `--dry-run`.
//!
//! Python's `cmd_metrics_weekly` (`src/careerbrew/cli.py`),
//! `metrics_share.collect` and `review.run` (`src/careerbrew/review.py`) are
//! the reference. A run measures the outcome metrics in `config/goals.yaml`
//! from job, tutor, interview, evidence and day data, appends one row to
//! `review.jsonl` (sealed when encryption is on), creates the random
//! machine id in `metrics-share.json` on the first run, and prints the
//! numbers-only payload (or writes it to the metrics folder when sharing is
//! on and `--dry-run` is not given).
//!
//! The handler refuses (exit 64, Python serves the run) when:
//! - a redaction input exists, an installed plugin exists, or the machine
//!   role is `corporate` (plugin resources, policies and readiness rows);
//! - the strategy names dream or target companies (`interview.find_company`
//!   reads the research files), or `tutor/gap-items.yaml` exists;
//! - the data folder holds career-ops data (`score_separation` runs Node);
//! - a value Python reads another way, or where Python raises: a stamp
//!   that is not one of the plain ISO forms below, a naive stamp Python
//!   compares with an aware one, a bool or non-finite number, a row that
//!   is not a map, a missing key Python indexes, a YAML date, a non-ASCII
//!   company name (`strategy.company_key` casefolds it);
//! - `metrics-share.json` exists without a machine id, or a setting
//!   (`metrics_share`, `higher_is_better`) is not a bool;
//! - the clock lands in a daylight-saving gap, or the output folder is in
//!   the data root, or is not a plain absolute path.
use careerbrew_career::career_ops::company_key;
use super::Ctx;
use crate::args::Parsed;
use crate::Outcome;
use careerbrew_vault::canon::Canon;
use careerbrew_vault::store::Store;
use careerbrew_vault::transfer::Context;
use chrono::{DateTime, Datelike, Duration, FixedOffset, NaiveDate, NaiveDateTime, TimeZone};
use std::path::{Path, PathBuf};

/// The route keys this module serves. Each one must be routed `native` in
/// `config/native-routes.txt` and have a parity case in
/// `crates/cbcli/tests/step_rust28e3.rs`.
pub const COMMANDS: &[&str] = &["metrics.weekly"];

/// This module's entry in `super::STEPS`, collected by `build.rs`.
pub const STEP: super::Step = super::Step {
    id: "rust-28e3",
    commands: COMMANDS,
    run,
};

/// `tutor.engine.CORE_TOPICS`.
const CORE_TOPICS: &[&str] = &["data structures", "system design", "behavioral"];

/// Runs one of `COMMANDS`; None refuses (exit 64) and Python runs it.
pub fn run(name: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    // Redaction inputs are read below (`redaction_terms`): the only
    // redacted line is the closing note, served when no term matches it.
    if !ctx.root.is_absolute() {
        return None;
    }
    match name {
        "metrics.weekly" => weekly(args, ctx),
        _ => None,
    }
}

type Pairs = Vec<(Canon, Canon)>;

/// A Python number: an int and a float print differently.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Num {
    Int(i64),
    Float(f64),
}

impl Num {
    fn f(self) -> f64 {
        match self {
            Num::Int(n) => n as f64,
            Num::Float(x) => x,
        }
    }

    fn text(self) -> String {
        match self {
            Num::Int(n) => n.to_string(),
            Num::Float(x) => careerbrew_reports::py_repr(x),
        }
    }

    fn canon(self) -> Canon {
        match self {
            Num::Int(n) => Canon::Int(n.into()),
            Num::Float(x) => Canon::Float(x),
        }
    }
}

fn round(x: f64, digits: i32) -> f64 {
    careerbrew_projects::python_round(x, digits)
}

/// Python 3.12 `sum` over ints and floats: exact ints until the first
/// float, then Neumaier-compensated floats.
fn py_sum(values: &[Num]) -> Num {
    let mut int: i64 = 0;
    let mut rest = values.iter();
    let mut first_float = None;
    for value in rest.by_ref() {
        match value {
            Num::Int(n) => int += n,
            Num::Float(x) => {
                first_float = Some(*x);
                break;
            }
        }
    }
    let Some(first) = first_float else {
        return Num::Int(int);
    };
    let mut total = int as f64;
    let mut c = 0.0_f64;
    for x in std::iter::once(first).chain(rest.map(|v| v.f())) {
        let t = total + x;
        if total.abs() >= x.abs() {
            c += (total - t) + x;
        } else {
            c += (x - t) + total;
        }
        total = t;
    }
    if c != 0.0 && c.is_finite() {
        total += c;
    }
    Num::Float(total)
}

fn vault_context() -> Option<Context> {
    if std::env::var("HOME").map_or(true, |home| home.is_empty()) {
        return None;
    }
    if let Ok(key) = std::env::var("CAREERBREW_KEY_FILE") {
        if key.starts_with('~') && key != "~" && !key.starts_with("~/") {
            return None;
        }
    }
    Context::from_env().ok()
}

/// The repo whose `config/goals.yaml` and `.metrics/events.jsonl` Python
/// reads (`paths.REPO_ROOT`).
fn repo_root() -> Option<PathBuf> {
    match std::env::var("CAREERBREW_NATIVE_REPO") {
        Ok(repo) if repo.starts_with('/') => Some(PathBuf::from(repo)),
        Ok(_) => None,
        Err(_) => Some(PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))),
    }
}

fn plain_map(value: &Canon) -> Option<&Pairs> {
    match value {
        Canon::Map(pairs)
            if pairs.iter().enumerate().all(|(i, (key, _))| {
                matches!(key, Canon::Str(_)) && pairs[..i].iter().all(|(other, _)| other != key)
            }) =>
        {
            Some(pairs)
        }
        _ => None,
    }
}

fn get<'a>(pairs: &'a Pairs, key: &str) -> Option<&'a Canon> {
    pairs
        .iter()
        .find(|(k, _)| matches!(k, Canon::Str(k) if k == key))
        .map(|(_, v)| v)
}

fn str_of<'a>(pairs: &'a Pairs, key: &str) -> Option<&'a str> {
    match get(pairs, key)? {
        Canon::Str(text) => Some(text),
        _ => None,
    }
}

fn small_int(value: &Canon) -> Option<i64> {
    let Canon::Int(n) = value else {
        return None;
    };
    let n: i64 = n.to_string().parse().ok()?;
    (n.abs() < (1_i64 << 53)).then_some(n)
}

/// A finite int or float; Err for a bool, a big int or a non-finite float
/// (refused), Ok(None) for anything else.
fn number(value: &Canon) -> Result<Option<Num>, ()> {
    match value {
        Canon::Bool(_) => Err(()),
        Canon::Int(_) => small_int(value).map(|n| Some(Num::Int(n))).ok_or(()),
        Canon::Float(x) if x.is_finite() => Ok(Some(Num::Float(*x))),
        Canon::Float(_) => Err(()),
        _ => Ok(None),
    }
}

/// A number or a refusal.
fn need_number(value: Option<&Canon>) -> Option<Num> {
    number(value?).ok()?
}

/// A stamp as `datetime.fromisoformat` reads it.
#[derive(Clone, Copy)]
enum Iso {
    Aware(DateTime<FixedOffset>),
    Naive(NaiveDateTime),
}

/// Python 3.12 `datetime.fromisoformat` for the plain forms served:
/// `YYYY-MM-DD`, then `T` or a space, `HH:MM[:SS[.fff|.ffffff]]`, then no
/// offset, `Z` or `+HH:MM`. Ok(None) where Python raises (empty text);
/// Err for any other text (refused: Python may read it another way).
fn iso(text: &str) -> Result<Option<Iso>, ()> {
    if text.is_empty() {
        return Ok(None);
    }
    if !text.is_ascii() || text.len() < 10 {
        return Err(());
    }
    let (date, rest) = text.split_at(10);
    let b = date.as_bytes();
    if !(b[4] == b'-'
        && b[7] == b'-'
        && date
            .bytes()
            .enumerate()
            .all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit()))
    {
        return Err(());
    }
    let day = NaiveDate::parse_from_str(date, "%Y-%m-%d").map_err(|_| ())?;
    if rest.is_empty() {
        return Ok(Some(Iso::Naive(day.and_hms_opt(0, 0, 0).ok_or(())?)));
    }
    let rest = rest
        .strip_prefix('T')
        .or_else(|| rest.strip_prefix(' '))
        .ok_or(())?;
    let (clock, offset) = if let Some(clock) = rest.strip_suffix('Z') {
        (clock, Some(0))
    } else if rest.len() > 6 && matches!(rest.as_bytes()[rest.len() - 6], b'+' | b'-') {
        let (clock, tail) = rest.split_at(rest.len() - 6);
        let t = tail.as_bytes();
        if !(t[3] == b':' && [1, 2, 4, 5].iter().all(|&i| t[i].is_ascii_digit())) {
            return Err(());
        }
        let hours: i32 = tail[1..3].parse().map_err(|_| ())?;
        let minutes: i32 = tail[4..6].parse().map_err(|_| ())?;
        if hours > 23 || minutes > 59 {
            return Err(());
        }
        let secs = hours * 3600 + minutes * 60;
        (clock, Some(if t[0] == b'-' { -secs } else { secs }))
    } else {
        (rest, None)
    };
    let digits = |part: &str, n: usize| part.len() == n && part.bytes().all(|c| c.is_ascii_digit());
    let (main, frac) = match clock.split_once('.') {
        Some((main, frac)) if digits(frac, 3) || digits(frac, 6) => (main, frac),
        Some(_) => return Err(()),
        None => (clock, ""),
    };
    let parts: Vec<&str> = main.split(':').collect();
    if !(parts.len() == 2 || parts.len() == 3) || !parts.iter().all(|p| digits(p, 2)) {
        return Err(());
    }
    if parts.len() == 2 && !frac.is_empty() {
        return Err(());
    }
    let hour: u32 = parts[0].parse().map_err(|_| ())?;
    let minute: u32 = parts[1].parse().map_err(|_| ())?;
    let second: u32 = parts.get(2).map_or(Ok(0), |p| p.parse()).map_err(|_| ())?;
    let micro: u32 = if frac.is_empty() {
        0
    } else {
        format!("{frac:0<6}").parse().map_err(|_| ())?
    };
    let naive = day
        .and_hms_micro_opt(hour, minute, second, micro)
        .ok_or(())?;
    Ok(Some(match offset {
        None => Iso::Naive(naive),
        Some(secs) => {
            let zone = FixedOffset::east_opt(secs).ok_or(())?;
            Iso::Aware(zone.from_local_datetime(&naive).single().ok_or(())?)
        }
    }))
}

/// `datetime.fromisoformat(text)` that must be aware (Python compares it
/// with an aware clock); None refuses.
fn aware(text: &str) -> Option<DateTime<FixedOffset>> {
    match iso(text) {
        Ok(Some(Iso::Aware(at))) => Some(at),
        _ => None,
    }
}

/// `review._iso`: a naive stamp is UTC; Ok(None) for empty text; Err
/// refuses (Python's email-date fallback may read it).
fn story_iso(text: &str) -> Result<Option<DateTime<FixedOffset>>, ()> {
    match iso(text)? {
        None => Ok(None),
        Some(Iso::Aware(at)) => Ok(Some(at)),
        Some(Iso::Naive(naive)) => Ok(Some(naive.and_utc().fixed_offset())),
    }
}

/// The run clock: `calendar.now()`, an aware time whose zone is either a
/// fixed offset (a pinned offset) or the owner's zone.
struct Clock {
    at: DateTime<FixedOffset>,
    zone: Option<chrono_tz::Tz>,
    local: chrono_tz::Tz,
}

impl Clock {
    fn now(root: &Path) -> Option<Clock> {
        let local = careerbrew_tutor::local_zone(root);
        match std::env::var("CAREERBREW_NOW") {
            Ok(pinned) if !pinned.is_empty() => match iso(&pinned) {
                Ok(Some(Iso::Aware(at))) => Some(Clock {
                    at,
                    zone: None,
                    local,
                }),
                Ok(Some(Iso::Naive(naive))) => Some(Clock {
                    at: local.from_local_datetime(&naive).single()?.fixed_offset(),
                    zone: Some(local),
                    local,
                }),
                _ => None,
            },
            _ => Some(Clock {
                at: chrono::Utc::now().with_timezone(&local).fixed_offset(),
                zone: Some(local),
                local,
            }),
        }
    }

    /// `at - timedelta(days=n)`: wall-clock arithmetic in the clock's zone.
    fn minus_days(&self, days: i64) -> Option<DateTime<FixedOffset>> {
        match self.zone {
            None => Some(self.at - Duration::days(days)),
            Some(zone) => {
                let wall = self.at.naive_local() - Duration::days(days);
                Some(zone.from_local_datetime(&wall).earliest()?.fixed_offset())
            }
        }
    }

    fn date(&self) -> NaiveDate {
        self.at.date_naive()
    }

    /// `metrics_share._local_day`: Ok(None) where Python's parse fails.
    fn local_day(&self, text: &str) -> Result<Option<NaiveDate>, ()> {
        let text = text.replace('Z', "+00:00");
        Ok(match iso(&text)? {
            None => None,
            Some(Iso::Aware(at)) => Some(at.with_timezone(&self.local).date_naive()),
            Some(Iso::Naive(naive)) => Some(naive.date()),
        })
    }

    /// The local day that `story_metrics` in `review` stamps: an ISO date or "".
    fn story_day(&self, text: &str) -> Option<String> {
        Some(match story_iso(text).ok()? {
            None => String::new(),
            Some(at) => at.with_timezone(&self.local).date_naive().to_string(),
        })
    }
}

struct Reader<'a> {
    store: Store<'a>,
    root: PathBuf,
}

impl Reader<'_> {
    fn path(&self, rel: &str) -> PathBuf {
        self.root.join(rel)
    }

    fn json(&self, path: &Path, default: Canon) -> Option<Canon> {
        self.store.read_json(path, default, true).ok()
    }

    fn yaml(&self, path: &Path) -> Option<Canon> {
        self.store
            .read_yaml(path, Canon::Map(Vec::new()), true)
            .ok()
    }

    /// Every row must be a map (Python calls `.get` on it).
    fn rows(&self, path: &Path) -> Option<Vec<Pairs>> {
        self.store
            .read_jsonl(path, true)
            .ok()?
            .iter()
            .map(|row| plain_map(row).cloned())
            .collect()
    }
}

/// `x or default` for a JSON or YAML document.
fn or_empty_map(value: Canon) -> Option<Pairs> {
    match value {
        Canon::Null => Some(Vec::new()),
        Canon::Map(ref pairs) if pairs.is_empty() => Some(Vec::new()),
        other => plain_map(&other).cloned(),
    }
}

/// `review.measure(at)`: every metric in measure order, None for no data.
fn measure(r: &Reader, clock: &Clock, repo: &Path) -> Option<Vec<(&'static str, Option<Num>)>> {
    let root = &r.root;
    let at = clock.at;
    let mut out: Vec<(&'static str, Option<Num>)> = Vec::new();
    // `career_ops.score_separation(career_ops.calibrate())` runs Node on
    // career-ops data, so a data folder that holds it goes to Python; with
    // no career-ops folder the value is None (no data).
    if r.path("career-ops").exists() {
        return None;
    }
    out.push(("score_separation", None));

    if r.path("tutor/gap-items.yaml").exists() {
        return None;
    }
    let attempts = r.rows(&r.path("tutor/attempts.jsonl"))?;
    for attempt in &attempts {
        str_of(attempt, "item")?;
        need_number(get(attempt, "score"))?;
    }
    // Check every stamp and rating before readiness runs, so a refusal
    // comes before any work the tutor engine does.
    let reviews = r.rows(&r.path("tutor/card-reviews.jsonl"))?;
    for row in attempts.iter().chain(&reviews) {
        aware(str_of(row, "at")?)?;
        get(row, "rating")?;
    }
    let readiness = if attempts.is_empty() {
        None
    } else {
        let settings = or_empty_map(r.yaml(&r.path("settings.yaml"))?)?;
        if get(&settings, "target_level").is_some() || get(&settings, "selected_team").is_some() {
            return None;
        }
        let topics: Vec<String> = CORE_TOPICS.iter().map(|t| (*t).to_owned()).collect();
        Some(Num::Float(
            careerbrew_tutor::engine::readiness(root, repo, &[], &[], &topics, at).ok()?,
        ))
    };
    out.push(("readiness", readiness));

    let since = clock.minus_days(30)?;
    let mut recent = 0_i64;
    let mut kept = 0_i64;
    for row in attempts.iter().chain(&reviews) {
        if aware(str_of(row, "at")?)? >= since {
            recent += 1;
            if get(row, "rating")? != &Canon::Str("again".into()) {
                kept += 1;
            }
        }
    }
    out.push((
        "retention",
        (recent > 0).then(|| Num::Float(round(kept as f64 / recent as f64, 3))),
    ));

    let applications = r.rows(&r.path("jobs/applications.jsonl"))?;
    out.push(("practice_pass_rate", practice_pass_rate(&applications)?));

    let metric_rows = r.rows(&r.path("metrics.jsonl"))?;
    let of = |name: &str| {
        metric_rows
            .iter()
            .filter(|row| matches!(get(row, "metric"), Some(Canon::Str(m)) if m == name))
            .collect::<Vec<_>>()
    };
    let promo = of("promo_coverage");
    let mut promo_values = Vec::new();
    let six = clock.minus_days(6)?;
    let mut week_ago = None;
    for row in &promo {
        let value = need_number(get(row, "value"))?;
        promo_values.push(value);
        if aware(str_of(row, "at")?)? <= six {
            week_ago = Some(value);
        }
    }
    let last = promo_values.last().copied();
    out.push(("promo_coverage", last));
    out.push((
        "gap_closure",
        match (last, week_ago) {
            (Some(Num::Int(a)), Some(Num::Int(b))) => Some(Num::Int(a - b)),
            (Some(a), Some(b)) => Some(Num::Float(round(a.f() - b.f(), 3))),
            _ => None,
        },
    ));
    let mut ratios = Vec::new();
    for row in of("estimate_ratio") {
        if let Some(value) = get(row, "value") {
            match number(value) {
                Err(()) if matches!(value, Canon::Bool(_)) => return None,
                Err(()) => {
                    // A non-finite float is left out, as `math.isfinite` does.
                    if !matches!(value, Canon::Float(_)) {
                        return None;
                    }
                }
                Ok(Some(n)) if n.f() > 0.0 => ratios.push(n),
                Ok(_) => {}
            }
        }
    }
    out.push(("estimate_ratio", median(&mut ratios)));

    let evidence = r.rows(&r.path("work/evidence.jsonl"))?;
    let freshness = if evidence.is_empty() {
        None
    } else {
        let mut latest: Option<DateTime<FixedOffset>> = None;
        for row in &evidence {
            match get(row, "at") {
                None | Some(Canon::Null) => {}
                Some(Canon::Str(text)) if text.is_empty() => {}
                Some(Canon::Str(text)) => {
                    let when = aware(&text.replace('Z', "+00:00"))?;
                    latest = Some(latest.map_or(when, |l| l.max(when)));
                }
                Some(_) => return None,
            }
        }
        let micros = (at - latest?).num_microseconds()?;
        Some(Num::Float(round(micros as f64 / 1e6 / 86400.0, 1)))
    };
    out.push(("evidence_freshness_days", freshness));
    out.extend(story_metrics(r, clock)?);
    Some(out)
}

/// `statistics.median`, then `round(_, 3)`.
fn median(values: &mut [Num]) -> Option<Num> {
    if values.is_empty() {
        return None;
    }
    values.sort_by(|a, b| a.f().total_cmp(&b.f()));
    let n = values.len();
    Some(if n % 2 == 1 {
        match values[n / 2] {
            Num::Int(v) => Num::Int(v),
            Num::Float(v) => Num::Float(round(v, 3)),
        }
    } else {
        Num::Float(round((values[n / 2 - 1].f() + values[n / 2].f()) / 2.0, 3))
    })
}

/// `strategy._interviewed`: a screen or a later stage, or a `rejected` row
/// from the Notion import (issue 835).
fn interviewed(row: &Pairs, stage: &str) -> bool {
    matches!(stage, "screen" | "onsite" | "offer")
        || (stage == "rejected"
            && matches!(get(row, "origin"), Some(Canon::Str(origin)) if origin == "notion"))
}

/// `strategy._sets_tier`: a newer row sets its company's tier when it has
/// one, and a Notion import's `history` row never replaces a tier the owner
/// chose (issue 838).
fn sets_tier(tier: &str, held: &str) -> bool {
    !tier.is_empty() && (tier != "history" || held.is_empty() || held == "history")
}

/// `strategy.pass_rates()["practice"]`, None when no loop. A company
/// rejected or withdrawn before any interview is no loop (issue 835). Rows
/// count in date order, not file order (issue 838), and join by
/// `company_key`, so `Acme` and `acme Inc.` are one company (issue 875).
fn practice_pass_rate(rows: &[Pairs]) -> Option<Option<Num>> {
    let mut dated: Vec<(&str, &Pairs)> = Vec::new();
    for row in rows {
        let at = match get(row, "at") {
            None | Some(Canon::Null) => "",
            Some(Canon::Str(at)) => at.as_str(),
            Some(_) => return None,
        };
        dated.push((at, row));
    }
    dated.sort_by(|a, b| a.0.cmp(b.0)); // stable, like Python's `sorted`
    let mut latest: Vec<(String, String, Vec<String>, bool)> = Vec::new();
    for (_, row) in dated {
        // `strategy.company_key` joins every spelling of a company (issue
        // 875); Python casefolds a non-ASCII name, so that run is refused.
        let company = str_of(row, "company")?;
        if !company.is_ascii() {
            return None;
        }
        let company = company_key(company);
        let stage = str_of(row, "stage")?.to_owned();
        let tier = str_of(row, "tier")?.to_owned();
        let looped = interviewed(row, &stage);
        match latest.iter_mut().find(|(c, _, _, _)| *c == company) {
            Some(slot) => {
                if sets_tier(&tier, &slot.1) {
                    slot.1 = tier;
                }
                slot.2.push(stage);
                slot.3 |= looped;
            }
            None => latest.push((company, tier, vec![stage], looped)),
        }
    }
    let comps: Vec<_> = latest
        .iter()
        .filter(|(_, tier, _, looped)| tier == "practice" && *looped)
        .collect();
    let passed = comps
        .iter()
        .filter(|(_, _, reached, _)| reached.iter().any(|s| s == "onsite" || s == "offer"))
        .count();
    Some((!comps.is_empty()).then(|| Num::Float(round(passed as f64 / comps.len() as f64, 3))))
}

/// The done tasks in `work/tasks.yaml`: id -> its `done_at` local day.
fn done_tasks(r: &Reader, clock: &Clock) -> Option<Vec<(String, String)>> {
    let data = or_empty_map(r.yaml(&r.path("work/tasks.yaml"))?)?;
    let tasks = match get(&data, "tasks") {
        None => Vec::new(),
        Some(Canon::List(items)) => items.clone(),
        Some(_) => return None,
    };
    let mut out: Vec<(String, String)> = Vec::new();
    for task in &tasks {
        let task = plain_map(task)?;
        match get(task, "status") {
            Some(Canon::Str(status)) if status == "done" => {}
            None | Some(Canon::Str(_) | Canon::Null) => continue,
            Some(_) => return None,
        }
        let id = str_of(task, "id")?.to_owned();
        let day = match get(task, "done_at") {
            None | Some(Canon::Null) => String::new(),
            Some(Canon::Str(text)) => clock.story_day(text)?,
            Some(_) => return None,
        };
        match out.iter_mut().find(|(other, _)| *other == id) {
            Some(slot) => slot.1 = day,
            None => out.push((id, day)),
        }
    }
    Some(out)
}

fn plan_files(r: &Reader) -> Option<Vec<(String, PathBuf)>> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(r.path("day")) else {
        return Some(out);
    };
    for entry in entries {
        let entry = entry.ok()?;
        let name = entry.file_name().into_string().ok()?;
        if name.starts_with("plan-") && name.ends_with(".json") {
            if !entry.path().is_file() {
                return None;
            }
            let stem = name.strip_suffix(".json")?;
            out.push((stem[5..].to_owned(), entry.path()));
        }
    }
    out.sort_by(|a, b| a.1.cmp(&b.1));
    Some(out)
}

/// `review.story_metrics(at)`.
fn story_metrics(r: &Reader, clock: &Clock) -> Option<Vec<(&'static str, Option<Num>)>> {
    let at = clock.at;
    let mut out = Vec::new();
    let plan = or_empty_map(r.json(&r.path("jobs/strategy.json"), Canon::Map(Vec::new()))?)?;
    let tiers = match get(&plan, "tiers") {
        None | Some(Canon::Null) => Vec::new(),
        Some(value) => or_empty_map(value.clone())?,
    };
    for tier in ["dream", "target"] {
        match get(&tiers, tier) {
            None => {}
            Some(Canon::List(items)) if items.is_empty() => {}
            Some(_) => return None,
        }
    }
    out.push(("loops_sourced", None));

    let mut scores = Vec::new();
    if let Ok(entries) = std::fs::read_dir(r.path("prep")) {
        let mut files = Vec::new();
        for entry in entries {
            let entry = entry.ok()?;
            let name = entry.file_name().into_string().ok()?;
            if name.ends_with(".json") && !name.starts_with('.') {
                files.push(entry.path());
            }
        }
        files.sort();
        for file in files {
            let data = or_empty_map(r.json(&file, Canon::Map(Vec::new()))?)?;
            let runs = match get(&data, "runs") {
                None | Some(Canon::Null) => continue,
                Some(Canon::List(runs)) => runs.clone(),
                Some(_) => return None,
            };
            let Some(last) = runs.last() else { continue };
            let last = plain_map(last)?;
            let Some(d) = story_iso(str_of(last, "at")?).ok()? else {
                continue;
            };
            if (at - d) <= Duration::days(14) {
                scores.push(need_number(get(last, "score"))?);
            }
        }
    }
    out.push((
        "prep_score",
        (!scores.is_empty())
            .then(|| Num::Float(round(py_sum(&scores).f() / scores.len() as f64, 3))),
    ));

    let mut inbox = r.rows(&r.path("jobs/inbox.jsonl"))?;
    let mut seen = std::collections::HashSet::new();
    inbox.reverse(); // Last copy of a message wins, as in the Python review.
    inbox.retain(|row| match str_of(row, "id") {
        Some(id) if !id.is_empty() => seen.insert(id.to_owned()),
        _ => true,
    });
    let mut apps = Vec::new();
    for row in r.rows(&r.path("jobs/applications.jsonl"))? {
        if let Some(d) = story_iso(str_of(&row, "at")?).ok()? {
            apps.push(d);
        }
    }
    out.push((
        "interview_followup",
        if inbox.is_empty() {
            None
        } else {
            let mut followed = 0_i64;
            for message in &inbox {
                let received = match get(message, "received") {
                    None => "",
                    Some(Canon::Str(text)) => text.as_str(),
                    Some(_) => return None,
                };
                if let Some(d) = story_iso(received).ok()? {
                    if apps.iter().any(|a| d <= *a && *a <= d + Duration::days(2)) {
                        followed += 1;
                    }
                }
            }
            Some(Num::Float(round(followed as f64 / inbox.len() as f64, 3)))
        },
    ));
    out.push(("plugin_setup_minutes", None));

    let mut hist = watch_history(r)?;
    hist.sort_by(|a, b| a.f().total_cmp(&b.f()));
    out.push((
        "watcher_cpu_ms",
        (!hist.is_empty()).then(|| {
            let index = ((0.95 * hist.len() as f64) as usize).min(hist.len() - 1);
            Num::Float(hist[index].f())
        }),
    ));

    let done = done_tasks(r, clock)?;
    let mut suggestions = Vec::new();
    for row in r.rows(&r.path("day/suggestions.jsonl"))? {
        if get(&row, "plugin").is_none() && str_of(&row, "kind") != Some("gate") {
            suggestions.push((
                str_of(&row, "task")?.to_owned(),
                str_of(&row, "at")?.to_owned(),
            ));
        }
    }
    out.push((
        "suggestion_follow_rate",
        if suggestions.is_empty() {
            None
        } else {
            let mut hits = 0_i64;
            for (task, when) in &suggestions {
                let day = clock.story_day(when)?;
                if done.iter().any(|(id, d)| id == task && *d == day) {
                    hits += 1;
                }
            }
            Some(Num::Float(round(hits as f64 / suggestions.len() as f64, 3)))
        },
    ));

    let today = clock.date().to_string();
    let past: Vec<_> = plan_files(r)?
        .into_iter()
        .filter(|(stem, _)| *stem < today)
        .collect();
    out.push((
        "plan_done_rate",
        match past.last() {
            None => None,
            Some((_, path)) => {
                let data = or_empty_map(r.json(path, Canon::Map(Vec::new()))?)?;
                let schedule = match get(&data, "schedule") {
                    None | Some(Canon::Null) => Vec::new(),
                    Some(Canon::List(items)) => items.clone(),
                    Some(_) => return None,
                };
                let mut hits = 0_i64;
                for item in &schedule {
                    let task = str_of(plain_map(item)?, "task")?;
                    if done.iter().any(|(id, _)| id == task) {
                        hits += 1;
                    }
                }
                (!schedule.is_empty())
                    .then(|| Num::Float(round(hits as f64 / schedule.len() as f64, 3)))
            }
        },
    ));
    Some(out)
}

/// `watch.read_state()["cpu_history"]`: every entry must be a number.
fn watch_history(r: &Reader) -> Option<Vec<Num>> {
    let state = r.json(&r.path("day/watch.json"), Canon::Null)?;
    let state = or_empty_map(state)?;
    match get(&state, "version") {
        None => {}
        Some(value) => {
            small_int(value)?;
        }
    }
    match get(&state, "cpu_history") {
        None | Some(Canon::Null) => Some(Vec::new()),
        Some(Canon::List(items)) => items.iter().map(|x| need_number(Some(x))).collect(),
        Some(_) => None,
    }
}

/// `review.goals()`: each metric's merged goal, base order first.
fn goals(r: &Reader, repo: &Path) -> Option<Vec<(String, Pairs)>> {
    let metrics = |doc: Canon| -> Option<Pairs> {
        let doc = or_empty_map(doc)?;
        match get(&doc, "metrics") {
            None => Some(Vec::new()),
            Some(value) => plain_map(value).cloned(),
        }
    };
    let base = metrics(r.yaml(&repo.join("config/goals.yaml"))?)?;
    let mine = metrics(r.yaml(&r.path("goals.yaml"))?)?;
    let mut out: Vec<(String, Pairs)> = Vec::new();
    for (key, _) in base.iter().chain(&mine) {
        let Canon::Str(name) = key else { return None };
        if out.iter().any(|(n, _)| n == name) {
            continue;
        }
        let mut goal: Pairs = Vec::new();
        for source in [&base, &mine] {
            if let Some(value) = get(source, name) {
                for (k, v) in plain_map(value)? {
                    match goal.iter_mut().find(|(other, _)| other == k) {
                        Some(slot) => slot.1 = v.clone(),
                        None => goal.push((k.clone(), v.clone())),
                    }
                }
            }
        }
        out.push((name.clone(), goal));
    }
    Some(out)
}

/// `review.status(value, goal)`.
fn status(value: Option<Num>, goal: &Pairs) -> Option<&'static str> {
    let Some(value) = value else {
        return Some("no-data");
    };
    let higher = match get(goal, "higher_is_better") {
        None => true,
        Some(Canon::Bool(b)) => *b,
        Some(_) => return None,
    };
    let success = need_number(get(goal, "success"))?.f();
    let pivot = need_number(get(goal, "pivot"))?.f();
    let v = value.f();
    let ok = if higher { v >= success } else { v <= success };
    let bad = if higher { v < pivot } else { v > pivot };
    Some(if ok {
        "KEEP"
    } else if bad {
        "PIVOT"
    } else {
        "WATCH"
    })
}

fn sorted_map(mut pairs: Vec<(String, Canon)>) -> Canon {
    pairs.sort_by(|a, b| a.0.cmp(&b.0));
    Canon::Map(pairs.into_iter().map(|(k, v)| (Canon::Str(k), v)).collect())
}

/// `review.run()`: the KEEP share of rows with a value, after appending the
/// review row and emitting `review.run`.
fn review(r: &Reader, clock: &Clock, repo: &Path, effects: bool) -> Option<Option<Num>> {
    let goals = goals(r, repo)?;
    let values = measure(r, clock, repo)?;
    let mut statuses = Vec::new();
    let mut with_value = 0_i64;
    let mut keep = 0_i64;
    let mut pivots = 0_i64;
    for (name, goal) in &goals {
        let value = values.iter().find(|(n, _)| n == name).and_then(|(_, v)| *v);
        let st = status(value, goal)?;
        if value.is_some() {
            with_value += 1;
            keep += i64::from(st == "KEEP");
        }
        pivots += i64::from(st == "PIVOT");
        statuses.push((name.clone(), Canon::Str(st.into())));
    }
    let row = sorted_map(vec![
        (
            "at".into(),
            Canon::Str(clock.at.format("%Y-%m-%dT%H:%M:%S%:z").to_string()),
        ),
        (
            "values".into(),
            sorted_map(
                values
                    .iter()
                    .map(|(n, v)| ((*n).to_owned(), v.map_or(Canon::Null, Num::canon)))
                    .collect(),
            ),
        ),
        ("status".into(), sorted_map(statuses)),
    ]);
    if effects {
        r.store.append_jsonl(&r.path("review.jsonl"), &[row]).ok()?;
        careerbrew_tutor::emit(
            &r.root,
            "review.run",
            vec![
                ("status", Canon::Str("ok".into())),
                ("pivots", Canon::Int(pivots.into())),
            ],
        )
        .ok()?;
    }
    Some((with_value > 0).then(|| Num::Float(round(keep as f64 / with_value as f64, 3))))
}

/// `metrics_share._machine_id()`: Python makes 16 random hex digits.
/// Without effects a missing id reads as a placeholder and nothing is
/// written.
fn machine_id(r: &Reader, effects: bool) -> Option<String> {
    let path = r.path("metrics-share.json");
    if !path.exists() {
        if !effects {
            return Some(String::new());
        }
        let id = careerbrew_day::token_hex16().ok()?[..16].to_owned();
        let data = Canon::Map(vec![(
            Canon::Str("machine_id".into()),
            Canon::Str(id.clone()),
        )]);
        r.store.write_json(&path, &data).ok()?;
        return Some(id);
    }
    let data = or_empty_map(r.json(&path, Canon::Map(Vec::new()))?)?;
    match get(&data, "machine_id") {
        Some(Canon::Str(id)) if !id.is_empty() && id.chars().all(|c| (' '..='~').contains(&c)) => {
            Some(id.clone())
        }
        _ => None,
    }
}

/// `metrics_share.collect()` for this week; the metrics in key order.
/// Without effects it only checks that every input is served: no row, no
/// event, no machine id is written, so a refusal leaves nothing behind.
fn collect(
    r: &Reader,
    clock: &Clock,
    repo: &Path,
    effects: bool,
) -> Option<(String, Vec<(&'static str, Num)>)> {
    let day = clock.date();
    let start = day - Duration::days(i64::from(day.weekday().num_days_from_monday()));
    let end = start + Duration::days(7);
    let in_week = |text: &str| -> Option<Option<NaiveDate>> {
        Some(
            clock
                .local_day(text)
                .ok()?
                .filter(|d| start <= *d && *d < end),
        )
    };
    let stamp = |row: &Pairs, key: &str| -> Option<String> {
        match get(row, key) {
            None => Some(String::new()),
            Some(Canon::Str(text)) => Some(text.clone()),
            Some(_) => None,
        }
    };
    let mut m: Vec<(&'static str, Num)> = Vec::new();
    let mut days: Vec<NaiveDate> = Vec::new();
    for row in r.rows(&r.path("logs/events.jsonl"))? {
        if let Some(d) = in_week(&stamp(&row, "ts")?)? {
            if !days.contains(&d) {
                days.push(d);
            }
        }
    }
    m.push(("sessions", Num::Int(days.len() as i64)));
    if let Some(share) = review(r, clock, repo, effects)? {
        m.push(("keep_share", share));
    }
    let mut coverage = None;
    for row in r.rows(&r.path("metrics.jsonl"))? {
        if matches!(get(&row, "metric"), Some(Canon::Str(m)) if m == "promo_coverage") {
            if let Some(value) = get(&row, "value") {
                if let Some(n) = number(value).ok()? {
                    coverage = Some(n.f());
                }
            }
        }
    }
    if let Some(value) = coverage {
        m.push(("promo_coverage", Num::Float(value)));
    }
    let mut items = 0_i64;
    for row in r.rows(&r.path("work/evidence.jsonl"))? {
        items += i64::from(in_week(&stamp(&row, "at")?)?.is_some());
    }
    m.push(("evidence_items", Num::Int(items)));
    let (lo, hi) = (start.to_string(), end.to_string());
    let plans: Vec<_> = plan_files(r)?
        .into_iter()
        .filter(|(stem, _)| lo <= *stem && *stem < hi)
        .collect();
    m.push(("day_plans", Num::Int(plans.len() as i64)));
    let mut planned: Vec<String> = Vec::new();
    for (_, path) in &plans {
        let data = or_empty_map(r.json(path, Canon::Map(Vec::new()))?)?;
        let schedule = match get(&data, "schedule") {
            None => Vec::new(),
            Some(Canon::List(items)) => items.clone(),
            Some(_) => return None,
        };
        for item in &schedule {
            let task = str_of(plain_map(item)?, "task")?;
            if !(task.starts_with("goal:") || task.starts_with("gate:"))
                && !planned.iter().any(|p| p == task)
            {
                planned.push(task.to_owned());
            }
        }
    }
    if !planned.is_empty() {
        let done = done_tasks(r, clock)?;
        let hits = planned
            .iter()
            .filter(|p| done.iter().any(|(id, _)| id == *p))
            .count();
        m.push((
            "planned_done_share",
            Num::Float(round(hits as f64 / planned.len() as f64, 3)),
        ));
    }
    let mut cpu: Vec<f64> = watch_history(r)?.iter().map(|n| n.f()).collect();
    if !cpu.is_empty() {
        cpu.sort_by(f64::total_cmp);
        let index = ((0.95 * cpu.len() as f64).ceil() as usize).max(1) - 1;
        m.push(("watcher_cpu_p95_ms", Num::Float(cpu[index])));
    }
    let gate = repo.join(".metrics/events.jsonl");
    let mut seconds = Vec::new();
    let mut runs = 0_i64;
    for row in r.rows(&gate)? {
        if !matches!(get(&row, "event"), Some(Canon::Str(e)) if e == "check.step") {
            continue;
        }
        let Some(value) = get(&row, "seconds") else {
            continue;
        };
        let Some(n) = number(value).ok()? else {
            continue;
        };
        if in_week(&stamp(&row, "ts")?)?.is_some() {
            seconds.push(Num::Float(n.f()));
            runs += i64::from(matches!(get(&row, "name"), Some(Canon::Str(n)) if n == "docs"));
        }
    }
    if runs > 0 {
        m.push((
            "gate_seconds_avg",
            Num::Float(round(py_sum(&seconds).f() / runs as f64, 1)),
        ));
    }
    if effects {
        // Python's `paths.sub` makes each folder it names.
        for folder in ["day", "prep", "tutor", "work"] {
            std::fs::create_dir_all(r.path(folder)).ok()?;
        }
    }
    let id = machine_id(r, effects)?;
    m.sort_by(|a, b| a.0.cmp(b.0));
    Some((id, m))
}

/// `json.dumps(payload, indent=1, sort_keys=True)`.
fn payload_text(id: &str, week: &str, metrics: &[(&str, Num)]) -> String {
    let mut out = format!("{{\n \"machine_id\": \"{id}\",\n \"metrics\": {{\n");
    let lines: Vec<String> = metrics
        .iter()
        .map(|(k, v)| format!("  \"{k}\": {}", v.text()))
        .collect();
    out.push_str(&lines.join(",\n"));
    out.push_str(&format!(
        "\n }},\n \"tool\": \"careerbrew\",\n \"version\": \"{}\",\n \"week\": \"{week}\"\n}}",
        crate::events::version()
    ));
    out
}

/// `metrics_share.out_dir()`, None for a form Python may spell otherwise.
fn out_dir() -> Option<String> {
    let dir = match std::env::var("CAREERBREW_METRICS_DIR") {
        Ok(dir) if !dir.is_empty() => {
            if let Some(rest) = dir.strip_prefix("~/") {
                format!("{}/{rest}", std::env::var("HOME").ok()?)
            } else if dir.starts_with('~') {
                return None;
            } else {
                dir
            }
        }
        _ => format!(
            "{}/.local/share/careerbrew/metrics",
            std::env::var("HOME").ok()?
        ),
    };
    let plain = dir.starts_with('/')
        && dir.len() > 1
        && !(dir.contains("//")
            || dir.contains("/./")
            || dir.ends_with("/.")
            || dir.contains("/../")
            || dir.ends_with("/..")
            || dir.ends_with('/'))
        && dir.chars().all(|c| (' '..='~').contains(&c));
    plain.then_some(dir)
}

fn weekly(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let vault = vault_context()?;
    let repo = repo_root()?;
    if !careerbrew_setup::plugins::installed().ok()?.is_empty()
        || careerbrew_setup::machine::role().ok()? == "corporate"
    {
        return None;
    }
    let settings = or_empty_map(
        vault
            .store()
            .read_yaml(
                &ctx.root.join("settings.yaml"),
                Canon::Map(Vec::new()),
                true,
            )
            .ok()?,
    )?;
    let on = match get(&settings, "metrics_share") {
        None => false,
        Some(Canon::Bool(b)) => *b,
        Some(_) => return None,
    };
    let clock = Clock::now(&ctx.root)?;
    let day = clock.date();
    let week = format!("{}-W{:02}", day.iso_week().year(), day.iso_week().week());
    let dry = args.flag("dry_run");
    let target = if dry || !on {
        None
    } else {
        let dir = out_dir()?;
        let root = ctx.root.to_str()?;
        let resolved = std::fs::canonicalize(&ctx.root).ok()?;
        let resolved = resolved.to_str()?;
        let inside = |p: &str| p == root || p.starts_with(&format!("{root}/"));
        let inside_resolved = |p: &str| p == resolved || p.starts_with(&format!("{resolved}/"));
        if inside(&dir) || inside_resolved(&dir) {
            return None;
        }
        if let Ok(real) = std::fs::canonicalize(&dir) {
            if inside_resolved(real.to_str()?) {
                return None;
            }
        }
        Some(dir)
    };
    let name = format!("weekly-{week}.json");
    // The one `say` line goes through `privacy.redact`: served only when
    // no sensitive term matches it.
    let note = match &target {
        Some(dir) => format!("wrote {dir}/{name}"),
        None if on => "dry run: nothing written".to_owned(),
        None => "metrics sharing is off (opt in: careerbrew config set metrics_share true); nothing written".to_owned(),
    };
    let terms = careerbrew_feed::sources::redaction_terms(&ctx.root).ok()?;
    if careerbrew_policy::redact(&note, &terms) != note {
        return None;
    }
    let reader = Reader {
        store: vault.store(),
        root: ctx.root.clone(),
    };
    // A check pass first: a refusal must come before any write.
    collect(&reader, &clock, &repo, false)?;
    let (id, metrics) = collect(&reader, &clock, &repo, true)?;
    let text = payload_text(&id, &week, &metrics);
    let stdout = match target {
        None => format!("{text}\n{note}\n"),
        Some(dir) => {
            // `write()` collects again: a second review row and event.
            let (id, metrics) = collect(&reader, &clock, &repo, true)?;
            let text = payload_text(&id, &week, &metrics);
            std::fs::create_dir_all(&dir).ok()?;
            let parent = std::fs::canonicalize(&dir).ok()?;
            let temporary = parent.join(format!(".metrics-native-{}.tmp", std::process::id()));
            std::fs::write(&temporary, format!("{text}\n")).ok()?;
            if std::fs::rename(&temporary, parent.join(&name)).is_err() {
                let _ = std::fs::remove_file(&temporary);
                return None;
            }
            careerbrew_tutor::emit(
                &ctx.root,
                "metrics.weekly",
                vec![
                    ("status", Canon::Str("ok".into())),
                    ("items", Canon::Int((metrics.len() as i64).into())),
                ],
            )
            .ok()?;
            format!("{note}\n")
        }
    };
    Some(Outcome {
        stdout,
        stderr: String::new(),
        code: 0,
        emit_event: true,
    })
}
