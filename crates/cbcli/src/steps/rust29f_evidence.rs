//! The watcher turn's evidence source (`watch._src_evidence`, #1835): the
//! marked feed events join the saved evidence, and today's evidence joins
//! today's results. With a configured connector the source is the whole of
//! `evidence.collect`, as `work collect` runs it.
use super::{absent, key};
use crate::steps::Ctx;
use careerbrew_day::results::{self, VERSION_FIELDS};
use careerbrew_vault::canon::Canon;
use careerbrew_vault::store::Store;
use serde_json::Value;
use std::path::Path;

/// What the source adds. The plan only checks and counts: the writes read the
/// files again, so a mark taken back meanwhile is not saved (`feed.mark`).
#[derive(Default)]
pub(super) struct Evidence {
    /// A work turn runs the source.
    pub(super) runs: bool,
    /// The rows today's results do not hold in this version yet.
    pub(super) added: usize,
    /// `work/connectors.yaml` names a connector.
    pub(super) connectors: bool,
}

/// Whether `work/connectors.yaml` names a connector. None for another shape.
pub(in crate::steps) fn connector_configured(store: &Store<'_>, root: &Path) -> Option<bool> {
    let path = root.join("work/connectors.yaml");
    if absent(&path) {
        return Some(false);
    }
    match store.read_yaml(&path, Canon::Null, false).ok()? {
        Canon::Null => Some(false),
        saved @ Canon::Map(_) => match crate::steps::rust14::get(&saved, "connectors") {
            None => Some(false),
            Some(Canon::List(rows)) => Some(!rows.is_empty()),
            Some(_) => None,
        },
        _ => None,
    }
}

/// The same id and no other version of it.
fn same(held: &Value, row: &Value) -> bool {
    held["id"] == row["id"]
        && VERSION_FIELDS
            .iter()
            .all(|name| held.get(name) == row.get(name))
}

/// The rows of one file, none when it is not there.
fn rows(store: &Store<'_>, root: &Path, rel: &str) -> Option<Vec<Canon>> {
    let path = root.join(rel);
    if absent(&path) {
        return Some(Vec::new());
    }
    store.read_jsonl(&path, false).ok()
}

/// `feed.evidence_items`, each row with its `collected_at`.
fn found(ctx: &Ctx, store: &Store<'_>) -> Option<Vec<Canon>> {
    let events = rows(store, &ctx.root, "work/feed/events.jsonl")?
        .into_iter()
        .map(|row| match crate::steps::rust14::get(&row, "id") {
            Some(Canon::Str(id)) => Some((id.clone(), row)),
            _ => None,
        })
        .collect::<Option<Vec<_>>>()?;
    let mut found = crate::steps::rust28b2_collect::feed_evidence(&events)?;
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
    Some(found)
}

fn saved(ctx: &Ctx, store: &Store<'_>) -> Option<Vec<Value>> {
    let rows = rows(store, &ctx.root, "work/evidence.jsonl")?;
    Some(
        rows.iter()
            .map(careerbrew_setup::value::from_canon)
            .collect(),
    )
}

/// None for a saved event or evidence row Python would read another way.
pub(super) fn plan(ctx: &Ctx, store: &Store<'_>, day: chrono::NaiveDate) -> Option<Evidence> {
    let mut saved = saved(ctx, store)?;
    for item in found(ctx, store)? {
        let item = careerbrew_setup::value::from_canon(&item);
        match saved.iter_mut().find(|held| held["id"] == item["id"]) {
            None => saved.push(item),
            Some(held) if !same(held, &item) => *held = item,
            Some(_) => {}
        }
    }
    let held = results::load(&ctx.root, day).ok()?;
    let added = results::evidence_rows(&saved, day)
        .iter()
        .filter(|row| !held.iter().any(|held| same(held, row)))
        .count();
    Some(Evidence {
        runs: true,
        added,
        connectors: connector_configured(store, &ctx.root)?,
    })
}

impl Evidence {
    /// `evidence.collect` with its connectors, which logs its own rows. The
    /// count is the new evidence rows.
    pub(super) fn collect_connectors(&self, ctx: &Ctx) -> Option<usize> {
        let step = || crate::steps::rust28b2_collect::collect_step(ctx, &mut || ());
        let (new, _) = crate::steps::rust16::keeping_clock(step).flatten()?;
        usize::try_from(new).ok()
    }

    /// `evidence.collect` with no connector: the new evidence rows.
    pub(super) fn collect(&self, ctx: &Ctx, store: &Store<'_>) -> Option<usize> {
        let path = ctx.root.join("work/evidence.jsonl");
        let lock = ctx.root.join("work/.evidence.jsonl.lock");
        super::touch(&lock)?;
        if !self.runs {
            return Some(0);
        }
        let found = found(ctx, store)?;
        if found.is_empty() {
            return Some(0);
        }
        let (new, _) = store.upsert_jsonl(&path, &found, VERSION_FIELDS).ok()?;
        Some(new)
    }

    /// Today's evidence joins today's results; the rows that changed.
    pub(super) fn append(&self, ctx: &Ctx, store: &Store<'_>, day: &str) -> Option<usize> {
        if !self.runs {
            return Some(0);
        }
        let day: chrono::NaiveDate = day.parse().ok()?;
        let rows = results::evidence_rows(&saved(ctx, store)?, day);
        if rows.is_empty() {
            return Some(0);
        }
        results::append(&ctx.root, &rows, day).ok()
    }
}
