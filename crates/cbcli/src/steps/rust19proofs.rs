//! US-129. Only the public projection leaves the store on a pipe.
//! Owner output and the LinkedIn privacy scan still use Python.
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

fn run(name: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    // The native renderer only implements the restricted view.
    if matches!(name, "work.proofs.list" | "work.proofs.view") && ctx.plugins_grant_business() {
        return None;
    }
    let terms = ctx.say_terms()?;
    let vault = Context::from_env().ok()?;
    let store = vault.store();
    let path = ctx.root.join("work/proofs/records.jsonl");
    if name == "work.proofs.list" || name == "work.proofs.view" {
        if ctx.terminal() || args.text("view") == Some("linkedin") {
            return None;
        }
        let result = query(args, ctx, load(&store, &path)?)?;
        return if args.flag("json") {
            Some(result)
        } else {
            super::said(result, &terms, super::Said::Lines)
        };
    }
    pin_clock(&ctx.root)?;
    let reason = clean(args.text("reason")?)?;
    if reason.is_empty() {
        return None;
    }
    let result = careerbrew_vault::lock::with_lock(&path, || {
        let mut rows = load(&store, &path)?;
        let id = args.text("id")?;
        let Some(rec) = rows.iter_mut().find(|r| r["id"] == id) else {
            return Some(out(
                "error: no proof has this id (see careerbrew work proofs list) (breaks US-129)\n"
                    .into(),
                2,
            ));
        };
        let (action, text) = edit(rec, args, reason, &ctx.root)?;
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
            super::rust18::emit(ctx, "work.proofs", &[("action", action), ("status", "ok")]);
        }
        Some(out(text, 0))
    })
    .ok()??;
    super::said(result, &terms, super::Said::One)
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

fn edit(
    rec: &mut Value,
    args: &Parsed,
    reason: &str,
    root: &Path,
) -> Option<(Option<&'static str>, String)> {
    let now = careerbrew_teacher::now_local(root)
        .to_utc()
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, false);
    let id = args.text("id")?;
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

fn query(args: &Parsed, ctx: &Ctx, rows: Vec<Value>) -> Option<Outcome> {
    let view = args.text("view");
    let month = args.text("month").unwrap_or("");
    if !month.is_empty() {
        day(&format!("{month}-01"))?;
    }
    let mut selected = Vec::new();
    for row in rows {
        if !args.flag("retired") && retired(&row)? {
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
        if !project.is_ascii() {
            return None;
        }
        if args
            .text("project")
            .is_some_and(|p| !p.is_empty() && !p.trim().eq_ignore_ascii_case(project.trim()))
        {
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
        selected.push((sort, project.to_owned(), public(&row)?));
    }
    selected.sort_by(|a, b| a.0.cmp(&b.0));
    let mut groups: Vec<(String, Vec<Value>)> = vec![];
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
            selected.sort_by_cached_key(|r| r.1.to_ascii_lowercase());
            let mut names = std::collections::HashMap::new();
            for (_, project, row) in selected {
                let i = *names.entry(project).or_insert_with(|| {
                    let index = groups.len();
                    groups.push((format!("group {}", index + 1), vec![]));
                    index
                });
                groups[i].1.push(row);
            }
        }
        None => groups.push((String::new(), selected.into_iter().map(|r| r.2).collect())),
        _ => return None,
    }
    render(args, ctx, groups, month)
}

fn render(
    args: &Parsed,
    ctx: &Ctx,
    groups: Vec<(String, Vec<Value>)>,
    month: &str,
) -> Option<Outcome> {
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
            let when = row.as_object_mut()?.remove("when")?;
            let label = |key: &str, default: &str| {
                row[key]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .unwrap_or(default)
                    .to_owned()
            };
            text.push_str(&format!(
                "  {}  {:<22} {:<9} {:<8} {:<8} round {}  sources {}{}\n",
                row["id"].as_str()?,
                when.as_str()
                    .filter(|s| !s.is_empty())
                    .unwrap_or("(no date)"),
                label("status", "-"),
                label("role", "-"),
                row["verdict"].as_str()?,
                row["round"],
                row["sources"],
                if retired(row)? { "  retired" } else { "" }
            ));
        }
        data.push(json!({"name":name,"rows":rows}));
    }
    let result = if let Some(view) = view {
        text.push_str(&format!("{view} view: {count} judged proof(s)"));
        if !month.is_empty() {
            text.push_str(&format!(" in {month}"));
        }
        text.push('\n');
        json!({"view":view,"month":month,"count":count,"groups":data})
    } else {
        text.push_str(&format!("proofs: {count} (claims, projects and links print only in your own terminal or the web app)\n"));
        json!({"count":count,"proofs":data[0]["rows"]})
    };
    if args.flag("json") {
        text = json_line(&to_canon(&result)).ok()?;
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
