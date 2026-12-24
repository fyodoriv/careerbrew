//! `cargo xtask ai-coverage`: is every AI engineering area ready to study (docs/ai-engineering.md)?
use careerbrew_setup::value::yaml_read;
use chrono::NaiveDate;
use serde_json::Value;
use std::{collections::HashSet, fs, path::Path, process::ExitCode};

const COURSE: &str = "knowledge/curricula/ai-engineering";
const OPEN: &[&str] = &["MIT", "Apache-2.0", "CC-BY-SA-4.0"];
const AREAS: usize = 10;
/// The platform around an agent. Each topic needs something the learner is graded on.
const PLATFORM: [&str; 4] = [
    "mcp-servers",
    "agent-memory",
    "llm-gateways",
    "cloud-ai-hosting",
];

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

/// Why a card's `sources` do not hold up, or None: at least one row, each with an `https://` page
/// and the day someone read it.
fn source_problem(card: &Value) -> Option<String> {
    let sources = rows(&card["sources"]);
    if sources.is_empty() {
        return Some("no source".into());
    }
    for source in sources {
        let url = text(&source["url"]);
        let host = url
            .strip_prefix("https://")
            .and_then(|rest| rest.split('/').next())
            .unwrap_or_default();
        let named = host.contains('.') && host.split('.').all(|part| !part.is_empty());
        if !named || url.contains(char::is_whitespace) {
            return Some(format!("'{url}' is not an https:// page"));
        }
        let day = text(&source["checked"]);
        if day.len() != 10 || NaiveDate::parse_from_str(day, "%Y-%m-%d").is_err() {
            return Some(format!("'{url}' has no check date (YYYY-MM-DD)"));
        }
    }
    None
}

/// The count of course cards with a source, and one line per card without one.
fn check_sources(areas: &[Value], cards: &[Value]) -> (Vec<String>, bool) {
    let course = cards
        .iter()
        .flat_map(|deck| rows(&deck["cards"]))
        .filter(|card| {
            let tags = rows(&card["tags"]);
            areas.iter().any(|area| tags.contains(&area["card_tag"]))
        })
        .collect::<Vec<_>>();
    let bad = course
        .iter()
        .filter_map(|card| {
            source_problem(card).map(|why| format!("card {}: {why}", text(&card["id"])))
        })
        .collect::<Vec<_>>();
    let good = course.len() - bad.len();
    let ok = bad.is_empty();
    let mut lines = vec![format!("card sources: {good} of {}", course.len())];
    lines.extend(bad);
    (lines, ok)
}

/// One line per platform topic with its count of graded items: exercises with tests and drills
/// with a rubric (`drills` holds only those). False when a topic has none.
fn check_platform(
    topics: &[Value],
    exercises: &[Value],
    drills: &[Value],
) -> Result<(Vec<String>, bool), String> {
    let mut lines = Vec::new();
    let mut ok = true;
    for id in PLATFORM {
        let mut graded = HashSet::new();
        for topic in topics.iter().filter(|topic| text(&topic["id"]) == id) {
            for item in rows(&topic["graded"]) {
                let exercise = exercises
                    .iter()
                    .any(|e| e["id"] == *item && !rows(&e["tests"]).is_empty());
                let drill = drills.iter().any(|d| d["id"] == *item);
                if text(item).is_empty() || !(exercise || drill) {
                    return Err(format!(
                        "areas.yaml: {id}: '{}' is no exercise with tests and no drill with a rubric",
                        text(item)
                    ));
                }
                graded.insert(text(item));
            }
        }
        ok &= !graded.is_empty();
        lines.push(format!(
            "topic {id}: graded items {}{}",
            graded.len(),
            if graded.is_empty() { " · missing" } else { "" }
        ));
    }
    Ok((lines, ok))
}

/// A rubric grades an answer only when each criterion has an id and a text.
fn has_criteria(rubric: &Value) -> bool {
    let criteria = rows(&rubric["criteria"]);
    !criteria.is_empty()
        && criteria
            .iter()
            .all(|c| !text(&c["id"]).trim().is_empty() && !text(&c["text"]).trim().is_empty())
}

struct Report {
    lines: Vec<String>,
    ready: usize,
    /// Every check outside the areas passes too.
    ok: bool,
}

/// One line per area, then the platform topics and the card sources.
fn report(root: &Path) -> Result<Report, String> {
    let course = root.join(COURSE);
    let file = read(&course.join("areas.yaml"))?;
    let guides = read(&course.join("guides.yaml"))?;
    let drills = read(&root.join("knowledge/topics.yaml"))?;
    let exercises = folder(&root.join("knowledge/exercises"))?;
    let cards = folder(&root.join("knowledge/cards"))?;
    let concepts = read(&course.join("concepts.yaml"))?;
    let areas = rows(&file["areas"]);
    if areas.len() != AREAS {
        return Err(format!(
            "areas.yaml: {} areas, expected {AREAS}",
            areas.len()
        ));
    }
    check_links(&guides, areas, &exercises)?;
    let rubrics = folder(&root.join("knowledge/rubrics"))?;
    let graded_drills = rows(&drills["items"])
        .iter()
        .filter(|drill| {
            rubrics
                .iter()
                .any(|r| r["id"] == drill["rubric"] && has_criteria(r))
        })
        .cloned()
        .collect::<Vec<_>>();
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
        // Only a drill with a rubric can be graded, so only that one counts.
        let drill_count = rows(&area["drills"])
            .iter()
            .filter(|id| graded_drills.iter().any(|drill| drill["id"] == **id))
            .count();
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
    let (platform, graded) =
        check_platform(rows(&file["platform_topics"]), &exercises, &graded_drills)?;
    let (sources, sourced) = check_sources(areas, &cards);
    lines.extend(platform.into_iter().chain(sources));
    Ok(Report {
        lines,
        ready,
        ok: graded && sourced,
    })
}

/// Exit 0: all areas ready, every platform topic graded and every card sourced; 1: not yet; 2: a file is missing or wrong.
pub fn command(root: &Path) -> ExitCode {
    match report(root) {
        Ok(Report { lines, ready, ok }) => {
            for line in lines {
                println!("{line}");
            }
            println!("ready: {ready} of {AREAS} areas");
            ExitCode::from(u8::from(ready < AREAS || !ok))
        }
        Err(error) => {
            eprintln!("ai-coverage: {error}");
            ExitCode::from(2)
        }
    }
}
