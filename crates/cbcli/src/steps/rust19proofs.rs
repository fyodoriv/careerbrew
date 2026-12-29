//! US-129. Only the public projection leaves the store on a pipe.
//! Terminals and explicit plugin grants use the full renderer (#1420).
use super::proof_ids::Key;
use super::rust16::{out, pin_clock};
use super::rust24::{emit_json, quoted};
use super::Ctx;
use crate::{args::Parsed, Outcome};
use careerbrew_setup::value::{from_canon, to_canon};
use careerbrew_vault::{json_yaml::json_line, store::Store, transfer::Context};
use serde_json::{json, Value};
use std::path::Path;

pub const STEP: super::Step = super::Step {
    id: "rust-19proofs",
    commands: &[
        "work.proofs.list",
        "work.proofs.view",
        "work.proofs.correct",
        "work.proofs.retire",
    ],
    run,
};

type Groups = Vec<(String, Vec<Value>)>;
const FULL: &str = "_full";

fn run(name: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let terms = ctx.say_terms()?;
    let vault = Context::from_env().ok()?;
    let store = vault.store();
    let path = ctx.root.join("work/proofs/records.jsonl");
    if args.flag("one-to-one") {
        let visible = ctx.business_visibility()?;
        let json = args.flag("json");
        let said = super::one_to_one::show(ctx, &store, visible, json);
        if json && said.code == 0 {
            return Some(said);
        }
        return super::said(said, &terms, super::Said::One);
    }
    if args.flag("prep") {
        let visible = ctx.business_visibility()?;
        let said = super::prep_page::run(ctx, &store, visible, &terms)?;
        return super::said(said, &terms, super::Said::One);
    }
    if args.flag("week-page") {
        return super::said(
            super::week_page::run(ctx, &store)?,
            &terms,
            super::Said::One,
        );
    }
    if let Some(draft) = args.text("check") {
        return super::claim_draft::check(args, ctx, &store, draft);
    }
    if args.flag("fill") {
        return super::month_fill::fill(args, ctx, &store);
    }
    if name == "work.proofs.list" || name == "work.proofs.view" {
        let show = ctx.business_visibility()?;
        if show && !super::unowned::utf8_stdout() {
            return None;
        }
        let month = args.text("month").unwrap_or("");
        if !month.is_empty() && !month_shape(month) {
            return super::said(
                refused("a month is written YYYY-MM"),
                &terms,
                super::Said::One,
            );
        }
        let rows = load(&store, &path)?;
        if super::proof_ids::needs_move(&ctx.root, &rows) {
            // #673: answer first, then move. An answer that is handed to
            // Python (`None`) must leave the store as it was.
            return careerbrew_vault::lock::with_lock(&path, || {
                let mut rows = load(&store, &path)?;
                let moved = match plan(&store, &ctx.root, &mut rows) {
                    Ok(moved) => moved,
                    Err(why) => return super::said(refused(why), &terms, super::Said::One),
                };
                let groups = query(args, rows.clone(), &terms, show)?;
                let shown = render(args, ctx, groups, &terms, show)?;
                match keep(&store, &ctx.root, &path, &rows, moved) {
                    Ok(()) => Some(shown),
                    Err(why) => super::said(refused(why), &terms, super::Said::One),
                }
            })
            .ok()?;
        }
        let groups = query(args, rows, &terms, show)?;
        return render(args, ctx, groups, &terms, show);
    }
    pin_clock(&ctx.root)?;
    let reason = clean(args.text("reason")?)?;
    if reason.is_empty() {
        let why = match args.text("field") {
            Some(_) => "a correction needs a reason",
            None => "retiring a proof needs a reason",
        };
        return super::said(refused(why), &terms, super::Said::One);
    }
    let result = careerbrew_vault::lock::with_lock(&path, || {
        let mut rows = load(&store, &path)?;
        let moved = match plan(&store, &ctx.root, &mut rows) {
            Ok(moved) => moved,
            Err(why) => return Some(refused(why)),
        };
        let id = args.text("id")?;
        // An old id is the plain hash: only the owner may look one up, or it
        // would confirm a guessed address.
        let mut found = rows.iter().position(|r| r["id"] == id);
        if found.is_none() && ctx.business_visibility()? {
            found = rows.iter().position(|r| r["old_id"] == id);
        }
        let Some(rec) = found.map(|at| &mut rows[at]) else {
            return Some(out(
                "error: no proof has this id (see careerbrew work proofs list) (breaks US-129)\n"
                    .into(),
                2,
            ));
        };
        if let (Some(field), Some(value)) = (args.text("field"), args.text("value")) {
            let value = clean(value)?;
            if correction(rec, field, value).is_none() {
                return Some(refused(&bad_correction(rec, field, value)?));
            }
        }
        let (action, text) = edit(rec, args, reason, &ctx.root)?;
        // An edit saves the records below: write them once.
        let moved = moved.map(|(key, changed)| (key, changed && action.is_none()));
        if let Err(why) = keep(&store, &ctx.root, &path, &rows, moved) {
            return Some(refused(why));
        }
        if let Some(action) = action {
            let data = rows.iter().map(to_canon).collect::<Vec<_>>();
            if store.write_jsonl(&path, &data).is_err() {
                return Some(super::rust14::cli_error(
                    ctx,
                    "work.proofs",
                    "oserror",
                    "could not save proof history",
                ));
            }
            super::rust18::emit(
                ctx,
                "work.proofs",
                &[
                    (
                        "action",
                        if action == "correct" {
                            "correct"
                        } else {
                            "retire"
                        },
                    ),
                    ("status", "ok"),
                ],
            );
        }
        Some(out(text, 0))
    })
    .ok()??;
    super::said(result, &terms, super::Said::One)
}

type Moved = Option<(Key, bool)>;

/// Moves names from before #673 in memory, and returns the key to `keep`
/// them with and whether a record changed. The caller holds the records lock.
fn plan(store: &Store, root: &Path, rows: &mut [Value]) -> Result<Moved, &'static str> {
    if !super::proof_ids::needs_move(root, rows) {
        return Ok(None);
    }
    let key = super::proof_ids::open(store, root, rows)?;
    let changed = super::proof_ids::migrate(rows, &key);
    Ok(Some((key, changed)))
}

/// Writes what `plan` moved: the key, the snapshot names, then the records.
fn keep(
    store: &Store,
    root: &Path,
    path: &Path,
    rows: &[Value],
    moved: Moved,
) -> Result<(), &'static str> {
    let Some((key, changed)) = moved else {
        return Ok(());
    };
    super::proof_ids::move_snapshots(store, root, &key)?;
    if changed {
        let data = rows.iter().map(to_canon).collect::<Vec<_>>();
        store
            .write_jsonl(path, &data)
            .map_err(|_| "could not save the new proof ids")?;
    }
    Ok(())
}

fn load(store: &Store, path: &Path) -> Option<Vec<Value>> {
    store
        .read_jsonl(path, false)
        .ok()?
        .iter()
        .map(|row| {
            let value = from_canon(row);
            // Preserve unknown fields and refuse a lossy numeric conversion.
            value["id"].as_str()?;
            (to_canon(&value) == *row
                || json_line(&to_canon(&value)).ok()? == json_line(row).ok()?)
            .then_some(value)
        })
        .collect()
}

fn clean(s: &str) -> Option<&str> {
    (!s.chars().any(|c| ('\u{1c}'..='\u{1f}').contains(&c))).then(|| s.trim())
}

fn corrections(row: &Value) -> usize {
    row["history"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|h| h["kind"] == "correct")
        .count()
}

const ROLES: [&str; 3] = ["led", "co-led", "executed"];
const STATUSES: [&str; 8] = [
    "shipped",
    "merged",
    "in-review",
    "draft",
    "poc",
    "research",
    "closed",
    "open",
];

fn day(raw: &str) -> Option<chrono::NaiveDate> {
    let text = clean(raw)?;
    let date = chrono::NaiveDate::parse_from_str(text, "%Y-%m-%d").ok()?;
    (date.to_string() == text && text.len() == 10 && !text.starts_with("0000")).then_some(date)
}

fn window(value: &str) -> Option<Value> {
    let (start, end) = if let Some((first, last)) = value.split_once("..") {
        (day(first)?, day(last)?)
    } else if value.len() == 7 {
        let first = day(&format!("{value}-01"))?;
        let last = first
            .checked_add_months(chrono::Months::new(1))?
            .pred_opt()?;
        (first, last)
    } else {
        let date = day(value)?;
        (date, date)
    };
    (start <= end).then(|| json!([start.to_string(), end.to_string()]))
}

fn correction(rec: &Value, field: &str, value: &str) -> Option<Value> {
    match field {
        "claim" if !value.is_empty() && value.chars().count() <= 2000 => (),
        "project" => (),
        "metric"
            if value.is_empty() || rec["metric_scope"].as_str().is_some_and(|s| !s.is_empty()) => {}
        "metric-scope" if !value.is_empty() || rec["metric"].as_str() == Some("") => (),
        "role" if ROLES.contains(&value) => (),
        "status" if STATUSES.contains(&value) => (),
        "when" => return window(value),
        "co-owners" => {
            let mut names = Vec::new();
            for part in value.split(',') {
                let name = clean(part)?;
                if !name.is_empty() && !names.contains(&name) {
                    names.push(name);
                }
            }
            return Some(json!(names));
        }
        _ => return None,
    }
    Some(json!(value))
}

fn refused(why: &str) -> Outcome {
    out(format!("error: {why} (breaks US-129)\n"), 2)
}

/// Python's month shape: four digits, then 01 to 12.
fn month_shape(month: &str) -> bool {
    let bytes = month.as_bytes();
    bytes.len() == 7
        && bytes[4] == b'-'
        && bytes[..4].iter().all(u8::is_ascii_digit)
        && bytes[5..].iter().all(u8::is_ascii_digit)
        && matches!(month[5..].parse(), Ok(1..=12u8))
}

/// Why Python refuses a value that `correction` turned down. `None` means
/// Python may accept it, so only Python decides.
fn bad_correction(rec: &Value, field: &str, value: &str) -> Option<String> {
    let token = super::rust19intake::proof_token(value);
    let choice = |list: &[&str]| {
        if value.is_empty() {
            (rec["verdict"] == "pass").then(|| format!("a proof with verdict pass needs a {field}"))
        } else {
            let known = list.contains(&token.as_str())
                || matches!(
                    token.as_str(),
                    "proof-of-concept" | "review" | "in-progress"
                )
                || token.contains("--")
                || !value.is_ascii();
            (!known).then(|| format!("{field} is one of: {}", list.join(", ")))
        }
    };
    let why = match field {
        "claim" => "a claim holds 1 to 2000 characters",
        "metric" => "a metric needs its scope: correct metric-scope first",
        "metric-scope" => "a metric needs its scope: correct metric to empty first",
        "role" => return choice(&ROLES),
        "status" => return choice(&STATUSES),
        "when" if value.is_empty() => "a day is written YYYY-MM-DD",
        "when" => super::rust19intake::window_refusal(&json!(value))?,
        _ => return None,
    };
    Some(why.to_owned())
}

fn edit(
    rec: &mut Value,
    args: &Parsed,
    reason: &str,
    root: &Path,
) -> Option<(Option<&'static str>, String)> {
    let now = careerbrew_teacher::now_local(root)
        .to_utc()
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, false);
    // The record's own id: the caller may have given an old one.
    let id = rec["id"].as_str()?.to_owned();
    let (action, history, text) = if let Some(field) = args.text("field") {
        let value = clean(args.text("value")?)?;
        let value = correction(rec, field, value)?;
        let key = field.replace('-', "_");
        let old = if field == "when" {
            json!([rec["start"], rec["end"]])
        } else {
            rec[&key].clone()
        };
        if old == value {
            return Some((
                None,
                format!("proof {id}: {field} already has this value; nothing changed\n"),
            ));
        }
        if field == "when" {
            rec["start"] = value[0].clone();
            rec["end"] = value[1].clone();
        } else {
            rec[&key] = value;
        }
        let count = corrections(rec) + 1;
        let entry = json!({"at":now,"kind":"correct","field":field,"old":old,"reason":reason});
        let message=format!("proof {id}: {field} corrected; the old value, the reason and the time are kept ({count} correction(s))\n");
        ("correct", entry, message)
    } else {
        if retired(rec)? {
            return Some((
                None,
                format!("proof {id}: already retired; nothing changed\n"),
            ));
        }
        rec["retired"] = json!({"at":now,"reason":reason});
        (
            "retire",
            json!({"at":now,"kind":"retire","reason":reason}),
            format!("proof {id}: retired; it stays in the store and readers skip it\n"),
        )
    };
    rec.as_object_mut()?
        .entry("history")
        .or_insert_with(|| json!([]))
        .as_array_mut()?
        .push(history);
    rec["updated_at"] = json!(now);
    Some((Some(action), text))
}

fn retired(row: &Value) -> Option<bool> {
    match &row["retired"] {
        Value::Null => Some(false),
        Value::Bool(b) => Some(*b),
        Value::Object(m) => Some(!m.is_empty()),
        _ => None,
    }
}

fn public(row: &Value) -> Option<Value> {
    let start = row["start"].as_str()?;
    let end = row["end"].as_str()?;
    if !start.is_empty() {
        day(start)?;
    }
    if !end.is_empty() {
        day(end)?;
    }
    let status = row["status"].as_str()?;
    let role = row["role"].as_str()?;
    if !(status.is_empty() || STATUSES.contains(&status))
        || !(role.is_empty() || ROLES.contains(&role))
        || !matches!(row["verdict"].as_str()?, "pass" | "fail" | "unjudged")
    {
        return None;
    }
    let sources = row["sources"].as_array()?;
    let snapshots = sources
        .iter()
        .filter(|s| s["snapshot"].as_str().is_some_and(|v| !v.is_empty()))
        .count();
    Some(json!({
        "id":row["id"],"month":start.chars().take(7).collect::<String>(),
        "status":status,"role":role,"verdict":row["verdict"],
        "round":row["round"].as_u64()?,"sources":sources.len(),"snapshots":snapshots,
        "metric":row["metric"].as_str().is_some_and(|s|!s.is_empty()),"corrections":corrections(row),"retired":retired(row)?,
        "when":if start==end {start.to_owned()}else{format!("{start}..{end}")},
    }))
}

/// The selected rows in their groups. With `show`, each row keeps the whole
/// record under `FULL`.
fn query(args: &Parsed, rows: Vec<Value>, terms: &[String], show: bool) -> Option<Groups> {
    let view = args.text("view");
    let month = args.text("month").unwrap_or("");
    if !month.is_empty() {
        day(&format!("{month}-01"))?;
    }
    let mut selected = Vec::new();
    let with_retired = args.flag("retired");
    for row in rows {
        if !with_retired && retired(&row)? {
            continue;
        }
        let start = row["start"].as_str()?;
        let end = row["end"].as_str()?;
        if !month.is_empty()
            && (start.is_empty() || start.get(..7)? > month || end.get(..7)? < month)
        {
            continue;
        }
        let project = row["project"].as_str()?;
        if args.text("project").is_some_and(|p| {
            !p.is_empty() && p.trim().to_lowercase() != project.trim().to_lowercase()
        }) {
            continue;
        }
        if view.is_some() && row["verdict"] != "pass" {
            continue;
        }
        if ["status", "role", "verdict"]
            .iter()
            .any(|key| args.text(key).is_some_and(|s| row[*key] != s))
        {
            continue;
        }
        let order = if start.is_empty() { "9999" } else { start };
        let sort = (order.to_owned(), row["id"].as_str()?.to_owned());
        let mut shown = public(&row)?;
        let mut full = row.clone();
        if view == Some("linkedin") {
            // Only shipped or merged work, each row with its privacy scan.
            if !matches!(row["status"].as_str(), Some("shipped" | "merged")) {
                continue;
            }
            let found = scan(&row, terms)?;
            let fields = shown.as_object_mut()?;
            fields.insert("privacy_scan".into(), json!("required"));
            fields.insert("findings".into(), json!(found));
            let fields = full.as_object_mut()?;
            fields.insert("privacy_scan".into(), json!("required"));
            fields.insert("findings".into(), json!(found));
        }
        if show {
            shown.as_object_mut()?.insert(FULL.into(), full);
        }
        selected.push((sort, project.to_owned(), shown));
    }
    selected.sort_by(|a, b| a.0.cmp(&b.0));
    let mut groups: Groups = vec![];
    match view {
        Some("promo") => {
            for role in ROLES {
                let rows = selected
                    .iter()
                    .filter(|r| r.2["role"] == role)
                    .map(|r| r.2.clone())
                    .collect::<Vec<_>>();
                if !rows.is_empty() {
                    groups.push((role.into(), rows));
                }
            }
        }
        Some("monthly") => {
            // Python's key: project, then start (no date first), then id.
            selected.sort_by_cached_key(|r| {
                let (start, id) = &r.0;
                let start = if start == "9999" { "" } else { start };
                (r.1.to_lowercase(), start.to_owned(), id.clone())
            });
            let mut names = std::collections::HashMap::new();
            for (_, project, row) in selected {
                let name = if project.is_empty() {
                    "(no project)".to_owned()
                } else {
                    project
                };
                let i = *names.entry(name.clone()).or_insert_with(|| {
                    let index = groups.len();
                    let label = if show {
                        name
                    } else {
                        format!("group {}", index + 1)
                    };
                    groups.push((label, vec![]));
                    index
                });
                groups[i].1.push(row);
            }
        }
        Some("linkedin") => {
            let rows: Vec<Value> = selected.into_iter().map(|r| r.2).collect();
            if !rows.is_empty() {
                // The group's name, "public", prints only to the owner.
                let name = if show { "public" } else { "group 1" };
                groups.push((name.into(), rows));
            }
        }
        None => groups.push((String::new(), selected.into_iter().map(|r| r.2).collect())),
        _ => return None,
    }
    Some(groups)
}

/// A row's extra lines on the owner's terminal (`cli._proof_line`).
fn owner_lines(row: &Value) -> Option<String> {
    let mut extra = vec![
        row["project"].as_str()?.to_owned(),
        row["claim"].as_str()?.to_owned(),
    ];
    let metric = row["metric"].as_str()?;
    if !metric.is_empty() {
        let scope = row["metric_scope"].as_str()?;
        extra.push(format!("metric: {metric} ({scope})"));
    }
    let owners = row["co_owners"]
        .as_array()?
        .iter()
        .map(Value::as_str)
        .collect::<Option<Vec<_>>>()?;
    if !owners.is_empty() {
        extra.push(format!("with {}", owners.join(", ")));
    }
    extra.retain(|part| !part.is_empty());
    if let Some(old) = row["old_id"].as_str() {
        extra.push(format!("old id {old}"));
    }
    let mut lines = format!("\n      {}", extra.join(" | "));
    for source in row["sources"].as_array()? {
        lines.push_str(&format!(
            "\n      {} (fetched {})",
            source["url"].as_str()?,
            source["fetched_at"].as_str()?
        ));
    }
    Some(lines)
}

/// `len(privacy.find_leaks(...))` over the text a LinkedIn post could take.
fn scan(row: &Value, terms: &[String]) -> Option<usize> {
    let mut parts = Vec::new();
    for key in ["claim", "project", "metric", "metric_scope"] {
        parts.push(row[key].as_str()?);
    }
    for owner in row["co_owners"].as_array()? {
        parts.push(owner.as_str()?);
    }
    Some(
        careerbrew_policy::canary::Rules::python()
            .find_leaks(&parts.join("\n"), terms)
            .len(),
    )
}

fn render(
    args: &Parsed,
    ctx: &Ctx,
    groups: Groups,
    terms: &[String],
    show: bool,
) -> Option<Outcome> {
    let month = args.text("month").unwrap_or("");
    let mut text = String::new();
    let mut data = Vec::new();
    let mut count = 0usize;
    let view = args.text("view");
    for (name, mut rows) in groups {
        count += rows.len();
        if view.is_some() {
            text.push_str(&format!("{name}: {}\n", rows.len()));
        }
        for row in &mut rows {
            let full = row.as_object_mut()?.remove(FULL);
            let when = row.as_object_mut()?.remove("when")?;
            let label = |key: &str, default: &str| {
                row[key]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .unwrap_or(default)
                    .to_owned()
            };
            text.push_str(&format!(
                "  {}  {:<22} {:<9} {:<8} {:<8} round {}  sources {}{}{}",
                row["id"].as_str()?,
                when.as_str()
                    .filter(|s| !s.is_empty())
                    .unwrap_or("(no date)"),
                label("status", "-"),
                label("role", "-"),
                row["verdict"].as_str()?,
                row["round"],
                row["sources"],
                if retired(row)? { "  retired" } else { "" },
                row.get("findings")
                    .map(|n| format!("  privacy scan: required ({n} finding(s))"))
                    .unwrap_or_default()
            ));
            if let Some(full) = full {
                text.push_str(&owner_lines(&full)?);
                *row = full;
            }
            text.push('\n');
        }
        data.push(json!({"name":name,"rows":rows}));
    }
    let result = if let Some(view) = view {
        text.push_str(&format!("{view} view: {count} judged proof(s)"));
        if !month.is_empty() {
            text.push_str(&format!(" in {month}"));
        }
        if view == "linkedin" {
            text.push_str(
                "; run careerbrew privacy scan --file <draft> before any of it leaves this machine",
            );
        }
        text.push('\n');
        json!({"view":view,"month":month,"count":count,"groups":data})
    } else {
        text.push_str(&format!("proofs: {count}"));
        if !show {
            text.push_str(
                " (claims, projects and links print only in your own terminal or the web app)",
            );
        }
        text.push('\n');
        json!({"count":count,"proofs":data[0]["rows"]})
    };
    if args.flag("json") {
        text = json_line(&to_canon(&result)).ok()?;
    } else {
        // A proof is one `say` text over several lines, so this refuses when
        // redacting line by line could differ. It runs before the event row.
        text = crate::say(text, terms)?;
    }
    if view.is_some() {
        emit_json(
            ctx,
            "work.proofs",
            &[
                ("action", quoted("view")),
                ("status", quoted("ok")),
                ("count", count.to_string()),
            ],
        );
    }
    Some(out(text, 0))
}
