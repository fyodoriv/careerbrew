//! Read-only selection for the plan caller. All queues live for one invocation.
use super::Ctx;
use crate::{args::Parsed, Outcome};
use careerbrew_projects::project_priority;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

pub const COMMANDS: &[&str] = &["work.rank"];
pub const STEP: super::Step = super::Step {
    id: "work-rank",
    commands: COMMANDS,
    run,
};

struct Candidate<'a> {
    project: &'a str,
    rank: usize,
    number: u64,
    goal: bool,
    emergency: Option<&'static str>,
}

impl Candidate<'_> {
    fn decision(&self, ranked: bool) -> Value {
        let reason = if !ranked {
            "caller order"
        } else if let Some(reason) = self.emergency {
            reason
        } else if self.goal {
            "linked to the project goal"
        } else {
            "upkeep slot: no active goal link"
        };
        json!({"project":self.project, "number":self.number,
            "kind":if self.goal {"goal"} else {"upkeep"}, "reason":reason})
    }
}

fn nonempty(value: &Value) -> bool {
    value.as_str().is_some_and(|s| !s.trim().is_empty())
}

fn eligible(task: &Value) -> bool {
    // A malformed availability flag is not evidence that a task is free.
    ["assigned", "blocked", "open_pr"]
        .iter()
        .all(|key| task.get(*key).is_none_or(|v| v == false))
        && task
            .get("assignees")
            .is_none_or(|a| a.as_array().is_some_and(Vec::is_empty))
        && task
            .get("state")
            .is_none_or(|s| s.as_str().is_some_and(|s| s.eq_ignore_ascii_case("open")))
}

fn select(
    mut queue: Vec<Candidate<'_>>,
    limit: usize,
    ranked: bool,
) -> (Vec<Value>, Option<&'static str>) {
    if !ranked {
        return (
            queue
                .iter()
                .take(limit)
                .map(|task| task.decision(false))
                .collect(),
            None,
        );
    }
    // Stable within each project. Emergency slots do not consume a regular turn.
    queue.sort_by_key(|task| (task.emergency.is_none(), task.rank));
    let first = queue.partition_point(|task| task.emergency.is_some());
    let mut picked: Vec<_> = queue[..first]
        .iter()
        .take(limit)
        .map(|t| t.decision(true))
        .collect();
    let ordinary = &queue[first..];
    let mut goals = ordinary.iter().filter(|t| t.goal).peekable();
    let remaining = limit - picked.len();
    let mut upkeep = ordinary
        .iter()
        .filter(|t| !t.goal)
        .take((remaining / 5).max(1));
    let notice = (goals.peek().is_none() && picked.len() < limit)
        .then_some("Goal queue empty. Unused goal slots stay open.");
    // A short batch still allows one upkeep task. Goal work can fill unused upkeep slots.
    while picked.len() < limit {
        let before = picked.len();
        picked.extend(
            goals
                .by_ref()
                .take(4.min(limit - before))
                .map(|t| t.decision(true)),
        );
        if picked.len() < limit {
            if let Some(task) = upkeep.next() {
                picked.push(task.decision(true));
            }
        }
        if picked.len() == before {
            break;
        }
    }
    (picked, notice)
}

pub(super) const FILE: &str = "work/ranking.yaml";
const PRIORITY_HELP: &str = "settings.yaml: set project_priority to a list of project names or [] to exclude all. Using caller order.";
const RANK_HELP: &str = "work/ranking.yaml: write projects as a mapping of project names to kind and goal. Using caller order.";

fn membership(ctx: &Ctx) -> Option<Vec<Value>> {
    let saved = super::rust14::read_yaml(&ctx.root, "settings.yaml")?;
    let mut settings = careerbrew_setup::value::from_canon(&saved);
    careerbrew_setup::team_settings::under_saved(&ctx.root, &mut settings).ok()?;
    let raw = &settings["project_priority"];
    match raw {
        Value::Array(names) if names.iter().all(nonempty) => {}
        Value::String(s) if !s.trim().is_empty() => {}
        _ => return None,
    }
    let entries = project_priority::entries_from(raw);
    entries
        .iter()
        .all(|p| nonempty(&p["name"]))
        .then_some(entries)
}

fn ranking(ctx: &Ctx) -> Result<Value, &'static str> {
    let saved = super::rust14::read_yaml(&ctx.root, FILE).ok_or(RANK_HELP)?;
    let config = careerbrew_setup::value::from_canon(&saved);
    if config.get("enabled").is_some_and(|v| !v.is_boolean()) {
        return Err("work/ranking.yaml: set enabled to true or false. Using caller order.");
    }
    if let Some(projects) = config.get("projects") {
        for project in projects.as_object().ok_or(RANK_HELP)?.values() {
            match project["kind"].as_str() {
                Some("goal") if !nonempty(&project["goal"]) => return Err(
                    "work/ranking.yaml: write a nonempty goal for each goal project. Using caller order."
                ),
                Some("goal" | "upkeep") => {}
                _ => return Err("work/ranking.yaml: set each project kind to goal or upkeep. Using caller order."),
            }
        }
    }
    Ok(config)
}

fn check_names(config: &Value, projects: Option<&[Value]>, warnings: &mut Vec<String>) {
    if let Some(fields) = config.as_object() {
        for key in fields.keys() {
            if !matches!(key.as_str(), "enabled" | "projects") {
                warnings.push(format!(
                    "{FILE}: unknown key {key:?}. Use projects for goal metadata or enabled for the switch."
                ));
            }
        }
    }
    if let (Some(entries), Some(metadata)) = (projects, config["projects"].as_object()) {
        for name in metadata.keys() {
            if !entries.iter().any(|entry| entry["name"] == name.as_str()) {
                warnings.push(format!(
                    "{FILE}: project {name:?} does not match project_priority. Check spelling and case."
                ));
            }
        }
    }
}

fn snapshot(ctx: &Ctx, path: Option<&str>) -> Result<Vec<Value>, String> {
    let Some(path) = path.filter(|p| *p != "-") else {
        let stdin = super::stdin_text()
            .filter(|s| !s.trim().is_empty())
            .ok_or("pipe task JSON on stdin or use --tasks FILE")?;
        return serde_json::from_str(&stdin).map_err(|_| {
            "stdin: supply a JSON array of project batches or use --tasks FILE".into()
        });
    };
    let path = std::path::Path::new(path);
    let problem = |hint: &str| {
        let Some((terms, _)) = ctx.scan_terms() else {
            return format!("--tasks FILE: {hint}");
        };
        let safe = careerbrew_policy::outputs::redact(&path.to_string_lossy(), &terms);
        let file = std::path::Path::new(&safe).file_name().unwrap_or_default();
        format!("--tasks {file:?}: {hint}")
    };
    let input = careerbrew_vault::transfer::Context::from_env()
        .ok()
        .and_then(|ctx| ctx.store().read_text_nofollow(path, false).ok())
        .ok_or_else(|| problem("choose a readable regular file or pipe JSON on stdin"))?;
    serde_json::from_str(&input).map_err(|_| problem("write a JSON array of project batches"))
}

fn flag(task: &Value, key: &str, location: &str, warnings: &mut Vec<String>) -> bool {
    match task.get(key) {
        None => false,
        Some(Value::Bool(value)) => *value,
        Some(value) => {
            warnings.push(format!(
                "{location}: write {key} as true or false without quotes"
            ));
            value == "true"
        }
    }
}

fn plan(ctx: &Ctx, args: &Parsed) -> Result<Value, String> {
    let limit = usize::try_from(args.int("limit").unwrap_or(5))
        .ok()
        .filter(|n| *n > 0)
        .ok_or("set --limit to a positive integer")?;
    let batches = snapshot(ctx, args.text("tasks"))?;
    let projects = membership(ctx);
    if projects.as_ref().is_some_and(Vec::is_empty) {
        return Ok(json!({
            "tasks": [], "warnings": [], "failed_projects": [],
            "notice": "project_priority is empty: every project is excluded"
        }));
    }
    let settings = ranking(ctx);
    let mut warnings = Vec::new();
    if projects.is_none() {
        warnings.push(PRIORITY_HELP.to_owned());
    }
    if let Err(message) = &settings {
        warnings.push(message.to_string());
    }
    let repair = (!warnings.is_empty()).then(|| warnings.join(" "));
    let config = settings.unwrap_or_default();
    check_names(&config, projects.as_deref(), &mut warnings);
    let ranked = repair.is_none() && config["enabled"] != false;
    let mut queue: Vec<Candidate<'_>> = Vec::new();
    let mut failed = Vec::new();
    let mut positions = BTreeMap::new();
    let mut unavailable = BTreeSet::new();
    for (index, batch) in batches.iter().enumerate() {
        let Some(name) = batch["project"].as_str().filter(|s| !s.trim().is_empty()) else {
            warnings.push(format!("batch {}: supply a project name", index + 1));
            continue;
        };
        let rank = if let Some(entries) = &projects {
            let Some(rank) = entries.iter().position(|p| p["name"] == name) else {
                warnings.push(format!("batch {}: {name:?} is not listed in project_priority. Check spelling and case.",index+1));
                continue;
            };
            rank
        } else {
            index
        };
        let Some(tasks) = batch["tasks"]
            .as_array()
            .filter(|_| batch["error"].is_null() || batch["error"] == false)
        else {
            failed.push(name);
            warnings.push(format!(
                "{name}: retry the project read and supply a tasks array"
            ));
            continue;
        };
        let goal = config["projects"][name]["kind"] == "goal";
        for (row, task) in tasks.iter().enumerate() {
            let location = format!("{name} task {}", row + 1);
            let Some(number) = task["number"].as_u64().filter(|n| *n > 0) else {
                warnings.push(format!("{location}: supply a positive integer number"));
                continue;
            };
            if !eligible(task) {
                unavailable.insert((name, number));
                continue;
            }
            let position = *positions.entry((name, number)).or_insert_with(|| {
                queue.push(Candidate {
                    project: name,
                    rank,
                    number,
                    goal: false,
                    emergency: None,
                });
                queue.len() - 1
            });
            let candidate = &mut queue[position];
            candidate.goal |= goal && nonempty(&task["goal_link"]);
            for (key, reason) in [
                ("broken_main", "broken main"),
                ("security", "security fix"),
                ("urgent", "urgent owner request"),
            ] {
                if flag(task, key, &location, &mut warnings) {
                    candidate.emergency.get_or_insert(reason);
                }
            }
        }
    }
    // A second copy must never undo a block or a failed project read.
    queue.retain(|t| !failed.contains(&t.project) && !unavailable.contains(&(t.project, t.number)));
    let (tasks, empty) = select(queue, limit, ranked);
    let notice = repair.as_deref().or_else(|| {
        if tasks.is_empty() && !warnings.is_empty() {
            Some("Check warnings before retrying the plan.")
        } else {
            empty
        }
    });
    Ok(json!({"tasks":tasks,"notice":notice,"failed_projects":failed,"warnings":warnings}))
}

pub fn run(name: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    if name != "work.rank" {
        return None;
    }
    let compact = args.flag("json");
    let (stdout, stderr, code) = match plan(ctx, args) {
        Ok(report) if compact => (format!("{report}\n"), String::new(), 0),
        Ok(report) => (format!("{report:#}\n"), String::new(), 0),
        Err(message) => (String::new(), format!("work rank: {message}\n"), 2),
    };
    Some(Outcome {
        stdout,
        stderr,
        code,
        emit_event: true,
    })
}
