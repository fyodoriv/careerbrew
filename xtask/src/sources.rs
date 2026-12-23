//! Check citations and review dates in the knowledge set. Preserve YAML source order.
use careerbrew_setup::value::from_canon;
use careerbrew_vault::{canon::Canon, json_yaml::yaml_read};
use chrono::{Local, NaiveDate};
use serde_json::Value;
use std::{collections::HashSet, env, fs, io, path::Path, process::ExitCode};

fn read(path: &Path) -> io::Result<Canon> {
    yaml_read(&fs::read_to_string(path)?).map_err(io::Error::other)
}

fn rows(errors: &mut Vec<String>, path: &str, key: &str) -> io::Result<Vec<(String, Value)>> {
    if !Path::new(path).exists() {
        errors.push(format!("{path}: missing (fix: create it)"));
        return Ok(vec![]);
    }
    let mut out = Vec::new();
    if let Canon::Map(fields) = read(Path::new(path))? {
        for (name, items) in fields {
            if name != Canon::Str(key.into()) {
                continue;
            }
            if let Canon::Map(items) = items {
                for (id, item) in items {
                    if let Canon::Str(id) = id {
                        out.push((id, from_canon(&item)))
                    }
                }
            } else if let Canon::List(items) = items {
                for item in items {
                    let value = from_canon(&item);
                    out.push((value["id"].as_str().unwrap_or("None").to_owned(), value))
                }
            }
        }
    }
    Ok(out)
}

fn list(value: &Value) -> &[Value] {
    value.as_array().map(Vec::as_slice).unwrap_or_default()
}

fn need(errors: &mut Vec<String>, known: &HashSet<&str>, label: &str, item: &Value) {
    let ids = list(&item["sources"]);
    if ids.is_empty() {
        errors.push(format!(
            "{label}: no sources (fix: add \x60sources: [<id from knowledge/sources.yaml>]\x60)"
        ))
    }
    for id in ids {
        let id = id.as_str().unwrap_or("None");
        if !known.contains(id) {
            errors.push(format!(
                "{label}: unknown source id '{id}' (fix: add it to knowledge/sources.yaml)"
            ))
        }
    }
}

fn companies(extra: bool) -> io::Result<Vec<std::path::PathBuf>> {
    let mut files = Vec::new();
    for dir in ["companies", "companies-extra"] {
        if !extra && dir != "companies" {
            continue;
        }
        let path = Path::new("knowledge").join(dir);
        if path.is_dir() {
            for entry in fs::read_dir(path)? {
                let p = entry?.path();
                if p.extension().is_some_and(|ext| ext == "yaml") {
                    files.push(p)
                }
            }
        }
    }
    files.sort();
    Ok(files)
}

pub fn check() -> io::Result<ExitCode> {
    let mut errors = Vec::new();
    let extra = env::var("CAREERBREW_EXTRA_KNOWLEDGE").as_deref() != Ok("0");
    let mut sources = rows(&mut errors, "knowledge/sources.yaml", "sources")?;
    let more = Path::new("knowledge").join("sources-extra.yaml");
    if extra && more.is_file() {
        for (id, value) in rows(&mut errors, more.to_str().unwrap(), "sources")? {
            if let Some((_, prior)) = sources.iter_mut().find(|(name, _)| *name == id) {
                *prior = value
            } else {
                sources.push((id, value))
            }
        }
    }
    let mut known = HashSet::new();
    for (id, s) in &sources {
        known.insert(id.as_str());
        if s["title"].as_str().unwrap_or_default().is_empty()
            || !s["url"]
                .as_str()
                .unwrap_or_default()
                .starts_with("https://")
        {
            errors.push(format!(
                "knowledge/sources.yaml: {id} needs a title and an https url"
            ))
        }
    }
    let today = Local::now().date_naive();
    let mut stale = 0;
    for (id, s) in &sources {
        let value = s["checked"].as_str().unwrap_or_default();
        if value.is_empty() {
            errors.push(format!("knowledge/sources.yaml: {id} has no \x60checked\x60 date (fix: rerun cargo xtask import-research)"));
            continue;
        }
        let Ok(date) = NaiveDate::parse_from_str(value, "%Y-%m-%d")
            .or_else(|_| NaiveDate::parse_from_str(value, "%Y%m%d"))
        else {
            errors.push(format!(
                "knowledge/sources.yaml: {id} checked date is not YYYY-MM-DD"
            ));
            continue;
        };
        let age = (today - date).num_days();
        if age > 180 {
            stale += 1;
            println!(
                "WARN  {id}: last checked {age} days ago (re-check: careerbrew research stale)"
            )
        }
    }
    for (id, rule) in rows(&mut errors, "knowledge/strategy.yaml", "rules")? {
        let label = format!("strategy rule {id}");
        if rule["text"].as_str().unwrap_or_default().is_empty() {
            errors.push(format!("{label}: no text"))
        }
        need(&mut errors, &known, &label, &rule);
    }
    for (id, goal) in rows(&mut errors, "config/goals.yaml", "metrics")? {
        need(&mut errors, &known, &format!("goal metric {id}"), &goal)
    }
    let steps = rows(&mut errors, "knowledge/interview/steps.yaml", "steps")?;
    for (id, step) in &steps {
        let label = format!("interview step {id}");
        if step["description"].as_str().unwrap_or_default().is_empty() {
            errors.push(format!("{label}: no description"))
        }
        if list(&step["evaluated"]).len() < 3 {
            errors.push(format!("{label}: needs >= 3 evaluated points"))
        }
        for kind in ["tip", "trap"] {
            let items = list(&step[format!("{kind}s")]);
            if items.len() < 3 {
                errors.push(format!("{label}: needs >= 3 {kind}s"))
            }
            for (n, item) in items.iter().enumerate() {
                need(
                    &mut errors,
                    &known,
                    &format!("{label} {kind} {}", n + 1),
                    item,
                )
            }
        }
        need(&mut errors, &known, &label, step);
    }
    let files = companies(extra)?;
    for file in &files {
        let c = from_canon(&read(file)?);
        let label = format!("company {}", file.file_stem().unwrap().to_string_lossy());
        need(&mut errors, &known, &label, &c);
        if let Some(fields) = c.as_object() {
            let mut keys = fields
                .keys()
                .filter(|k| *k == "remote_policy" || k.ends_with("_presence"))
                .collect::<Vec<_>>();
            keys.sort();
            for key in keys {
                need(&mut errors, &known, &format!("{label} {key}"), &c[key]);
            }
        }
        for (i, item) in list(&c["loop"]).iter().enumerate() {
            let name = format!("{label} loop {}", i + 1);
            if !steps.iter().any(|(k, _)| item["step"] == *k) {
                let id = item["step"]
                    .as_str()
                    .map_or("None".into(), |s| format!("'{s}'"));
                errors.push(format!("{name}: unknown step {id}"))
            }
            need(&mut errors, &known, &name, item)
        }
        if c["ai_policy"].as_object().is_some_and(|m| !m.is_empty()) {
            need(
                &mut errors,
                &known,
                &format!("{label} ai_policy"),
                &c["ai_policy"],
            )
        }
        for (i, tip) in list(&c["company_tips"]).iter().enumerate() {
            need(&mut errors, &known, &format!("{label} tip {}", i + 1), tip)
        }
    }
    for error in &errors {
        println!("FAIL  {error}")
    }
    println!("check-sources: {} sources ({stale} stale), {} interview steps, {} companies, {} problem(s)",sources.len(),steps.len(),files.len(),errors.len());
    Ok(if errors.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}
