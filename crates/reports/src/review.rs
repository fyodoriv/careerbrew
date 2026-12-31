//! `review.py`: the goals, the KEEP / WATCH / PIVOT status, and the metrics
//! read from the tutor, the card reviews, the evidence and `metrics.jsonl`.
//! `careerbrew metrics weekly` uses it. None means Python has to answer.

// `Err(())` is a refusal: Python reads the value another way.
#![allow(clippy::result_unit_err)]

use crate::charts::{Fmt, Report};
use careerbrew_vault::canon::Canon;
use careerbrew_vault::store::Store;
use careerbrew_vault::transfer::Context;
use chrono::{DateTime, Duration, FixedOffset, NaiveDate, NaiveDateTime, TimeZone};
use std::path::{Path, PathBuf};

/// Each metric with its value, None for no data.
pub type Metrics = Vec<(&'static str, Option<Num>)>;

pub type Pairs = Vec<(Canon, Canon)>;

/// A Python number: an int and a float print differently.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Num {
    Int(i64),
    Float(f64),
}

impl Num {
    pub fn f(self) -> f64 {
        match self {
            Num::Int(n) => n as f64,
            Num::Float(x) => x,
        }
    }

    pub fn text(self) -> String {
        match self {
            Num::Int(n) => n.to_string(),
            Num::Float(x) => crate::py_repr(x),
        }
    }

    pub fn canon(self) -> Canon {
        match self {
            Num::Int(n) => Canon::Int(n.into()),
            Num::Float(x) => Canon::Float(x),
        }
    }
}

pub fn round(x: f64, digits: i32) -> f64 {
    careerbrew_projects::python_round(x, digits)
}

/// Python 3.12 `sum` over ints and floats: exact ints until the first
/// float, then Neumaier-compensated floats.
pub fn py_sum(values: &[Num]) -> Num {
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

pub fn plain_map(value: &Canon) -> Option<&Pairs> {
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

pub fn get<'a>(pairs: &'a Pairs, key: &str) -> Option<&'a Canon> {
    pairs
        .iter()
        .find(|(k, _)| matches!(k, Canon::Str(k) if k == key))
        .map(|(_, v)| v)
}

pub fn str_of<'a>(pairs: &'a Pairs, key: &str) -> Option<&'a str> {
    match get(pairs, key)? {
        Canon::Str(text) => Some(text),
        _ => None,
    }
}

pub fn small_int(value: &Canon) -> Option<i64> {
    let Canon::Int(n) = value else {
        return None;
    };
    let n: i64 = n.to_string().parse().ok()?;
    (n.abs() < (1_i64 << 53)).then_some(n)
}

/// A finite int or float; Err for a bool, a big int or a non-finite float
/// (refused), Ok(None) for anything else.
pub fn number(value: &Canon) -> Result<Option<Num>, ()> {
    match value {
        Canon::Bool(_) => Err(()),
        Canon::Int(_) => small_int(value).map(|n| Some(Num::Int(n))).ok_or(()),
        Canon::Float(x) if x.is_finite() => Ok(Some(Num::Float(*x))),
        Canon::Float(_) => Err(()),
        _ => Ok(None),
    }
}

/// A number or a refusal.
pub fn need_number(value: Option<&Canon>) -> Option<Num> {
    number(value?).ok()?
}

/// A stamp as `datetime.fromisoformat` reads it.
#[derive(Clone, Copy)]
pub enum Iso {
    Aware(DateTime<FixedOffset>),
    Naive(NaiveDateTime),
}

/// `datetime.fromisoformat`. Ok(None) for empty text, where Python raises;
/// Err for any other text Python refuses.
pub fn iso(text: &str) -> Result<Option<Iso>, ()> {
    if text.is_empty() {
        return Ok(None);
    }
    let (naive, offset) = careerbrew_vault::clock::parse(text).map_err(|_| ())?;
    Ok(Some(match offset {
        None => Iso::Naive(naive),
        Some(zone) => Iso::Aware(zone.from_local_datetime(&naive).single().ok_or(())?),
    }))
}

/// `datetime.fromisoformat(text)` that must be aware (Python compares it
/// with an aware clock); None refuses.
pub fn aware(text: &str) -> Option<DateTime<FixedOffset>> {
    match iso(text) {
        Ok(Some(Iso::Aware(at))) => Some(at),
        _ => None,
    }
}

/// `review._iso`: a naive stamp is UTC; Ok(None) for empty text; Err
/// refuses (Python's email-date fallback may read it).
pub fn story_iso(text: &str) -> Result<Option<DateTime<FixedOffset>>, ()> {
    match iso(text)? {
        None => Ok(None),
        Some(Iso::Aware(at)) => Ok(Some(at)),
        Some(Iso::Naive(naive)) => Ok(Some(naive.and_utc().fixed_offset())),
    }
}

/// The run clock: `calendar.now()`, an aware time whose zone is either a
/// fixed offset (a pinned offset) or the owner's zone.
pub struct Clock {
    pub at: DateTime<FixedOffset>,
    zone: Option<chrono_tz::Tz>,
    pub local: chrono_tz::Tz,
}

impl Clock {
    pub fn now(root: &Path) -> Option<Clock> {
        let local = careerbrew_tutor::local_zone(root);
        match careerbrew_vault::clock::text() {
            Some(pinned) => match careerbrew_vault::clock::parse(&pinned).ok()? {
                (naive, Some(offset)) => Some(Clock {
                    at: offset.from_local_datetime(&naive).single()?,
                    zone: None,
                    local,
                }),
                (naive, None) => Some(Clock {
                    at: local.from_local_datetime(&naive).single()?.fixed_offset(),
                    zone: Some(local),
                    local,
                }),
            },
            None => Some(Clock {
                at: chrono::Utc::now().with_timezone(&local).fixed_offset(),
                zone: Some(local),
                local,
            }),
        }
    }

    /// `at - timedelta(days=n)`: wall-clock arithmetic in the clock's zone.
    pub fn minus_days(&self, days: i64) -> Option<DateTime<FixedOffset>> {
        match self.zone {
            None => Some(self.at - Duration::days(days)),
            Some(zone) => {
                let wall = self.at.naive_local() - Duration::days(days);
                // Use the pre-transition offset in a gap, then normalize
                // the instant to the first valid hour with the same minutes.
                let at = careerbrew_career::when::attach(wall, zone);
                Some(at.with_timezone(&zone).fixed_offset())
            }
        }
    }

    pub fn date(&self) -> NaiveDate {
        self.at.date_naive()
    }

    /// `metrics_share._local_day`: Ok(None) where Python's parse fails.
    pub fn local_day(&self, text: &str) -> Result<Option<NaiveDate>, ()> {
        let text = text.replace('Z', "+00:00");
        Ok(match iso(&text)? {
            None => None,
            Some(Iso::Aware(at)) => Some(at.with_timezone(&self.local).date_naive()),
            Some(Iso::Naive(naive)) => Some(naive.date()),
        })
    }

    /// The local day that `story_metrics` in `review` stamps: an ISO date or "".
    pub fn story_day(&self, text: &str) -> Option<String> {
        Some(match story_iso(text).ok()? {
            None => String::new(),
            Some(at) => at.with_timezone(&self.local).date_naive().to_string(),
        })
    }
}

pub struct Reader<'a> {
    pub store: Store<'a>,
    pub root: PathBuf,
}

impl Reader<'_> {
    pub fn path(&self, rel: &str) -> PathBuf {
        self.root.join(rel)
    }

    pub fn json(&self, path: &Path, default: Canon) -> Option<Canon> {
        self.store.read_json(path, default, true).ok()
    }

    pub fn yaml(&self, path: &Path) -> Option<Canon> {
        self.store
            .read_yaml(path, Canon::Map(Vec::new()), true)
            .ok()
    }

    /// Activity logs are plaintext. Keep the same map and splitlines checks
    /// as rows(), without holding all maps during a weekly count.
    pub fn visit_events(
        &self,
        offset: u64,
        mut visit: impl FnMut(&Pairs) -> Option<()>,
    ) -> Option<u64> {
        use careerbrew_policy::text::{splitlines, strip};
        careerbrew_vault::events::visit_lines(&self.path("logs/events.jsonl"), offset, |line| {
            for part in splitlines(line) {
                if !strip(part).is_empty() {
                    let row = careerbrew_vault::json_yaml::json_read(part).ok()?;
                    visit(plain_map(&row)?)?;
                }
            }
            Some(())
        })
    }

    /// Every row must be a map (Python calls `.get` on it).
    pub fn rows(&self, path: &Path) -> Option<Vec<Pairs>> {
        self.store
            .read_jsonl(path, true)
            .ok()?
            .iter()
            .map(|row| plain_map(row).cloned())
            .collect()
    }
}

/// `x or default` for a JSON or YAML document.
pub fn or_empty_map(value: Canon) -> Option<Pairs> {
    match value {
        Canon::Null => Some(Vec::new()),
        Canon::Map(ref pairs) if pairs.is_empty() => Some(Vec::new()),
        other => plain_map(&other).cloned(),
    }
}

/// `statistics.median`, then `round(_, 3)`.
pub fn median(values: &mut [Num]) -> Option<Num> {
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

/// `review.goals()`: each metric's merged goal, base order first.
pub fn goals(r: &Reader, repo: &Path) -> Option<Vec<(String, Pairs)>> {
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

/// Two consecutive regular PIVOT readings hold an Indie bet until a decision.
/// Apply the decision boundary before filtering so undo keeps its original position.
pub fn indie_held_since(id: &str, decided: usize, first: &str, rows: &[Canon]) -> bool {
    use careerbrew_career::stored::truthy;
    let mine = rows.iter().filter_map(|row| match row {
        Canon::Map(fields) if str_of(fields, "bet") == Some(id) => Some(fields),
        _ => None,
    });
    let mut previous = false;
    for row in mine.skip(decided) {
        if get(row, "removed").is_some_and(truthy)
            || get(row, "baseline").is_some_and(truthy)
            || str_of(row, "at").is_some_and(|at| at < first)
        {
            continue;
        }
        let pivot = str_of(row, "status") == Some("PIVOT");
        if previous && pivot {
            return true;
        }
        previous = pivot;
    }
    false
}

/// `review.status(value, goal)`.
pub fn status(value: Option<Num>, goal: &Pairs) -> Option<&'static str> {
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

/// `readiness` and `retention`, from the tutor's attempts and the card reviews.
/// `repo` is the checkout Python reads.
pub fn learning(r: &Reader, vault: &Context, clock: &Clock, repo: &Path) -> Option<Metrics> {
    let root = &r.root;
    let at = clock.at;
    let mut out = Metrics::new();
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
        let topics = careerbrew_tutor::engine::target_topics(&target_level(r, vault)?);
        let plugins = careerbrew_setup::redaction::installed()?;
        let knowledge = careerbrew_setup::redaction::plugin_resources(&plugins, "knowledge")?;
        let ready =
            careerbrew_tutor::engine::readiness(root, repo, &knowledge, &[], &topics, at).ok()?;
        Some(Num::Float(ready))
    };
    out.push(("readiness", readiness));

    let since = clock.minus_days(30)?;
    // Only an answer to a question asked before shows what stayed (#3188).
    let mut answers = Vec::new();
    for (rows, key) in [(&attempts, "item"), (&reviews, "card")] {
        for row in rows.iter() {
            let question = match get(row, key) {
                Some(Canon::Str(question)) => Some((key, question.clone())),
                _ => None,
            };
            answers.push((aware(str_of(row, "at")?)?, question, row));
        }
    }
    answers.sort_by_key(|a| a.0);
    let mut asked = std::collections::HashSet::new();
    let mut recent = 0_i64;
    let mut kept = 0_i64;
    for (answered, question, row) in answers {
        let again = question.is_some_and(|question| !asked.insert(question));
        if again && answered >= since {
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

    Some(out)
}

fn charted(row: &Pairs, key: &str, width: usize) -> Option<String> {
    Some(
        str_of(row, key)?
            .chars()
            .take(width)
            .collect::<String>()
            .replace('T', " "),
    )
}

/// The charts of `review.dashboard` below its two lead blocks: topic
/// mastery, readiness and rubric scores over time, and promotion coverage.
pub fn charts(r: &Reader, clock: &Clock, repo: &Path, page: &mut Report) -> Option<()> {
    let root = &r.root;
    let plugins = careerbrew_setup::redaction::installed()?;
    let knowledge = careerbrew_setup::redaction::plugin_resources(&plugins, "knowledge")?;
    let scores = careerbrew_tutor::engine::mastery(root, repo, &knowledge, &[], clock.at).ok()?;
    let mut bars = careerbrew_tutor::engine::topic_order(root, repo, &knowledge)
        .ok()?
        .into_iter()
        .map(|topic| Some((topic.clone(), scores.get(&topic)?.as_f64()?)))
        .collect::<Option<Vec<_>>>()?;
    bars.sort_by(|a, b| b.1.total_cmp(&a.1));
    let percent = Fmt::parse("{:.0%}")?;
    page.bars(
        "Topic mastery (retrievability \u{d7} last rubric score)",
        &bars,
        1.0,
        percent,
    );
    let series = |file: &str, key: &str, width: usize| {
        r.rows(&r.path(file))?
            .iter()
            .map(|row| Some((charted(row, "at", width)?, need_number(get(row, key))?.f())))
            .collect::<Option<Vec<_>>>()
    };
    page.line(
        "Readiness over time (all topics)",
        &series("tutor/readiness.jsonl", "readiness", 16)?,
        1.0,
        percent,
    );
    page.line(
        "Rubric score per attempt",
        &series("tutor/attempts.jsonl", "score", 16)?,
        1.0,
        percent,
    );
    let mut promo = Vec::new();
    for row in promotion_history(r, &r.rows(&r.path("metrics.jsonl"))?)? {
        let day = str_of(row, "at")?.chars().take(10).collect();
        promo.push((day, need_number(get(row, "value"))?.f()));
    }
    page.line("Promotion coverage over time", &promo, 1.0, percent);
    Some(())
}

/// `config.get("target_level")`: the saved value, then the team layer's.
fn target_level(r: &Reader, vault: &Context) -> Option<String> {
    let settings = or_empty_map(r.yaml(&r.path("settings.yaml"))?)?;
    let layers =
        careerbrew_setup::team_settings::layers(vault, get(&settings, "selected_team"), false)
            .ok()?;
    let layered = layers.get("target_level").map(|(value, _)| value);
    match get(&settings, "target_level").or(layered) {
        // The default level, `senior`, adds no staff topic.
        None => Some("senior".to_owned()),
        Some(Canon::Str(level)) => Some(level.clone()),
        Some(_) => None,
    }
}

/// Python's max raises ValueError without any times. A local time fails
/// against an aware time in max, or against the clock in the subtraction.
pub fn evidence_time_error(r: &Reader, clock: &Clock) -> Option<&'static str> {
    upkeep_before_evidence(r, clock)?;
    let rows = r.rows(&r.path("work/evidence.jsonl"))?;
    let mut error = (!rows.is_empty()).then_some("ValueError");
    for row in &rows {
        match get(row, "at") {
            None => continue,
            Some(Canon::Str(at)) if at.is_empty() => continue,
            Some(Canon::Str(at)) => match iso(&at.replace('Z', "+00:00")).ok()?? {
                Iso::Naive(_) => return Some("TypeError"),
                Iso::Aware(_) => error = None,
            },
            _ => return None,
        }
    }
    error
}

/// Keep the legacy baseline until the first score for the saved target.
/// A later preview or unlabelled row must not replace that target's score.
fn promotion_history<'a>(r: &Reader, rows: &'a [Pairs]) -> Option<Vec<&'a Pairs>> {
    let mut history: Vec<_> = rows
        .iter()
        .filter(|row| str_of(row, "metric") == Some("promo_coverage"))
        .collect();
    let unlabelled = |row: &Pairs| get(row, "ladder").is_none() && get(row, "level").is_none();
    if history.iter().all(|row| unlabelled(row)) {
        return Some(history);
    }
    let saved = or_empty_map(r.yaml(&r.path("settings.yaml"))?)?;
    let mut settings = careerbrew_setup::value::from_canon(&Canon::Map(saved));
    careerbrew_setup::team_settings::under_saved(&r.root, &mut settings).ok()?;
    let ladder = settings["ladder"].as_str().unwrap_or("generic-swe");
    let level = settings["target_level"].as_str().unwrap_or("senior");
    let matches =
        |row: &Pairs| str_of(row, "ladder") == Some(ladder) && str_of(row, "level") == Some(level);
    let mut seen_target = false;
    history.retain(|row| {
        let current = matches(row);
        seen_target |= current;
        current || (!seen_target && unlabelled(row))
    });
    Some(history)
}

/// `promo_coverage`, `gap_closure` and `estimate_ratio`, from `metrics.jsonl`.
fn upkeep_before_evidence(r: &Reader, clock: &Clock) -> Option<Metrics> {
    let mut out = Metrics::new();
    let metric_rows = r.rows(&r.path("metrics.jsonl"))?;
    let of = |name: &str| {
        metric_rows
            .iter()
            .filter(|row| matches!(get(row, "metric"), Some(Canon::Str(m)) if m == name))
            .collect::<Vec<_>>()
    };
    let promo = promotion_history(r, &metric_rows)?;
    let mut last = None;
    let cutoff = clock.minus_days(7)?;
    let mut current = None;
    let mut baseline = None;
    for row in &promo {
        let value = need_number(get(row, "value"))?;
        last = Some(value);
        let at = aware(str_of(row, "at")?)?;
        if at <= clock.at {
            let slot = if at > cutoff {
                &mut current
            } else {
                &mut baseline
            };
            if slot.is_none_or(|(when, _)| at >= when) {
                *slot = Some((at, value));
            }
        }
    }
    out.push(("promo_coverage", last));
    // A weekly change needs observations on both sides of the cutoff.
    let comparable = current
        .zip(baseline)
        .filter(|((end, _), (start, _))| *end - *start <= Duration::days(14));
    out.push((
        "gap_closure",
        comparable.map(|((_, a), (_, b))| match (a, b) {
            (Num::Int(a), Num::Int(b)) => Num::Int(a - b),
            _ => Num::Float(round(a.f() - b.f(), 3)),
        }),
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
    Some(out)
}

/// `promo_coverage`, `gap_closure`, `estimate_ratio` and
/// `evidence_freshness_days`, from `metrics.jsonl` and the evidence log.
pub fn upkeep(r: &Reader, clock: &Clock) -> Option<Metrics> {
    let at = clock.at;
    let mut out = upkeep_before_evidence(r, clock)?;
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
    Some(out)
}

#[cfg(test)]
mod promo_review_tests {
    use super::*;

    fn toronto(stamp: &str) -> Clock {
        let local = chrono_tz::America::Toronto;
        Clock {
            at: aware(stamp).unwrap(),
            zone: Some(local),
            local,
        }
    }

    /// #3133 intentional difference from Python. A preview must not
    /// replace the current target or its baseline.
    #[test]
    fn review_compares_only_the_configured_promotion_target() {
        let dir = tempfile::tempdir().unwrap();
        let r = Reader {
            store: Store::new(dir.path(), false, &|_| unreachable!()),
            root: dir.path().to_owned(),
        };
        std::fs::write(
            r.path("settings.yaml"),
            "ladder: engineering\ntarget_level: senior\n",
        )
        .unwrap();
        std::fs::write(r.path("metrics.jsonl"), r#"{"metric":"promo_coverage","at":"2026-12-01T12:00:00Z","ladder":"engineering","level":"senior","value":0.9}
{"metric":"promo_coverage","at":"2026-12-02T12:00:00Z","ladder":"other","level":"senior","value":0.4}
{"metric":"promo_coverage","at":"2026-12-10T12:00:00Z","ladder":"engineering","level":"senior","value":0.9}
{"metric":"promo_coverage","at":"2026-12-10T13:00:00Z","ladder":"engineering","level":"staff","value":0.3}
"#).unwrap();
        let metrics = upkeep(&r, &toronto("2026-12-10T10:00:00-05:00")).unwrap();
        assert_eq!(metrics[0], ("promo_coverage", Some(Num::Float(0.9))));
        assert_eq!(metrics[1], ("gap_closure", Some(Num::Float(0.0))));
    }

    #[test]
    fn first_labelled_score_keeps_the_legacy_baseline() {
        let dir = tempfile::tempdir().unwrap();
        let r = Reader {
            store: Store::new(dir.path(), false, &|_| unreachable!()),
            root: dir.path().to_owned(),
        };
        std::fs::write(r.path("metrics.jsonl"), r#"{"metric":"promo_coverage","at":"2026-12-01T12:00:00Z","value":0.7}
{"metric":"promo_coverage","at":"2026-12-10T12:00:00Z","ladder":"generic-swe","level":"senior","value":0.9}
{"metric":"promo_coverage","at":"2026-12-10T13:00:00Z","value":0.1}
"#).unwrap();
        let metrics = upkeep(&r, &toronto("2026-12-10T10:00:00-05:00")).unwrap();
        assert_eq!(metrics[0], ("promo_coverage", Some(Num::Float(0.9))));
        assert_eq!(metrics[1], ("gap_closure", Some(Num::Float(0.2))));
    }

    /// #3133 Keep Python's cutoff instant but show a valid local hour.
    #[test]
    fn review_resolves_the_missing_hour_six_days_ago() {
        let clock = toronto("2027-03-20T02:30:00-04:00");
        assert_eq!(
            clock.minus_days(6).unwrap().to_rfc3339(),
            "2027-03-14T03:30:00-04:00"
        );
    }
}
