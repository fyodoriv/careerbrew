//! Read-only selection for the plan caller. All queues live for one invocation.
use super::Ctx;
use crate::{args::Parsed, Outcome};
use careerbrew_projects::project_priority;
use serde_json::{json, Value};
use std::collections::BTreeSet;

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
            "ranking off: caller order"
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

fn emergency(task: &Value) -> Option<&'static str> {
    [
        ("broken_main", "broken main"),
        ("security", "security fix"),
        ("urgent", "urgent owner request"),
    ]
    .into_iter()
    .find_map(|(flag, reason)| (task[flag] == true).then_some(reason))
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

fn plan(ctx: &Ctx, args: &Parsed) -> Result<Value, &'static str> {
    let limit = usize::try_from(args.int("limit").unwrap_or(5))
        .ok()
        .filter(|n| *n > 0)
        .ok_or("use a positive limit")?;
    let projects =
        project_priority::entries(&ctx.root).map_err(|_| "cannot read project priorities")?;
    let config = super::rust14::read_yaml(&ctx.root, "work/ranking.yaml")
        .ok_or("cannot read work/ranking.yaml")?;
    let config = careerbrew_setup::value::from_canon(&config);
    let ranked = match config.get("enabled") {
        None => true,
        Some(value) => value.as_bool().ok_or("enabled must be true or false")?,
    };
    let input = match args.text("tasks") {
        None | Some("-") => super::stdin_text(),
        Some(path) => careerbrew_vault::transfer::Context::from_env()
            .ok()
            .and_then(|ctx| {
                ctx.store()
                    .read_text_nofollow(std::path::Path::new(path), false)
                    .ok()
            }),
    }
    .ok_or("cannot read task input")?;
    let batches: Vec<Value> =
        serde_json::from_str(&input).map_err(|_| "expected a JSON array of project batches")?;
    let mut queue = Vec::new();
    let mut failed = Vec::new();
    let mut seen = BTreeSet::new();
    let mut unavailable = BTreeSet::new();
    for batch in &batches {
        let name = batch["project"].as_str().ok_or("missing project name")?;
        let Some(rank) = projects.iter().position(|p| p["name"] == name) else {
            continue;
        };
        let Some(tasks) = batch["tasks"]
            .as_array()
            .filter(|_| batch["error"].is_null())
        else {
            failed.push(name);
            continue;
        };
        let meta = &config["projects"][name];
        let goal = meta["kind"] == "goal" && nonempty(&meta["goal"]);
        for task in tasks {
            let Some(number) = task["number"].as_u64().filter(|n| *n > 0) else {
                if !failed.contains(&name) {
                    failed.push(name);
                }
                continue;
            };
            if !eligible(task) {
                unavailable.insert((name, number));
            } else if seen.insert((name, number)) {
                queue.push(Candidate {
                    project: name,
                    rank,
                    number,
                    goal: goal && nonempty(&task["goal_link"]),
                    emergency: emergency(task),
                });
            }
        }
    }
    // A second copy must never undo a block or a failed project read.
    queue.retain(|t| !failed.contains(&t.project) && !unavailable.contains(&(t.project, t.number)));
    let (tasks, notice) = select(queue, limit, ranked);
    Ok(json!({"tasks":tasks, "notice":notice, "failed_projects":failed}))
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
