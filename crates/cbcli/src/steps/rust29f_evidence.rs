//! The watcher turn's evidence source (`watch._src_evidence`, #1835): the
//! marked feed events join the saved evidence, and today's evidence joins
//! today's results.
use super::{absent, key};
use crate::steps::rust28b2_collect::GitRead;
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
    /// The local git repositories of `work/sources.yaml`, and whether a
    /// connector is configured.
    git: GitRead,
}

/// The same id and no other version of it.
fn version(row: &Value) -> (&Value, [Option<&Value>; VERSION_FIELDS.len()]) {
    (
        &row["id"],
        std::array::from_fn(|i| row.get(VERSION_FIELDS[i])),
    )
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
fn found(ctx: &Ctx, store: &Store<'_>, git: Vec<Canon>) -> Option<Vec<Canon>> {
    let events = rows(store, &ctx.root, "work/feed/events.jsonl")?
        .into_iter()
        // Older feed events can lack an ID. Only marked events need an
        // evidence key. Keep rejecting malformed rows and non-text IDs.
        .filter(|row| {
            use crate::steps::rust14::get;
            !matches!(row, Canon::Map(_))
                || get(row, "id").is_some()
                || get(row, "evidence").is_some_and(careerbrew_day::inbox::truthy)
        })
        .map(|row| match crate::steps::rust14::get(&row, "id") {
            Some(Canon::Str(id)) => Some((id.clone(), row)),
            _ => None,
        })
        .collect::<Option<Vec<_>>>()?;
    let mut found = git;
    found.extend(crate::steps::rust28b2_collect::feed_evidence(&events)?);
    // The moment of this read, not the one the turn started at.
    let at = crate::steps::rust28b2_collect::read_stamp();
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
    // One row per id, the last copy, as the upsert leaves the file.
    let mut saved = careerbrew_vault::store::index_rows(
        self::saved(ctx, store)?,
        |row| Ok::<_, ()>(row["id"].clone()),
        |_| {},
    )
    .ok()?;
    // The saved events and results are read before `git` starts.
    found(ctx, store, Vec::new())?;
    let held = results::load(&ctx.root, day).ok()?;
    // Every check of `work collect` comes before its first `git` call.
    let ready = || crate::steps::rust28b2_collect::turn_ready(ctx);
    let git = crate::steps::rust28b2_collect::git_sources(&ctx.root, store, &ready)?;
    if git.interrupted.is_some() {
        return Some(Evidence {
            git,
            ..Evidence::default()
        });
    }
    for item in found(ctx, store, git.rows_except(&[]))? {
        let item = careerbrew_setup::value::from_canon(&item);
        match saved.get_mut(&item["id"]) {
            None => {
                saved.insert(item["id"].clone(), item);
            }
            Some(held) if version(held) != version(&item) => *held = item,
            Some(_) => {}
        }
    }
    let saved = saved.into_values().collect::<Vec<_>>();
    let versions = held
        .iter()
        .map(version)
        .collect::<std::collections::HashSet<_>>();
    let added = results::evidence_rows(&saved, day)
        .iter()
        .filter(|row| !versions.contains(&version(row)))
        .count();
    Some(Evidence {
        runs: true,
        added,
        git,
    })
}

impl Evidence {
    /// Preserve earlier cache writes and events, but skip the evidence upsert.
    pub(super) fn interrupted(&self, ctx: &Ctx, store: &Store<'_>) -> Option<&'static str> {
        if self.git.interrupted.is_some() {
            crate::steps::rust28b2_collect::save_git(ctx, store, &self.git);
        }
        self.git.interrupted
    }

    /// A connector or `gh` is configured. Its rows are not known yet, so the
    /// log and inbox checks run before the first write.
    pub(super) fn collects(&self) -> bool {
        self.git.collects
    }

    /// New evidence rows and failed repositories, including cache writes.
    pub(super) fn collect(&self, ctx: &Ctx, store: &Store<'_>) -> Option<(usize, usize)> {
        let path = ctx.root.join("work/evidence.jsonl");
        let lock = ctx.root.join("work/.evidence.jsonl.lock");
        super::touch(&lock)?;
        if !self.runs {
            return Some((0, 0));
        }
        let (rows, errors) = crate::steps::rust28b2_collect::save_git(ctx, store, &self.git);
        // Python writes with no new row too: an id stored twice collapses.
        // The feed is read under the evidence lock, so a title or a personal
        // mark saved while this turn waits counts (#3309).
        let (new, _) = store
            .upsert_jsonl_with(&path, VERSION_FIELDS, |_| {
                found(ctx, store, rows).ok_or(careerbrew_vault::atomic::StoreError::Codec("feed"))
            })
            .ok()?;
        Some((new, errors))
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

#[test]
fn a_result_matches_any_saved_version_but_not_a_missing_field() {
    let first = serde_json::json!({"id":"a","title":null});
    let second = serde_json::json!({"id":"a","title":"later"});
    let held = [version(&first), version(&second)]
        .into_iter()
        .collect::<std::collections::HashSet<_>>();
    assert!(held.contains(&version(&first)));
    assert!(!held.contains(&version(&serde_json::json!({"id":"a"}))));
}
