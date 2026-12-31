//! The wire format is separate from this machine's encrypted receipt history.
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

pub type Result<T> = std::result::Result<T, &'static str>;
const BAD: &str =
    "Invalid lesson scores, export a fresh file with careerbrew sync export --scores <file>.";
const CATALOG: &str = "Restore the shipped AI curriculum and retry.";

#[derive(Deserialize)]
pub struct Topic {
    pub id: String,
    pub pattern: Option<String>,
    pub card_tag: Option<String>,
}

/// A plugin or an alternate checkout cannot extend the exit allowlist.
pub fn topics() -> Result<Vec<Topic>> {
    #[derive(Deserialize)]
    struct Course {
        areas: Vec<Topic>,
        platform_topics: Vec<Topic>,
    }
    let yaml = crate::json_yaml::yaml_read(include_str!(
        "../../../knowledge/curricula/ai-engineering/areas.yaml"
    ))
    .map_err(|_| CATALOG)?;
    let json = crate::json_yaml::json_write(&yaml).map_err(|_| CATALOG)?;
    let mut course: Course = serde_json::from_str(&json).map_err(|_| CATALOG)?;
    course.areas.extend(course.platform_topics);
    Ok(course.areas)
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Row {
    pub topic: String,
    pub score: u8,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    pub next: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Bundle {
    kind: String,
    version: u8,
    id: String,
    made: String,
    rows: Vec<Row>,
}

fn valid_id(id: &str) -> bool {
    id.len() == 16 && id.bytes().all(|b| b.is_ascii_hexdigit())
}

fn day(value: &str) -> bool {
    NaiveDate::parse_from_str(value, "%Y-%m-%d")
        .is_ok_and(|d| d.to_string() == value && value.len() == 10 && !value.starts_with("0000"))
}

fn check_rows(rows: &[Row]) -> Result<()> {
    let catalog = topics()?;
    let mut seen = BTreeSet::new();
    for row in rows {
        if row.score > 100
            || !seen.insert(&row.topic)
            || !catalog.iter().any(|a| a.id == row.topic)
            || row.next.as_deref().is_some_and(|n| !day(n))
        {
            return Err(BAD);
        }
    }
    Ok(())
}

impl Bundle {
    fn check(&self) -> Result<()> {
        if self.kind != "lesson-scores"
            || self.version != 1
            || !valid_id(&self.id)
            || !day(&self.made)
        {
            return Err(BAD);
        }
        check_rows(&self.rows)
    }

    fn encode(&self) -> Result<Vec<u8>> {
        self.check()?;
        serde_json::to_vec(self).map_err(|_| BAD)
    }
}

fn decode(bytes: &[u8]) -> Result<Bundle> {
    // Struct deserializers also accept positional arrays. Require objects,
    // then deserialize the original bytes so duplicate fields are errors.
    let shape: Value = serde_json::from_slice(bytes).map_err(|_| BAD)?;
    if shape.get("from").is_some() && shape.get("payload").is_some() {
        return Err("For settings use careerbrew sync import <file> without --scores.");
    }
    if !shape["rows"]
        .as_array()
        .is_some_and(|rows| rows.iter().all(Value::is_object))
    {
        return Err(BAD);
    }
    let bundle: Bundle = serde_json::from_slice(bytes).map_err(|_| BAD)?;
    bundle.check()?;
    Ok(bundle)
}
use crate::transfer::Context;
use std::path::Path;

pub const RECORD: &str = "teach/lesson-scores.json";
const LOCAL:&str="Cannot read the lesson score record, restore it or delete teach/lesson-scores.json and import again.";
const SAVE: &str = "Cannot save the lesson score record, check the data folder and try again.";
const DEST: &str = "Choose a new writable score file outside the data folder.";

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Record {
    pub rows: Vec<Row>,
    pub files: BTreeMap<String, BTreeSet<String>>,
    // Local only. Log position disambiguates two events in the same second.
    pub mastered: BTreeMap<String, (String, usize)>,
}

pub fn read(root: &Path) -> Result<Record> {
    let path = root.join(RECORD);
    if root.join("teach").is_symlink() || path.is_symlink() {
        return Err(LOCAL);
    }
    if !path.try_exists().map_err(|_| LOCAL)? {
        return Ok(Record::default());
    }
    let ctx = Context::from_env().map_err(|_| LOCAL)?;
    if ctx.root != root {
        return Err(LOCAL);
    }
    let text = ctx
        .store()
        .read_text_nofollow(&path, false)
        .map_err(|_| LOCAL)?;
    let record: Record = serde_json::from_str(&text).map_err(|_| LOCAL)?;
    check_rows(&record.rows).map_err(|_| LOCAL)?;
    let catalog = topics()?;
    if record.files.is_empty()
        || record
            .files
            .iter()
            .any(|(id, days)| !valid_id(id) || days.is_empty() || days.iter().any(|d| !day(d)))
        || record.mastered.iter().any(|(id, (at, _))| {
            !catalog.iter().any(|a| a.id == *id) || crate::clock::aware_at(at).is_none()
        })
    {
        return Err(LOCAL);
    }
    Ok(record)
}

fn remember(
    ctx: &Context,
    bundle: Bundle,
    today: &str,
    import: Option<(&str, usize)>,
) -> Result<()> {
    let path = ctx.root.join(RECORD);
    if ctx.root.join("teach").is_symlink() {
        return Err(SAVE);
    }
    let _lock = crate::lock::acquire_parent(&path).map_err(|_| SAVE)?;
    let mut record = read(&ctx.root)?;
    record
        .files
        .entry(bundle.id)
        .or_default()
        .insert(today.into());
    if let Some((at, position)) = import {
        for row in &bundle.rows {
            if row.score == 100 {
                record
                    .mastered
                    .entry(row.topic.clone())
                    .or_insert_with(|| (at.into(), position));
            }
        }
        record.rows = bundle.rows;
    }
    let text = serde_json::to_string(&record).map_err(|_| SAVE)?;
    ctx.store().write_text(&path, &text).map_err(|_| SAVE)
}

pub fn export(ctx: &Context, path: &Path, key: &str, today: &str, rows: Vec<Row>) -> Result<()> {
    use std::io::Write;
    crate::keyfile::require_outside_data_root(path, &ctx.root).map_err(|_| DEST)?;
    let random = uuid::Uuid::new_v4().as_u128();
    let bundle = Bundle {
        kind: "lesson-scores".into(),
        version: 1,
        // The outer 32 bits at each end skip the UUID version and variant.
        id: format!("{:08x}{:08x}", random >> 96, random & 0xffff_ffff),
        made: today.into(),
        rows,
    };
    let token = crate::cipher(Some(key))
        .map_err(|_| PAIR)?
        .encrypt(&bundle.encode()?);
    let mut file = tempfile::NamedTempFile::new_in(path.parent().ok_or(DEST)?).map_err(|_| DEST)?;
    file.write_all(token.as_bytes()).map_err(|_| DEST)?;
    file.persist_noclobber(path).map_err(|_| DEST)?;
    if let Err(e) = remember(ctx, bundle, today, None) {
        let _ = std::fs::remove_file(path);
        return Err(e);
    }
    Ok(())
}

pub const PAIR: &str =
    "Run careerbrew pair init on one machine and careerbrew pair join <key> on the other.";
pub fn import(ctx: &Context, path: &Path, key: &str, today: &str, at: &str) -> Result<()> {
    crate::keyfile::require_outside_data_root(path, &ctx.root)
        .map_err(|_| "Choose a score file outside the data folder.")?;
    let token = std::fs::read_to_string(path)
        .map_err(|_| "Choose a readable encrypted lesson score file.")?;
    let cipher = crate::cipher(Some(key)).map_err(|_| PAIR)?;
    let plain = crate::decrypt_like_python(&cipher, &token)
        .map_err(|_| "Check the pairing key and copy the complete score file again.")?;
    let bundle = decode(&plain)?;
    let position = ctx
        .store()
        .read_jsonl(&ctx.root.join("teach/steps.jsonl"), false)
        .map_err(|_| "Repair the lesson log before importing scores.")?
        .len();
    remember(ctx, bundle, today, Some((at, position)))
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn closed_in_both_directions() {
        let good = json!({"kind":"lesson-scores","version":1,"made":"2028-02-29",
          "id":"abcdef0123456789","rows":[{"topic":"context","score":100,"next":null}]});
        let read = |v: &Value| decode(v.to_string().as_bytes());
        let valid = read(&good).unwrap();
        assert_eq!(serde_json::to_value(&valid).unwrap(), good);
        for (pointer, bad) in [
            ("/version", json!(2)),
            ("/kind", json!("settings")),
            ("/made", json!("2027-02-29")),
            ("/id", json!("zzzzzzzzzzzzzzzz")),
            ("/rows/0/topic", json!("mockco-planet")),
            ("/rows/0/score", json!(101)),
            ("/rows/0/score", json!(-1)),
            ("/rows/0/score", json!("100")),
            ("/rows/0/score", json!(5.5)),
            ("/rows/0/next", json!("2027-02-01T00:00:00Z")),
            ("/rows/0", json!(["context", 100, null])),
        ] {
            let mut v = good.clone();
            *v.pointer_mut(pointer).unwrap() = bad;
            assert!(read(&v).is_err(), "{pointer}");
        }
        for pointer in ["", "/rows/0"] {
            let mut v = good.clone();
            v.pointer_mut(pointer).unwrap()["note"] = json!("mockco");
            assert!(read(&v).is_err());
        }
        let mut missing = good;
        missing["rows"][0].as_object_mut().unwrap().remove("next");
        assert!(read(&missing).is_err());
        let mut bad = valid;
        bad.rows[0].topic = "mockco".into();
        assert!(bad.encode().is_err());
    }
}
