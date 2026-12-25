//! Repository exercise gate. Only a registered ID and its declared function
//! can select a reference. YAML source strings are never evaluated here.
use crate::{decide, reference, runner};
use serde_json::{Map, Value};
use std::collections::BTreeSet;
use std::path::Path;
use yaml_rust2::{Yaml, YamlLoader};

fn json(y: &Yaml) -> Result<Value, String> {
    Ok(match y {
        Yaml::Null => Value::Null,
        Yaml::Boolean(v) => Value::Bool(*v),
        Yaml::Integer(v) => Value::from(*v),
        Yaml::Real(s) => serde_json::from_str(s).map_err(|_| "invalid float")?,
        Yaml::String(s) => Value::String(s.clone()),
        Yaml::Array(a) => Value::Array(a.iter().map(json).collect::<Result<_, _>>()?),
        Yaml::Hash(h) => {
            let mut out = Map::new();
            for (k, v) in h {
                out.insert(k.as_str().ok_or("non-text key")?.to_owned(), json(v)?);
            }
            Value::Object(out)
        }
        _ => return Err("unsupported YAML value".into()),
    })
}

pub fn read(path: &Path) -> Result<Value, String> {
    let text = std::fs::read_to_string(path).map_err(|_| "cannot read exercise")?;
    // PyYAML drops one byte-order mark; `yaml-rust2` keeps it in the first key.
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    let docs = YamlLoader::load_from_str(text).map_err(|_| "invalid exercise YAML")?;
    let [doc] = docs.as_slice() else {
        return Err("expected one exercise document".into());
    };
    json(doc)
}

pub fn load(dir: &Path) -> Result<Vec<Value>, String> {
    let mut paths = vec![];
    for entry in std::fs::read_dir(dir).map_err(|_| "cannot open curriculum")? {
        let path = entry.map_err(|_| "cannot read curriculum entry")?.path();
        if path.extension().is_some_and(|s| s == "yaml") {
            paths.push(path)
        }
    }
    paths.sort();
    paths.iter().map(|path| read(path)).collect()
}

pub fn check_all(rows: &[Value], language: &runner::Language) -> Result<Vec<String>, String> {
    let mut ids = BTreeSet::new();
    let mut orders = BTreeSet::new();
    let mut problems = vec![];
    let refs = reference::all();
    let classic = rows.iter().filter(|row| {
        !row["pattern"]
            .as_str()
            .is_some_and(|p| decide::AI_PATTERNS.contains(&p))
    });
    for row in classic {
        let id = row["id"].as_str().ok_or("missing exercise id")?;
        let order = row["order"].as_i64().ok_or("missing exercise order")?;
        if !ids.insert(id) {
            problems.push(format!("{id}: duplicate id"))
        }
        if !orders.insert(order) {
            problems.push(format!("{id}: duplicate order {order}"))
        }
        let Some(item) = refs
            .iter()
            .find(|r| r.id == id && r.function == row["function"])
        else {
            problems.push(format!("{id}: no native reference for function"));
            continue;
        };
        if item.time.is_some() != row.get("scale").is_some() {
            problems.push(format!("{id}: scale specification and generator disagree"));
            continue;
        }
        let mut ex = row.clone();
        if ex.get("solution").is_some() {
            ex["solution"] = Value::String(reference::REFERENCE_CODE.into())
        }
        problems.extend(
            runner::validate(language, &ex)?
                .into_iter()
                .map(|p| format!("{id}: {p}")),
        );
    }
    for r in refs {
        if !ids.contains(r.id) {
            problems.push(format!("{}: missing exercise", r.id))
        }
    }
    Ok(problems)
}
