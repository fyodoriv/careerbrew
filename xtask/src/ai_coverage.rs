//! `cargo xtask ai-coverage`: is every AI engineering area ready to study (docs/ai-engineering.md)?
use careerbrew_setup::value::yaml_read;
use serde_json::Value;
use std::{collections::HashSet, fs, path::Path, process::ExitCode};

const COURSE: &str = "knowledge/curricula/ai-engineering";
const OPEN: &[&str] = &["MIT", "Apache-2.0", "CC-BY-SA-4.0"];
const AREAS: usize = 10;

fn rows(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}
fn text(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}
fn read(path: &Path) -> Result<Value, String> {
    let body = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    yaml_read(&body).map_err(|e| format!("{}: {e}", path.display()))
}
fn folder(path: &Path) -> Result<Vec<Value>, String> {
    let mut files = fs::read_dir(path)
        .map_err(|e| format!("{}: {e}", path.display()))?
        .flatten()
        .map(|entry| entry.path())
        .filter(|file| file.extension().is_some_and(|ext| ext == "yaml"))
        .collect::<Vec<_>>();
    files.sort();
    files.iter().map(|file| read(file)).collect()
}

/// `url` is `base` or a page below it.
fn under(url: &str, base: &str) -> bool {
    !base.is_empty()
        && url
            .strip_prefix(base.trim_end_matches('/'))
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// Every guide link of a course exercise has an entry: a cloned guide, a checked site or link only.
fn check_links(guides: &Value, areas: &[Value], exercises: &[Value]) -> Result<(), String> {
    let repos = rows(&guides["guides"])
        .iter()
        .map(|guide| format!("https://github.com/{}", text(&guide["repo"])))
        .collect::<Vec<_>>();
    let checked = rows(&guides["links"])
        .iter()
        .filter(|link| !text(&link["licence"]).is_empty() && !text(&link["checked"]).is_empty());
    let sites = checked
        .chain(rows(&guides["link_only"]))
        .map(|link| text(&link["url"]))
        .collect::<Vec<_>>();
    for exercise in exercises {
        let pattern = text(&exercise["pattern"]);
        if !areas.iter().any(|area| text(&area["pattern"]) == pattern) {
            continue;
        }
        for guide in rows(&exercise["guides"]) {
            let url = text(&guide["url"]);
            if !repos.iter().any(|base| under(url, base))
                && !sites.iter().any(|base| under(url, base))
            {
                return Err(format!(
                    "guides.yaml: no entry for '{url}' (exercise '{}')",
                    text(&exercise["id"])
                ));
            }
        }
    }
    Ok(())
}

/// One report line per area and the number of ready areas.
fn report(root: &Path) -> Result<(Vec<String>, usize), String> {
    let course = root.join(COURSE);
    let areas = read(&course.join("areas.yaml"))?;
    let guides = read(&course.join("guides.yaml"))?;
    let drills = read(&root.join("knowledge/topics.yaml"))?;
    let exercises = folder(&root.join("knowledge/exercises"))?;
    let cards = folder(&root.join("knowledge/cards"))?;
    let concepts = read(&course.join("concepts.yaml"))?;
    let areas = rows(&areas["areas"]);
    if areas.len() != AREAS {
        return Err(format!(
            "areas.yaml: {} areas, expected {AREAS}",
            areas.len()
        ));
    }
    check_links(&guides, areas, &exercises)?;
    let mut lines = Vec::new();
    let mut ready = 0;
    let mut area_ids = HashSet::new();
    let mut drill_ids = HashSet::new();
    for area in areas {
        let id = text(&area["id"]);
        if !area_ids.insert(id) {
            return Err(format!("areas.yaml: area '{id}' is listed twice"));
        }
        let section = &area["course_section"];
        if !rows(&concepts["concepts"])
            .iter()
            .any(|concept| concept["section"] == *section)
        {
            return Err(format!(
                "concepts.yaml: no concept for section '{}'",
                text(section)
            ));
        }
        let pattern = text(&area["pattern"]);
        let mut own = exercises
            .iter()
            .filter(|e| !pattern.is_empty() && text(&e["pattern"]) == pattern)
            .collect::<Vec<_>>();
        own.sort_by_key(|e| e["order"].as_i64().unwrap_or(i64::MAX));
        let mut worked = false;
        for drill in rows(&area["drills"]) {
            if !drill_ids.insert(text(drill)) {
                return Err(format!(
                    "areas.yaml: drill '{}' is listed twice",
                    text(drill)
                ));
            }
            let item = rows(&drills["items"])
                .iter()
                .find(|item| item["id"] == *drill)
                .ok_or_else(|| format!("areas.yaml: {id}: unknown drill '{}'", text(drill)))?;
            worked |= text(&item["stage"]) == "worked";
        }
        let lesson = worked || own.first().is_some_and(|e| !text(&e["lesson"]).is_empty());
        let drill_count = rows(&area["drills"]).len();
        let card_count = cards
            .iter()
            .flat_map(|deck| rows(&deck["cards"]))
            .filter(|card| rows(&card["tags"]).contains(&area["card_tag"]))
            .count();
        let mut open = 0;
        for name in rows(&area["guides"]) {
            let guide = rows(&guides["guides"])
                .iter()
                .find(|guide| guide["name"] == *name)
                .ok_or_else(|| format!("areas.yaml: {id}: unknown guide '{}'", text(name)))?;
            open += usize::from(OPEN.contains(&text(&guide["licence"])));
        }
        let ok = lesson && (own.len() >= 4 || drill_count >= 4) && card_count >= 5 && open >= 1;
        ready += usize::from(ok);
        lines.push(format!(
            "{id}: lesson {} · practice {} exercise(s), {drill_count} drill(s) · cards {card_count} · guides {open} · {}",
            if lesson { "yes" } else { "no" },
            own.len(),
            if ok { "ready" } else { "not ready" },
        ));
    }
    Ok((lines, ready))
}

/// Exit 0: all areas ready; 1: fewer; 2: a file is missing or wrong.
pub fn command(root: &Path) -> ExitCode {
    match report(root) {
        Ok((lines, ready)) => {
            for line in lines {
                println!("{line}");
            }
            println!("ready: {ready} of {AREAS} areas");
            ExitCode::from(u8::from(ready < AREAS))
        }
        Err(error) => {
            eprintln!("ai-coverage: {error}");
            ExitCode::from(2)
        }
    }
}
