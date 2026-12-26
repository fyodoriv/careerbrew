//! The Dashboard blocks that need no day planner (#1256): `GET
//! /api/focus/quarter`, `year`, `company` and `stale`, as `work/focus.py`
//! `Build.block` answers them.
//!
//! The ladder maths is `careerbrew_career::promo`. A view returns None for
//! any input it does not read as Python does, and the front then forwards the
//! request. Every input is checked before the first write (the `work/`
//! folder).

use crate::json::{self, J};
use crate::response_cache::Assessment;
use crate::token;
use crate::work_views::{make_dirs, mget, read_stored, truthy, unique};
use careerbrew_career::{promo, py};
use careerbrew_projects::{python_float, python_g, python_round};
use careerbrew_setup::plugins::Installed;
use careerbrew_setup::value::from_canon;
use careerbrew_vault::canon::Canon;
use careerbrew_vault::transfer::Context;
use chrono::{DateTime, FixedOffset, TimeZone};
use serde_json::Value;
use std::cmp::Ordering;
use std::collections::HashSet;

/// The native blocks; every other block needs the day planner and is Python's.
pub const BLOCKS: [&str; 4] = ["quarter", "year", "company", "stale"];

/// One block of `BLOCKS`, or None to forward.
pub fn block(ctx: &Context, id: &str) -> Option<J> {
    shared_block(ctx, id, &Assessment::default())
}

/// `block` with the assessment of the build it belongs to.
pub(crate) fn shared_block(ctx: &Context, id: &str, assessment: &Assessment) -> Option<J> {
    let now = clock(ctx)?;
    let mut out = vec![
        ("id", json::s(id)),
        ("at", json::s(now.format("%Y-%m-%dT%H:%M%:z").to_string())),
    ];
    match id {
        "stale" => out.push(("stale", stale(ctx, &now)?)),
        "quarter" | "year" | "company" => out.extend(ladder_block(ctx, id, &now, assessment)?),
        _ => return None,
    }
    work_folder(ctx)?;
    Some(json::obj(out))
}

/// The folder Python's reads of the task list leave behind.
pub(crate) fn work_folder(ctx: &Context) -> Option<()> {
    make_dirs(ctx, &["work"])
}

/// `calendar.now()`. None for a pin or a zone Python reads another way: a
/// pinned wall time that a clock change skips is one of them.
pub(crate) fn clock(ctx: &Context) -> Option<DateTime<FixedOffset>> {
    if !crate::work_views::clock_ok(ctx) {
        return None;
    }
    if let Some((naive, None)) = careerbrew_vault::clock::pinned() {
        let zone: chrono_tz::Tz = token::zone_name(ctx).parse().ok()?;
        zone.from_local_datetime(&naive).earliest()?;
    }
    Some(token::local_now(ctx))
}

/// `value or {}` used as a dict with distinct string keys.
fn map_or_empty(value: &Canon) -> Option<&[(Canon, Canon)]> {
    match value {
        Canon::Map(pairs) if unique(pairs) => Some(pairs),
        other if !truthy(other) => Some(&[]),
        _ => None,
    }
}

/// The records of `work/projects.yaml`, in file order.
fn projects(file: &Canon) -> Option<&[(Canon, Canon)]> {
    map_or_empty(mget(map_or_empty(file)?, "projects").unwrap_or(&Canon::Null))
}

// ---------- stale ----------

/// Who reads a source kind, as an `agent_reads` entry names it.
fn agent_read_kind(kind: &str) -> Option<&'static str> {
    Some(match kind {
        "tracker" => "jira",
        "repo" => "github",
        "doc" => "gdocs",
        "chat" => "slack",
        "url" => "url",
        _ => return None,
    })
}

/// The host of an `http(s)` link in the plain form both sides split alike;
/// "" for a ref that is not a link. None for any other link.
fn link_host(reference: &str) -> Option<String> {
    if !reference.contains("://") {
        return Some(String::new());
    }
    let (scheme, rest) = reference.split_once("://")?;
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return None;
    }
    let authority = rest.split(['/', '?', '#']).next()?;
    if reference
        .chars()
        .any(|c| c.is_whitespace() || c.is_control())
    {
        return None;
    }
    if let Some(ip) = authority.strip_prefix('[') {
        let (host, port) = ip.split_once(']')?;
        host.parse::<std::net::Ipv6Addr>().ok()?;
        if !port.is_empty()
            && !port
                .strip_prefix(':')
                .is_some_and(|port| port.bytes().all(|b| b.is_ascii_digit()))
        {
            return None;
        }
        return Some(host.to_ascii_lowercase());
    }
    let (host, port) = authority.split_once(':').unwrap_or((authority, ""));
    if !host
        .chars()
        .all(|c| c.is_alphanumeric() || ".-_".contains(c))
        || !port.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    Some(host.to_lowercase())
}

/// What the installed plugins change about readers.
struct Readers {
    allowed: Option<Vec<String>>,
    agent: HashSet<String>,
}

impl Readers {
    fn load(plugins: &[Installed]) -> Option<Readers> {
        let mut agent = HashSet::new();
        for plugin in plugins {
            match plugin.manifest.get("agent_reads") {
                None | Some(Value::Null) => {}
                Some(Value::Array(kinds)) => {
                    for kind in kinds {
                        agent.insert(kind.as_str()?.to_owned());
                    }
                }
                Some(_) => return None,
            }
        }
        Some(Readers {
            allowed: careerbrew_sources::allowed_hosts().ok()?,
            agent,
        })
    }

    fn agent_reads(&self, kind: &str) -> bool {
        agent_read_kind(kind).is_some_and(|k| self.agent.contains(k))
    }

    /// `projects.no_reader(ref, kind)` is not empty.
    fn no_reader(&self, kind: &str, reference: &str) -> Option<bool> {
        let host = link_host(reference)?;
        if !reference.contains("://") {
            return Some(false);
        }
        let link = serde_json::json!({"ref": reference});
        let sign_in = !careerbrew_projects::projects::reference_reason(&link).is_empty();
        let barred = kind == "url"
            && !careerbrew_sources::http::host_allowed(&host, self.allowed.as_deref())
            && !self.agent_reads(kind);
        Some(sign_in || barred)
    }

    /// `projects.reader(kind, ref)`.
    fn reader(&self, ctx: &Context, kind: &str, reference: &str) -> Option<&'static str> {
        if self.no_reader(kind, reference)? {
            return Some("you");
        }
        if self.agent_reads(kind) && !local_file(ctx, kind, reference)? {
            return Some("agent");
        }
        let known = matches!(kind, "memory" | "url") || agent_read_kind(kind).is_some();
        Some(if known { "careerbrew" } else { "you" })
    }
}

/// Python's `local_file` in `projects.py`: a `doc` source that is a file on this machine.
fn local_file(ctx: &Context, kind: &str, reference: &str) -> Option<bool> {
    if kind != "doc" || reference.is_empty() {
        return Some(false);
    }
    if reference.starts_with('~') && reference != "~" && !reference.starts_with("~/") {
        return None;
    }
    let home = std::env::var_os("HOME")?;
    let path = careerbrew_setup::expand_user(reference.as_ref(), home.as_ref());
    Some(ctx.root.join(path).is_file())
}

struct StaleSource {
    project: String,
    kind: String,
    reference: String,
    age: Option<f64>,
    limit: i64,
    reader: &'static str,
}

/// `projects.stale_sources()`: never checked first, then oldest.
fn stale_sources(ctx: &Context, now: &DateTime<FixedOffset>) -> Option<Vec<StaleSource>> {
    let file = read_stored(ctx, "work/projects.yaml", true)?;
    stale_sources_in(ctx, now, &file)
}

fn stale_sources_in(
    ctx: &Context,
    now: &DateTime<FixedOffset>,
    file: &Canon,
) -> Option<Vec<StaleSource>> {
    let readers = Readers::load(&careerbrew_setup::plugins::installed().ok()?)?;
    let mut rows = Vec::new();
    for (name, project) in projects(file)? {
        let (Canon::Str(name), Canon::Map(record)) = (name, project) else {
            return None;
        };
        if !unique(record) {
            return None;
        }
        let limit = careerbrew_projects::views::stale_days(mget(record, "stale_after_days"))?;
        if mget(record, "archived_at").is_some_and(truthy) {
            continue;
        }
        let Canon::List(sources) = mget(record, "sources")? else {
            return None;
        };
        for source in sources {
            let Canon::Map(source) = source else {
                return None;
            };
            if !unique(source) {
                return None;
            }
            let chosen = mget(source, "reference");
            if matches!(chosen, Some(Canon::Bool(true))) {
                continue;
            }
            let (Some(Canon::Str(kind)), Some(Canon::Str(reference))) =
                (mget(source, "kind"), mget(source, "ref"))
            else {
                return None;
            };
            if !matches!(chosen, Some(Canon::Bool(false))) && readers.no_reader(kind, reference)? {
                continue;
            }
            let age = match mget(source, "checked_at") {
                Some(Canon::Str(stamp)) if !stamp.is_empty() => {
                    let checked = careerbrew_vault::clock::aware_at(stamp)?;
                    let micros = (*now - checked).num_microseconds()?;
                    Some(micros as f64 / 1e6 / 86_400.0)
                }
                Some(value) if truthy(value) => return None,
                _ => None,
            };
            if age.is_some_and(|age| age <= limit as f64) {
                continue;
            }
            rows.push(StaleSource {
                project: name.clone(),
                kind: kind.clone(),
                reference: reference.clone(),
                age: age.map(|age| python_round(age, 1)),
                limit,
                reader: readers.reader(ctx, kind, reference)?,
            });
        }
    }
    // A stable sort: ties keep the file's order.
    rows.sort_by(|a, b| match (a.age, b.age) {
        // As Python: -0.0 and 0.0 are a tie.
        (Some(a), Some(b)) => b.partial_cmp(&a).unwrap_or(Ordering::Equal),
        (a, b) => a.is_some().cmp(&b.is_some()),
    });
    Some(rows)
}

pub(crate) fn stale(ctx: &Context, now: &DateTime<FixedOffset>) -> Option<J> {
    let rows = stale_sources(ctx, now)?
        .into_iter()
        .map(|source| {
            json::obj(vec![
                ("project", json::s(source.project)),
                ("kind", json::s(source.kind)),
                ("ref", json::s(source.reference)),
                (
                    "age_days",
                    source.age.map_or(J::Null, |age| J::Num(python_float(age))),
                ),
                ("limit", J::Int(source.limit)),
                ("reader", json::s(source.reader)),
            ])
        })
        .collect();
    Some(J::List(rows))
}

/// The five oldest sources shown in the day log.
pub fn day_housekeeping(ctx: &Context, now: &DateTime<FixedOffset>) -> Option<Vec<String>> {
    let file = read_stored(ctx, "work/projects.yaml", true)?;
    day_housekeeping_in(ctx, now, &file)
}

/// Build the same notes from a project file staged under its write lock.
pub fn day_housekeeping_in(
    ctx: &Context,
    now: &DateTime<FixedOffset>,
    file: &Canon,
) -> Option<Vec<String>> {
    Some(
        stale_sources_in(ctx, now, file)?
            .into_iter()
            .take(5)
            .map(|source| {
                let age = source.age.map_or_else(
                    || "ever".into(),
                    |age| format!("{} days", python_float(age)),
                );
                format!(
                    "{}: {} {} not read for {age}",
                    source.project, source.kind, source.reference
                )
            })
            .collect(),
    )
}

// ---------- quarter, year, company ----------

/// A string, or an absent value.
fn optional_text(value: Option<&Value>) -> bool {
    matches!(value, None | Some(Value::String(_)))
}

/// A list of strings, or an absent value.
fn optional_texts(value: Option<&Value>) -> bool {
    match value {
        None => true,
        Some(Value::Array(items)) => items.iter().all(Value::is_string),
        Some(_) => false,
    }
}

/// A stamp with an offset, as careerbrew writes it.
fn stamp(text: &str) -> bool {
    careerbrew_vault::clock::aware_at(&text.replace('Z', "+00:00")).is_some()
}

/// The ladder has the types both sides read and print alike.
fn plain_ladder(ladder: &Value) -> bool {
    let window = ladder.get("window_months");
    let Some(competencies) = ladder["competencies"].as_array() else {
        return false;
    };
    let mut ids = HashSet::new();
    optional_texts(ladder.get("levels"))
        && window.is_none_or(Value::is_i64)
        && competencies.iter().all(|c| {
            c["id"].as_str().is_some_and(|id| ids.insert(id))
                && c["name"].is_string()
                && c["weight"].is_number()
                && c.get("effort")
                    .is_none_or(|e| e.as_f64().is_some_and(|e| e != 0.0))
                && optional_text(c.get("how_to_close"))
                && c["expect"]
                    .as_object()
                    .is_some_and(|e| e.values().all(Value::is_number))
                && c["signals"].is_object()
                && optional_texts(c["signals"].get("tags"))
                && optional_texts(c["signals"].get("keywords"))
        })
}

/// The evidence rows and goals are ones Python can assess.
pub(crate) fn plain_evidence(ctx: &Context) -> Option<()> {
    let rows = ctx
        .store()
        .read_jsonl(&ctx.root.join("work/evidence.jsonl"), true)
        .ok()?;
    for row in &rows {
        let row = from_canon(row);
        let at = row.get("at");
        let ok = row.is_object()
            && optional_text(row.get("title"))
            && optional_texts(row.get("tags"))
            && at.is_none_or(|at| at.as_str().is_some_and(stamp));
        if !ok {
            return None;
        }
    }
    let goals = from_canon(&read_stored(ctx, "goals.yaml", true)?);
    if goals.is_null() {
        return Some(());
    }
    let goals = goals.as_object()?;
    // `goals.load` also compares each queued goal's date with today.
    let dated = |goal: &Value| {
        goal.is_object()
            && matches!(
                goal.get("date"),
                None | Some(Value::Null | Value::String(_))
            )
    };
    let queue = match goals.get("queue") {
        None | Some(Value::Null) => goals
            .get("upcoming")
            .is_none_or(|g| g.is_null() || dated(g)),
        Some(Value::Array(queue)) => queue.iter().all(dated),
        Some(_) => false,
    };
    let long_term = match goals.get("long_term") {
        None => true,
        Some(Value::Array(rows)) => rows
            .iter()
            .all(|g| g.is_object() && optional_text(g.get("text"))),
        Some(_) => false,
    };
    (queue && long_term).then_some(())
}

/// Project names used by `focus._with_projects` in stored order.
fn joined_projects(ctx: &Context) -> Option<std::collections::BTreeMap<String, String>> {
    let file = read_stored(ctx, "work/projects.yaml", true)?;
    let mut linked = std::collections::BTreeMap::new();
    for (name, project) in projects(&file)? {
        let (Canon::Str(name), Canon::Map(record)) = (name, project) else {
            return None;
        };
        match mget(record, "tasks") {
            None => {}
            Some(Canon::List(tasks)) => {
                for task in tasks {
                    let Canon::Str(task) = task else { return None };
                    linked.entry(task.clone()).or_insert_with(|| name.clone());
                }
            }
            Some(_) => return None,
        }
    }
    Some(linked)
}

/// `horizon`, `ladder` and `company_ladder` of one ladder block.
pub(crate) fn ladder_block(
    ctx: &Context,
    block: &str,
    now: &DateTime<FixedOffset>,
    assessment: &Assessment,
) -> Option<Vec<(&'static str, J)>> {
    // The career crate reads the data folder of the environment.
    if Context::from_env().ok()?.root != ctx.root {
        return None;
    }
    let file = read_stored(ctx, "settings.yaml", true)?;
    let settings = map_or_empty(&file)?;
    let defaults =
        careerbrew_setup::team_settings::layers(ctx, mget(settings, "selected_team"), false)
            .ok()?;
    let chosen = |key, default: &str| match mget(settings, key)
        .or_else(|| defaults.get(key).map(|(value, _)| value))
    {
        None => Some(default.to_owned()),
        Some(Canon::Str(value)) => Some(value.clone()),
        Some(_) => None,
    };
    let ladder_id = chosen("ladder", "generic-swe")?;
    let level = chosen("target_level", "senior")?;
    let ladders = promo::ladders().ok()?;
    let failure = |message: String| {
        let label = match block {
            "quarter" => "This quarter",
            "year" => "This year",
            _ => "This company",
        };
        vec![(
            "horizon",
            json::obj(vec![
                ("id", json::s(block)),
                ("label", json::s(label)),
                ("items", J::List(Vec::new())),
                ("empty", json::s(format!("Fix the ladder first: {message}"))),
            ]),
        )]
    };
    let Some(ladder) = ladders.get(&ladder_id) else {
        let names = ladders.keys().cloned().collect::<Vec<_>>();
        return Some(failure(format!(
            "unknown ladder {ladder_id}; have {}",
            py::list_repr(&names)
        )));
    };
    let levels = ladder["levels"]
        .as_array()?
        .iter()
        .map(|value| value.as_str().map(str::to_owned))
        .collect::<Option<Vec<_>>>()?;
    if !levels.contains(&level) {
        return Some(failure(format!(
            "level {level} not in {}",
            py::list_repr(&levels)
        )));
    }
    plain_ladder(ladder).then_some(())?;
    plain_evidence(ctx)?;
    let projects = joined_projects(ctx)?;
    let context = crate::plan_views::read_task_context(&ctx.root)?;
    let item = |title: String, why: String, id: &str| {
        let mut fields = vec![
            ("title", json::s(title)),
            ("why", json::s(why)),
            ("ref", json::s(id)),
        ];
        if let Some(project) = projects.get(id) {
            fields.push(("project", json::s(project)));
        }
        crate::plan_views::add_task_context(&context, &mut fields, id)?;
        Some(json::obj(fields))
    };
    // Python's `Build._once("assessment")`.
    let asm = match assessment.get() {
        Some(made) => made,
        None => {
            let made = promo::assess(&ladder_id, &level, now).ok()?;
            assessment.get_or_init(|| made)
        }
    };
    let company = asm.origin.starts_with("plugin:");
    let number = |value: &Value| careerbrew_day::py_str(value);

    let gaps = promo::gaps(asm);
    let in_quarter: Vec<&str> = gaps.iter().take(2).map(|g| g.id.as_str()).collect();
    let (label, items, empty) = match block {
        "quarter" => {
            let mut items = Vec::new();
            for gap in gaps.iter().take(2) {
                let how = match gap.how_to_close.as_str() {
                    "" => "add evidence for this competency",
                    how => how,
                };
                let effort = ladder["competencies"]
                    .as_array()?
                    .iter()
                    .find(|c| c["id"].as_str() == Some(&gap.id))?
                    .get("effort");
                let why = format!(
                    "priority {} = weight {} x (1 - coverage {}) / effort {}: the most promotion value per unit of effort",
                    python_float(gap.priority),
                    number(&gap.weight)?,
                    py::percent(gap.coverage),
                    effort.map_or(Some("2".to_owned()), number)?,
                );
                items.push(item(format!("{}: {how}", gap.name), why, &gap.id)?);
            }
            let empty = format!("Every competency meets the {level} bar: ask your manager to start the promotion process.");
            ("This quarter", items, empty)
        }
        "year" => {
            let short = |r: &promo::Row| (r.need - r.credit) * r.weight_f;
            let mut rows: Vec<_> = asm
                .rows
                .iter()
                .filter(|r| r.coverage < 1.0 && !in_quarter.contains(&r.id.as_str()))
                .collect();
            rows.sort_by(|a, b| {
                let by_short = short(b).partial_cmp(&short(a));
                by_short
                    .unwrap_or(Ordering::Equal)
                    .then_with(|| a.id.cmp(&b.id))
            });
            rows.truncate(2);
            let window = ladder
                .get("window_months")
                .map_or(Some(12), Value::as_i64)?;
            let mut items = Vec::new();
            for r in &rows {
                let why = format!(
                    "{} of {} pieces of evidence ({}); weight {}. A promotion needs every competency at the bar within {window} months; after this quarter's gaps, this is the largest weighted shortfall: start collecting evidence now.",
                    python_g(r.credit),
                    python_g(r.need),
                    py::percent(r.coverage),
                    number(&r.weight)?,
                );
                let title = format!("Reach the {level} bar in {}", r.name);
                items.push(item(title, why, &r.id)?);
            }
            let empty = format!("Beyond this quarter's gaps you meet the {level} bar: pick the next level and set target_level with `careerbrew data edit settings.yaml`.");
            ("This year", items, empty)
        }
        _ => {
            let top = asm.rows.iter().map(|r| r.weight_f).fold(0.0, f64::max);
            let mut rows: Vec<_> = asm.rows.iter().filter(|r| r.weight_f == top).collect();
            let tied = rows.len();
            let tie_note = if tied > 1 {
                let s = if tied == 2 { "" } else { "s" };
                format!(", tied with {} other{s}; lowest coverage first", tied - 1)
            } else {
                String::new()
            };
            rows.retain(|_| top > 0.0);
            rows.sort_by(|a, b| {
                let by_coverage = a.coverage.partial_cmp(&b.coverage);
                by_coverage
                    .unwrap_or(Ordering::Equal)
                    .then_with(|| a.id.cmp(&b.id))
            });
            rows.truncate(3);
            let mut items = Vec::new();
            for r in &rows {
                let weight = number(&r.weight)?;
                let mut why = if company {
                    format!(
                        "Your company's ladder gives {} the top weight ({weight}{tie_note})",
                        r.name
                    )
                } else {
                    format!("The generic ladder gives {} the top weight ({weight}{tie_note}); install your company plugin for its real rubric", r.name)
                };
                if r.coverage >= 1.0 {
                    why.push_str(": the bar is met, so keep the evidence fresh.");
                } else {
                    why.push_str(&format!(": the highest-weighted competencies count most toward overall coverage ({} now).", py::percent(asm.overall)));
                }
                let title = format!(
                    "Be known for {} ({} of the {level} bar)",
                    r.name,
                    py::percent(r.coverage)
                );
                items.push(item(title, why, &r.id)?);
            }
            let empty = if company {
                "Your company ladder has no weighted competencies: add them to the plugin's ladder, then `careerbrew plugin refresh`."
            } else {
                "Install your company plugin: `careerbrew plugin new <company>`."
            };
            ("This company", items, empty.to_owned())
        }
    };
    let empty = if items.is_empty() {
        empty
    } else {
        String::new()
    };
    let horizon = json::obj(vec![
        ("id", json::s(block)),
        ("label", json::s(label)),
        ("items", J::List(items)),
        ("empty", json::s(empty)),
    ]);
    Some(vec![
        ("horizon", horizon),
        ("ladder", json::s(ladder_id)),
        ("company_ladder", J::Bool(company)),
    ])
}
