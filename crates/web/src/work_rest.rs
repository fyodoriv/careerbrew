//! rust-29j: more Work and Dashboard routes the native front answers itself.
//!
//! Each answer below is `src/careerbrew/server.py`'s answer for the same
//! route, for the data shapes it reads the same way here:
//!
//! - `GET /api/feed/asks` using the shared work feed reader;
//! - `GET /api/indie` with saved goals and bets whose checkout is gone;
//! - `POST /api/promises/<name>/done|dropped` (`promises.close`), then the
//!   Commitments view;
//! - `POST /api/notifications/<id>/<action>` (`notify.act` from the browser)
//!   for native feed and inbox targets, then the current notifications view.
//!
//! Any other data shape returns None, and the request goes to the Python
//! handler unchanged. Every write happens only after every check passed, so
//! a forwarded request never finds half of a change.

use crate::json::{self, J};
use crate::views::{effective_values, Answer};
use crate::work_views::{clock_ok, make_dirs, read_stored, truthy, unique};
use careerbrew_day::inbox;
use careerbrew_vault::canon::Canon;
use careerbrew_vault::transfer::Context;
use chrono::{DateTime, Datelike, Duration, FixedOffset, Utc};
use serde_json::Value;

use crate::acts::pyyaml;

mod indie;
pub use indie::take_proxy_stop;

type Pairs = Vec<(Canon, Canon)>;

/// `server.ASKS_LIMIT`.
const ASKS_LIMIT: i64 = 1000;

/// The GET routes this module answers (or forwards when the data needs Python).
pub fn serves(path: &str) -> bool {
    path == "/api/indie"
}

/// The view of one served GET route; None forwards the request.
pub fn get(ctx: &Context, path: &str) -> Option<Answer> {
    match path {
        "/api/indie" => crate::server::once(|| indie(ctx)),
        _ => None,
    }
}

/// A POST this module may answer: `/api/promises/<name>/done|dropped` or
/// `/api/notifications/<id>/<read|accept|dismiss|snooze>`.
pub fn posts(path: &str) -> bool {
    target(path).is_some()
}

/// The answer of one served POST; None forwards the request.
pub fn post(ctx: &Context, dist: &std::path::Path, path: &str) -> Option<Answer> {
    match target(path)? {
        ("promises", name, how) => promise_close(ctx, &crate::acts::unquote(name)?, how),
        ("notifications", id, action) => notify_act(ctx, dist, &crate::acts::unquote(id)?, action),
        _ => None,
    }
}

/// `(route, name, action)` for a served POST path. Python reads the name as
/// `path.split("/")[3]` and unquotes it before looking up an existing target.
fn target(path: &str) -> Option<(&str, &str, &str)> {
    let parts: Vec<&str> = path.split('/').collect();
    let ["", "api", route, name, action] = parts.as_slice() else {
        return None;
    };
    let known = match *route {
        "promises" => matches!(*action, "done" | "dropped"),
        "notifications" => matches!(*action, "read" | "accept" | "dismiss" | "snooze"),
        _ => false,
    };
    let plain_name = !name.is_empty()
        && name
            .bytes()
            .all(|b| (0x21..0x7f).contains(&b) && b != b'?' && b != b'#');
    (known && plain_name).then_some((*route, *name, *action))
}

// ---------- shared helpers ----------

fn text(s: &str) -> Canon {
    Canon::Str(s.to_owned())
}

fn int(n: i64) -> Canon {
    Canon::Int(n.into())
}

/// Every map in the value has distinct string keys, so Python reads it as
/// stored (a repeated key would keep only its last value there).
fn all_unique(value: &Canon) -> bool {
    match value {
        Canon::Map(pairs) => unique(pairs) && pairs.iter().all(|(_, v)| all_unique(v)),
        Canon::List(items) => items.iter().all(all_unique),
        _ => true,
    }
}

fn mget<'a>(pairs: &'a [(Canon, Canon)], key: &str) -> Option<&'a Canon> {
    pairs
        .iter()
        .find(|(k, _)| matches!(k, Canon::Str(k) if k == key))
        .map(|(_, v)| v)
}

/// `d[key] = value`: in place when the key is there, else at the end.
fn set(pairs: &mut Pairs, key: &str, value: Canon) {
    match pairs
        .iter_mut()
        .find(|(k, _)| matches!(k, Canon::Str(k) if k == key))
    {
        Some(slot) => slot.1 = value,
        None => pairs.push((text(key), value)),
    }
}

fn value_of<'a>(values: &'a [(String, Value)], key: &str) -> Option<&'a Value> {
    values.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

/// `dt.isoformat(timespec="seconds")` for an aware time.
fn iso_seconds(at: DateTime<FixedOffset>) -> String {
    at.format("%Y-%m-%dT%H:%M:%S%:z").to_string()
}

/// A stored JSON-lines file: its rows, an empty list when absent, None for
/// a non-file or a line Python could not read.
fn jsonl(ctx: &Context, rel: &str) -> Option<Vec<Canon>> {
    let path = ctx.root.join(rel);
    match std::fs::symlink_metadata(&path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Some(Vec::new()),
        Err(_) => return None,
        Ok(meta) if !meta.is_file() => return None,
        Ok(_) => {}
    }
    ctx.store().read_jsonl(&path, true).ok()
}

fn emit(ctx: &Context, event: &str, fields: Vec<(&str, Canon)>) {
    crate::server::emit(&ctx.root, event, fields);
}

// ---------- GET /api/feed/asks ----------

/// `server.feed_asks(count)`: analyzed feed rows only, with a bounded answer.
pub(crate) fn feed_asks(ctx: &Context, target: &str) -> Option<J> {
    use careerbrew_feed::feed;
    if !clock_ok(ctx) {
        return None;
    }
    let settings = Value::Object(effective_values(ctx)?.into_iter().collect());
    for key in ["work_start", "work_end"] {
        chrono::NaiveTime::parse_from_str(settings[key].as_str()?, "%H:%M").ok()?;
    }
    let days = settings["work_days"].as_array()?;
    if !days.iter().all(Value::is_i64)
        || !matches!(&settings["project_priority"], Value::Null | Value::Array(_))
    {
        return None;
    }
    let hours = settings["feed_ask_overdue_hours"].as_i64()?;
    let limit = match crate::plan_views::query_value(target, "limit") {
        Some(Some(value)) if value.chars().all(careerbrew_policy::text::is_digit) => {
            if !value.bytes().all(|byte| byte.is_ascii_digit()) {
                return None;
            }
            value
                .parse::<usize>()
                .unwrap_or(ASKS_LIMIT as usize)
                .clamp(1, ASKS_LIMIT as usize)
        }
        _ => 50,
    };
    let at = crate::token::local_now(ctx);
    let rows = feed::load(&ctx.root).ok()?;
    let mut open = feed::open_asks_in(&ctx.root, &rows, false).ok()?;
    for row in &open {
        row.get("at")?.as_str()?;
        row.get("id")?.as_str()?;
    }
    open.sort_by(|a, b| {
        b["at"]
            .as_str()
            .cmp(&a["at"].as_str())
            .then_with(|| b["id"].as_str().cmp(&a["id"].as_str()))
    });
    let asks = open
        .iter()
        .take(limit)
        .map(|row| {
            let stamp = careerbrew_vault::clock::aware_at(row["at"].as_str()?)?;
            let mut fields = Vec::new();
            for key in ["id", "source", "kind", "at", "title"] {
                fields.push((
                    key,
                    crate::views::canon_to_j(&careerbrew_setup::value::to_canon(row.get(key)?))?,
                ));
            }
            let url = row
                .get("url")
                .and_then(Value::as_str)
                .filter(|url| url.starts_with("https://") || url.starts_with("http://"))
                .unwrap_or_default();
            let worked = feed::work_minutes(row, at, &settings);
            fields.extend([
                ("url", json::s(url)),
                ("waiting_minutes", J::Int((at - stamp).num_minutes().max(0))),
                ("work_minutes", J::Int(worked)),
                ("overdue", J::Bool(worked > hours.saturating_mul(60))),
            ]);
            Some(json::obj(fields))
        })
        .collect::<Option<Vec<_>>>()?;
    let closed = feed::closed_today(&ctx.root, &rows, at).ok()?;
    make_dirs(ctx, &["work", "work/feed"])?;
    Some(json::obj(vec![
        ("asks", J::List(asks)),
        ("total", J::Int(open.len().try_into().ok()?)),
        ("limit", J::Int(ASKS_LIMIT)),
        ("events", J::Int(rows.len().try_into().ok()?)),
        ("overdue_hours", J::Int(hours)),
        ("closed_today", J::Int(closed.try_into().ok()?)),
    ]))
}

// ---------- GET /api/indie ----------

/// `GET /api/indie`: the board with no refresh.
fn indie(ctx: &Context) -> Option<Answer> {
    if !clock_ok(ctx) {
        return None;
    }
    // Only the server takes this lock: it keeps two page loads apart, and the
    // command line leaves no lock file, as in Python.
    make_dirs(ctx, &["indie"])?;
    let board_lock = ctx.root.join("indie/.dashboard.lock");
    let _board_lock = careerbrew_vault::lock::acquire_exact(&board_lock).ok()?;
    let board = indie_dashboard(ctx, false)?;
    Some(board.map(|board| board.body))
}

/// One board run: the payload and the counts its event carries.
pub struct IndieBoard {
    pub body: J,
    pub projects: i64,
    pub cached: i64,
    pub unknown: i64,
}

/// `indie_dashboard.board(refresh)` over the saved records. It writes the
/// event row. None means a record or folder this reader does not take.
pub fn indie_dashboard(ctx: &Context, refresh: bool) -> Option<Result<IndieBoard, (u16, String)>> {
    indie_dashboard_with_terms(ctx, refresh, None)
}

pub fn indie_dashboard_with_terms(
    ctx: &Context,
    refresh: bool,
    supplied: Option<&[String]>,
) -> Option<Result<IndieBoard, (u16, String)>> {
    // Direct callers bypass the HTTP guard. Check before opening any project.
    if ctx.role().ok()? == careerbrew_vault::sync::Role::Corporate {
        return Some(Err((
            403,
            "job-hunt views are personal-only; this is a corporate machine".into(),
        )));
    }
    if !clock_ok(ctx) {
        return None;
    }
    let loaded;
    let terms = match supplied {
        Some(terms) => terms,
        None => {
            loaded = match careerbrew_setup::redaction::terms_for_print(&ctx.root) {
                Ok(terms) => terms,
                Err(reason) => return Some(Err((500, reason))),
            };
            &loaded
        }
    };
    make_dirs(ctx, &["indie"])?;
    let measures = jsonl(ctx, "indie/measures.jsonl")?;
    let days = jsonl(ctx, "indie/days.jsonl")?;
    let bets = read_stored(ctx, "indie/bets.yaml", true)?;
    let income = jsonl(ctx, "indie/income.jsonl")?;
    let at = crate::token::local_now(ctx);
    let goal = indie_goal(ctx, at, &income)?;
    let facts_path = ctx.root.join("indie/facts.jsonl");
    let board = indie::board(
        ctx,
        at,
        &bets,
        &measures,
        &days,
        &income,
        || jsonl(ctx, "indie/facts.jsonl"),
        refresh,
        terms,
    )?;
    let projects = i64::try_from(board.projects.len()).ok()?;
    if board.save(ctx, &facts_path).is_none() {
        return Some(Err((
            500,
            "the Indie dashboard cache could not be saved".into(),
        )));
    }
    emit(
        ctx,
        "indie.dashboard",
        vec![
            ("projects", int(projects)),
            ("cached", int(board.cached)),
            ("unknown", int(board.unknown)),
            ("refresh", int(i64::from(refresh))),
        ],
    );
    let (cached, unknown) = (board.cached, board.unknown);
    Some(Ok(IndieBoard {
        body: json::obj(vec![
            ("generated_at", json::s(iso_seconds(at))),
            ("projects", J::List(board.projects)),
            ("totals", board.totals),
            ("cache_hours", J::Num("6.0".into())),
            ("goal", goal),
        ]),
        projects,
        cached,
        unknown,
    }))
}

fn indie_amount(value: &Canon) -> Option<f64> {
    match value {
        Canon::Float(value) if value.is_finite() => Some(*value),
        Canon::Int(value) => value
            .to_string()
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite()),
        _ => None,
    }
}

/// `indie.progress`: only percentages leave this reader.
fn indie_goal(ctx: &Context, at: DateTime<FixedOffset>, income: &[Canon]) -> Option<J> {
    let goal = read_stored(ctx, "indie/goal.yaml", true)?;
    let goal = match &goal {
        Canon::Map(goal) if unique(goal) => goal.as_slice(),
        other if !truthy(other) => &[],
        _ => return None,
    };
    let target = match mget(goal, "monthly").filter(|value| truthy(value)) {
        None => 0.0,
        Some(value) => indie_amount(value)?,
    };
    let by = match mget(goal, "by") {
        None => json::s(""),
        Some(Canon::Null) => J::Null,
        Some(Canon::Str(by)) => json::s(by),
        _ => return None,
    };
    let mut months = std::collections::BTreeMap::new();
    for row in income {
        let Canon::Map(row) = row else { return None };
        if !unique(row) {
            return None;
        }
        let Canon::Str(month) = mget(row, "month")? else {
            return None;
        };
        let amount = mget(row, "amount")?;
        // Preserve the existing no-goal route for large integers it never displays.
        let amount = if target == 0.0 && matches!(amount, Canon::Int(_)) {
            0.0
        } else {
            indie_amount(amount)?
        };
        *months.entry(month.clone()).or_insert(0.0) += amount;
    }
    let first = at.date_naive().with_day(1)?;
    let last = first.pred_opt()?;
    let previous = last.with_day(1)?.pred_opt()?;
    let label = |day: chrono::NaiveDate| day.format("%Y-%m").to_string();
    let (last, previous) = (label(last), label(previous));
    let percent = |month: &str| {
        let Some(amount) = months.get(month).filter(|_| target != 0.0) else {
            return Some(J::Null);
        };
        let value = careerbrew_projects::python_round(100.0 * amount / target, 1);
        value.is_finite().then(|| J::Num(format!("{value:.1}")))
    };
    Some(json::obj(vec![
        ("set", J::Bool(target != 0.0)),
        ("by", by),
        ("month", json::s(&last)),
        ("percent", percent(&last)?),
        ("previous_percent", percent(&previous)?),
        ("months_recorded", J::Int(months.len().try_into().ok()?)),
    ]))
}

// ---------- POST /api/promises/<name>/<done|dropped> ----------

const PROJECTS: &str = "work/projects.yaml";

/// The stored projects file as `projects._load()` reads it: the top map and
/// its `projects` map. None for any shape Python would read differently.
fn load_projects(ctx: &Context) -> Option<(Pairs, Pairs)> {
    let top = read_stored(ctx, PROJECTS, true)?;
    if !all_unique(&top) {
        return None;
    }
    let top = match top {
        Canon::Map(pairs) => pairs,
        other if !truthy(&other) => Vec::new(),
        _ => return None,
    };
    let projects = match mget(&top, "projects") {
        None => Vec::new(),
        Some(Canon::Map(pairs)) => pairs.clone(),
        Some(other) if !truthy(other) => Vec::new(),
        Some(_) => return None,
    };
    Some((top, projects))
}

/// `promises.close(name, how)`, then `promises_view()`.
fn promise_close(ctx: &Context, name: &str, how: &str) -> Option<Answer> {
    if !clock_ok(ctx) {
        return None;
    }
    make_dirs(ctx, &["work"])?;
    let path = ctx.root.join(PROJECTS);
    let (_, submitted) = load_projects(ctx)?;
    let submitted = match mget(&submitted, name) {
        Some(Canon::Map(record)) => Some(record),
        _ => None,
    };
    let saved = careerbrew_vault::lock::with_lock(&path, || -> Option<Answer> {
        let (_, mut projects) = load_projects(ctx)?;
        let slot = projects
            .iter_mut()
            .find(|(k, _)| matches!(k, Canon::Str(k) if k == name));
        let missing = || {
            Some(Err((
                400,
                format!("no promise {name} (see: careerbrew work promise list)"),
            )))
        };
        let Some((_, Canon::Map(p))) = slot else {
            return missing();
        };
        if !matches!(mget(p, "kind"), Some(Canon::Str(k)) if k == "promise") {
            return missing();
        }
        if !careerbrew_vault::lock::unchanged(submitted, p) {
            return Some(Err((
                409,
                "the promise changed while this request waited; reload Commitments and review it"
                    .into(),
            )));
        }
        let archived_at = iso_seconds(crate::token::now(ctx).with_timezone(&Utc).fixed_offset());
        let mut promise: Pairs = match mget(p, "promise") {
            None => Vec::new(),
            Some(Canon::Map(pr)) => pr
                .iter()
                .filter(|(k, _)| {
                    !matches!(k, Canon::Str(k) if k == "pm_removed" || k == "manual_kept_day")
                })
                .cloned()
                .collect(),
            Some(other) if !truthy(other) => Vec::new(),
            Some(_) => return None,
        };
        set(&mut promise, "closed", text(how));
        set(p, "promise", Canon::Map(promise));
        set(p, "archived_at", text(&archived_at));
        let answer = crate::work_views::promises_in(ctx, &projects)?;
        let written =
            pyyaml::safe_dump(&Canon::Map(vec![(text("projects"), Canon::Map(projects))]))?;
        if ctx.store().write_text(&path, &written).is_err() {
            return Some(Err((
                500,
                "the promise could not be closed; check Commitments before you retry".into(),
            )));
        }
        Some(Ok(answer))
    })
    .ok()??;
    let answer = match saved {
        Ok(view) => view,
        Err(failure) => return Some(Err(failure)),
    };
    emit(
        ctx,
        "work.promise",
        vec![
            ("status", text("ok")),
            (
                "action",
                text(if how == "done" { "done" } else { "dropped" }),
            ),
            ("count", int(1)),
        ],
    );
    Some(Ok(answer))
}

// ---------- POST /api/notifications/<id>/<action> ----------

const NOTIFICATIONS: &str = "day/notifications.json";
const OPEN: [&str; 3] = ["new", "snoozed", "read"];

/// `notify.load()`: the stored items and pop-ups, each a list of maps.
fn notify_state(ctx: &Context) -> Option<(Vec<Pairs>, Vec<Canon>)> {
    let stored = read_stored(ctx, NOTIFICATIONS, false)?;
    if !all_unique(&stored) {
        return None;
    }
    let top = match stored {
        Canon::Map(pairs) => pairs,
        other if !truthy(&other) => Vec::new(),
        _ => return None,
    };
    let items = match mget(&top, "items") {
        None => Vec::new(),
        Some(Canon::List(items)) => items
            .iter()
            .map(|item| match item {
                Canon::Map(pairs) => Some(pairs.clone()),
                _ => None,
            })
            .collect::<Option<Vec<_>>>()?,
        Some(_) => return None,
    };
    let popups = match mget(&top, "popups") {
        None => Vec::new(),
        Some(Canon::List(popups)) => popups.clone(),
        Some(_) => return None,
    };
    Some((items, popups))
}

/// `now + timedelta(minutes=m)` as Python adds it to `calendar.now()`: on a
/// fixed offset for a pinned clock with one, else local wall time.
/// In a gap or fold, use the same offset as Python's zoneinfo.
fn later(ctx: &Context, now: DateTime<FixedOffset>, minutes: i64) -> Option<DateTime<FixedOffset>> {
    if careerbrew_vault::clock::aware().is_some() {
        return Some(now + Duration::minutes(minutes));
    }
    let zone: chrono_tz::Tz = crate::token::zone_name(ctx).parse().ok()?;
    let wall = now.naive_local() + Duration::minutes(minutes);
    Some(careerbrew_career::when::attach(wall, zone))
}

/// `notify.act(nid, action, via="ui")`, then `notify.view()`.
fn notify_act(ctx: &Context, dist: &std::path::Path, nid: &str, action: &str) -> Option<Answer> {
    if !clock_ok(ctx) {
        return None;
    }
    let values = effective_values(ctx)?;
    let snooze_minutes = value_of(&values, "notify_snooze_minutes")?.as_i64()?;
    let now = crate::token::local_now(ctx);
    let stamp = iso_seconds(now);
    let until = if action == "snooze" {
        iso_seconds(later(ctx, now, snooze_minutes)?)
    } else {
        String::new()
    };
    make_dirs(ctx, &["day"])?;
    let path = ctx.root.join(NOTIFICATIONS);
    let store = ctx.store();
    let (submitted, _) = notify_state(ctx)?;
    let matches_id = |item: &Pairs| matches!(mget(item, "id"), Some(Canon::Str(id)) if id == nid);
    let submitted = submitted.iter().find(|item| matches_id(item));
    let outcome = careerbrew_vault::lock::with_exact_lock(
        &ctx.root.join("day/notifications.lock"),
        || -> Option<Answer> {
            let (mut items, popups) = notify_state(ctx)?;
            for item in &items {
                let Some(Canon::Str(_)) = mget(item, "id") else {
                    return None;
                };
            }
            let Some(index) = items.iter().position(matches_id) else {
                return Some(Err((
                    400,
                    format!("no notification {nid} (see: careerbrew notify list)"),
                )));
            };
            let r = &mut items[index];
            if !careerbrew_vault::lock::unchanged(submitted, r) {
                return Some(Err((
                    409,
                    "the notification changed while this request waited; reload Notifications and review it".into(),
                )));
            }
            let Some(Canon::Str(status)) = mget(r, "status").cloned() else {
                return None;
            };
            let Some(Canon::Str(kind)) = mget(r, "kind") else {
                return None;
            };
            let open = OPEN.contains(&status.as_str());
            if action != "read" && !open {
                return Some(Err((400, format!("{nid} is already {status}"))));
            }
            if action == "accept" && kind != "suggestion" {
                return Some(Err((
                    400,
                    format!("{nid} is not a suggestion: open it, snooze it, or dismiss it"),
                )));
            }
            // `set(r.get("held_refs") or []) | set(r.get("snoozed_until_by_ref") or {})`
            // must not raise, though the browser's empty selection never uses it.
            match mget(r, "held_refs") {
                None | Some(Canon::Null) => {}
                Some(Canon::List(refs)) if refs.iter().all(|x| matches!(x, Canon::Str(_))) => {}
                Some(other) if !truthy(other) => {}
                Some(_) => return None,
            }
            match mget(r, "snoozed_until_by_ref") {
                None | Some(Canon::Null) | Some(Canon::Map(_)) => {}
                Some(other) if !truthy(other) => {}
                Some(_) => return None,
            }
            let mut decision = None;
            let stale = if kind == "suggestion" && matches!(action, "accept" | "dismiss") {
                let Canon::Str(item) = mget(r, "item")? else {
                    return None;
                };
                match plan_notice(ctx, &store, item, action)? {
                    Ok(plan) => {
                        decision = plan;
                        decision.is_none()
                    }
                    Err(failure) => return Some(Err(failure)),
                }
            } else {
                false
            };
            match action {
                "read" => {
                    if open {
                        set(r, "status", text("read"));
                    }
                }
                "snooze" => {
                    let mut snoozes = match mget(r, "snoozes") {
                        None => Vec::new(),
                        Some(Canon::List(items)) => items.clone(),
                        Some(_) => return None,
                    };
                    set(r, "status", text("snoozed"));
                    set(r, "snooze_until", text(&until));
                    set(r, "popup", Canon::Null);
                    snoozes.push(text(&stamp));
                    let keep = snoozes.len().saturating_sub(10);
                    set(r, "snoozes", Canon::List(snoozes.split_off(keep)));
                }
                _ => {
                    let (status, resolved) = match (stale, action) {
                        (true, _) => ("done", "decided"),
                        (false, "accept") => ("done", "accepted"),
                        _ => ("dismissed", "dismissed"),
                    };
                    set(r, "status", text(status));
                    set(r, "resolved", text(resolved));
                }
            }
            set(r, "acted_at", text(&stamp));
            set(r, "updated_at", text(&stamp));
            let state = vec![
                (
                    text("items"),
                    Canon::List(items.into_iter().map(Canon::Map).collect()),
                ),
                (text("popups"), Canon::List(popups)),
            ];
            let answer = if stale {
                Err((400, format!("{nid}: the suggestion is already decided in the inbox; nothing changed")))
            } else {
                let inbox = decision.as_ref().map(inbox::Plan::items);
                let feed = decision.as_ref().and_then(inbox::Plan::updated_feed);
                match crate::views::notifications_in(ctx, &state, inbox, feed)? {
                    Ok(view) => Ok(view),
                    Err(error) => return Some(Err(error)),
                }
            };
            if let Some(proposal) = decision.as_ref().and_then(inbox::Plan::accepted_goal) {
                let repo = crate::tutor_views::repo(dist)?;
                let goal = crate::goals_act::prepare_inbox_goal(ctx, &repo, proposal, None)?;
                if let Err(failure) = goal.save(ctx) {
                    return Some(Err(failure));
                }
            }
            if let Some(plan) = &mut decision {
                if let Err(failure) = commit_notice(ctx, plan)? {
                    return Some(Err(failure));
                }
            }
            let saved = store.write_json_if_changed(&path, &Canon::Map(state));
            Some(match saved {
                Err(_) => Err((500, "the notification could not be saved; open Notifications and check its current state".into())),
                Ok(_) => answer,
            })
        },
    )
    .ok()??;
    let answer = match outcome {
        Ok(view) => view,
        Err(failure) => return Some(Err(failure)),
    };
    emit(
        ctx,
        "notify.act",
        vec![("status", text(action)), ("source_kind", text("ui"))],
    );
    Some(Ok(answer))
}

type NoticePlan<'s> = Result<Option<inbox::Plan<'s>>, (u16, String)>;

/// Stage an Inbox decision. An absent plan means it was already decided.
fn plan_notice<'s>(
    ctx: &Context,
    store: &'s careerbrew_vault::store::Store,
    id: &str,
    action: &str,
) -> Option<NoticePlan<'s>> {
    let action = if action == "accept" {
        inbox::Action::AcceptWeb
    } else {
        inbox::Action::Dismiss
    };
    let mut stale = false;
    let check = |item: Option<&Canon>| {
        let status = item.and_then(|item| inbox::cstr(item, "status"));
        if status != Some("open") {
            stale = true;
            return Err(inbox::Stop::Refuse(
                "a suggestion already decided in the inbox",
            ));
        }
        Ok(())
    };
    let clock = || Ok(iso_seconds(crate::token::local_now(ctx)));
    let decision = inbox::decide_checked(store, &ctx.root, clock, id, action, check);
    if stale {
        return Some(Ok(None));
    }
    match decision {
        Ok(plan) => Some(Ok(Some(plan))),
        Err(inbox::Stop::Raise {
            class: "InboxError",
            message,
        }) => Some(Err((400, message))),
        Err(_) => None,
    }
}

fn commit_notice(ctx: &Context, plan: &mut inbox::Plan<'_>) -> Option<Result<(), (u16, String)>> {
    let committed = plan
        .commit(&mut |event| {
            let fields = event
                .fields
                .iter()
                .map(|(key, value)| {
                    let value = match value {
                        inbox::Field::Text(value) => text(value),
                        inbox::Field::Int(value) => Canon::Int((*value as u64).into()),
                    };
                    (*key, value)
                })
                .collect();
            emit(ctx, event.name, fields);
        })
        .ok()?;
    Some(match committed {
        Ok(()) => Ok(()),
        Err(_) => Err((
            500,
            "the inbox update could not finish; check Today before you retry".into(),
        )),
    })
}
