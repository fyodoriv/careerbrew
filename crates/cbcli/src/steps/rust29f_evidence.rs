//! The watcher turn's evidence source (`watch._src_evidence`, #1835): the
//! marked feed events join the saved evidence, and today's evidence joins
//! today's results.
use super::{absent, key};
use crate::steps::Ctx;
use careerbrew_day::results::{self, VERSION_FIELDS};
use careerbrew_vault::canon::Canon;
use careerbrew_vault::store::Store;
use serde_json::Value;

/// What the source adds, read before the turn's first write.
#[derive(Default)]
pub(super) struct Evidence {
    /// The marked feed events as evidence rows.
    found: Vec<Canon>,
    /// Today's result rows of the saved evidence once `found` is in it.
    rows: Vec<Value>,
    /// The rows today's results do not hold in this version yet.
    pub(super) added: usize,
}

/// The same id and no other version of it.
fn same(held: &Value, row: &Value) -> bool {
    held["id"] == row["id"]
        && VERSION_FIELDS
            .iter()
            .all(|name| held.get(name) == row.get(name))
}

/// None for a saved event or evidence row Python would read another way.
pub(super) fn plan(ctx: &Ctx, store: &Store<'_>, day: chrono::NaiveDate) -> Option<Evidence> {
    let root = ctx.root.as_path();
    let rows = |rel: &str| {
        let path = root.join(rel);
        if absent(&path) {
            return Some(Vec::new());
        }
        store.read_jsonl(&path, false).ok()
    };
    let events = rows("work/feed/events.jsonl")?
        .into_iter()
        .map(|row| match crate::steps::rust14::get(&row, "id") {
            Some(Canon::Str(id)) => Some((id.clone(), row)),
            _ => None,
        })
        .collect::<Option<Vec<_>>>()?;
    let mut found = crate::steps::rust28b2_collect::feed_evidence(&events)?;
    let value = careerbrew_setup::value::from_canon;
    let mut saved: Vec<Value> = rows("work/evidence.jsonl")?.iter().map(value).collect();
    for item in &found {
        let item = value(item);
        match saved.iter_mut().find(|held| held["id"] == item["id"]) {
            None => saved.push(item),
            Some(held) if !same(held, &item) => *held = item,
            Some(_) => {}
        }
    }
    let rows = results::evidence_rows(&saved, day);
    let held = results::load(root, day).ok()?;
    let added = rows
        .iter()
        .filter(|row| !held.iter().any(|held| same(held, row)))
        .count();
    // `now_utc().isoformat(timespec="seconds")`.
    let at = crate::steps::rust18::py_now(ctx)?
        .to_utc()
        .format("%Y-%m-%dT%H:%M:%S+00:00")
        .to_string();
    for item in &mut found {
        let Canon::Map(pairs) = item else {
            return None;
        };
        pairs.push((key("collected_at"), Canon::Str(at.clone())));
    }
    Some(Evidence { found, rows, added })
}

impl Evidence {
    /// `evidence.collect`: the new evidence rows.
    pub(super) fn collect(&self, ctx: &Ctx, store: &Store<'_>) -> Option<usize> {
        let path = ctx.root.join("work/evidence.jsonl");
        let lock = ctx.root.join("work/.evidence.jsonl.lock");
        super::touch(&lock)?;
        if self.found.is_empty() {
            return Some(0);
        }
        let (new, _) = store
            .upsert_jsonl(&path, &self.found, VERSION_FIELDS)
            .ok()?;
        Some(new)
    }

    /// Today's evidence joins today's results; the rows that changed.
    pub(super) fn append(&self, ctx: &Ctx, day: &str) -> Option<usize> {
        if self.rows.is_empty() {
            return Some(0);
        }
        results::append(&ctx.root, &self.rows, day.parse().ok()?).ok()
    }
}
