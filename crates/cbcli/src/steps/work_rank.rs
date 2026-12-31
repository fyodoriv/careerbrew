//! Read-only selection for the plan caller. All queues live for one invocation.
use super::Ctx;
use crate::{args::Parsed, Outcome};
use careerbrew_projects::project_priority;
use chrono::{Datelike, NaiveDate};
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
    worker: Option<&'a str>,
    emergency: Option<&'static str>,
    rebuild: bool,
    /// A confirmed start already used this task's weekly slot.
    started: bool,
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
        let mut result = json!({"project":self.project, "number":self.number,
            "kind":if self.goal {"goal"} else {"upkeep"}, "reason":reason});
        if let Some(worker) = self.worker {
            result["worker"] = json!(worker);
        }
        result
    }
}

fn nonempty(value: &Value) -> bool {
    value.as_str().is_some_and(|s| !s.trim().is_empty())
}

fn eligible(task: &Value) -> Result<bool, &'static str> {
    // A malformed availability flag is not evidence that a task is free.
    let mut free = true;
    if let Some(labels) = task.get("labels") {
        for label in labels.as_array().ok_or("labels")? {
            let name = label
                .as_str()
                .or_else(|| label["name"].as_str())
                .ok_or("labels")?;
            free &= !name.eq_ignore_ascii_case("blocked");
        }
    }
    for key in ["assigned", "blocked", "open_pr", "assignees", "state"] {
        let Some(value) = task.get(key) else { continue };
        let available = match key {
            "assignees" => value.as_array().map(Vec::is_empty),
            "state" => value.as_str().and_then(|state| {
                if state.eq_ignore_ascii_case("open") {
                    Some(true)
                } else if state.eq_ignore_ascii_case("closed") {
                    Some(false)
                } else {
                    None
                }
            }),
            _ => value.as_bool().map(|taken| !taken),
        };
        free &= available.ok_or(key)?;
    }
    Ok(free)
}

/// Ordinary starts this ISO week. Previews never add to it.
#[derive(Clone, Copy)]
struct Week {
    goal: usize,
    upkeep: usize,
}

impl Week {
    /// At most one upkeep start in each five ordinary starts, a part batch too.
    fn upkeep_allowed(self) -> bool {
        self.upkeep < (self.goal + self.upkeep + 1).div_ceil(5)
    }
}

/// `week` is `None` when the record cannot be read: no ordinary upkeep then.
fn select(
    mut queue: Vec<Candidate<'_>>,
    limit: usize,
    ranked: bool,
    mut week: Option<Week>,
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
    // A started task keeps the slot it already used.
    let (started, ordinary): (Vec<_>, Vec<_>) = queue[first..].iter().partition(|t| t.started);
    let room = limit - picked.len();
    picked.extend(started.iter().take(room).map(|t| t.decision(true)));
    let mut goals = ordinary.iter().filter(|t| t.goal).peekable();
    let mut upkeep = ordinary.iter().filter(|t| !t.goal).peekable();
    let notice =
        (goals.peek().is_none() && !started.iter().any(|t| t.goal) && picked.len() < limit)
            .then_some("Goal queue empty. Unused goal slots stay open.");
    while picked.len() < limit {
        let allowed = week.is_some_and(Week::upkeep_allowed) && upkeep.peek().is_some();
        let turn = week.is_some_and(|w| w.goal >= 4 * (w.upkeep + 1));
        let task = if allowed && (turn || goals.peek().is_none()) {
            upkeep.next()
        } else {
            goals.next()
        };
        let Some(task) = task else { break };
        if let Some(week) = week.as_mut() {
            if task.goal {
                week.goal += 1;
            } else {
                week.upkeep += 1;
            }
        }
        picked.push(task.decision(true));
    }
    (picked, notice)
}

pub(super) const FILE: &str = "work/ranking.yaml";
const PRIORITY_HELP: &str = "settings.yaml: set project_priority to a list of project names or [] to exclude all. Using caller order.";
const RANK_HELP: &str = "work/ranking.yaml: write projects as a mapping of project names to kind and goal. Using caller order.";

pub(super) fn read_config(ctx: &Ctx, file: &str) -> Option<Value> {
    let vault = careerbrew_vault::transfer::Context::from_env().ok()?;
    let saved = vault
        .store()
        .read_yaml(
            &ctx.root.join(file),
            careerbrew_vault::canon::Canon::Null,
            false,
        )
        .ok()?;
    Some(careerbrew_setup::value::from_canon(&saved))
}

pub(super) fn membership(ctx: &Ctx) -> Result<Vec<Value>, &'static str> {
    let mut settings = read_config(ctx, "settings.yaml").ok_or(
        "settings.yaml could not be read. Run careerbrew data show settings.yaml --keys. Using caller order."
    )?;
    if settings.is_null() {
        settings = json!({});
    }
    careerbrew_setup::team_settings::under_saved(&ctx.root, &mut settings).map_err(|_|
        "The plugin settings for settings.yaml could not be read. Run careerbrew plugin verify and careerbrew config show. Using caller order."
    )?;
    let raw = &settings["project_priority"];
    match raw {
        Value::Array(names) if names.iter().all(nonempty) => {}
        Value::String(s) if !s.trim().is_empty() => {}
        _ => return Err(PRIORITY_HELP),
    }
    let entries = project_priority::entries_from(raw);
    entries
        .iter()
        .all(|p| nonempty(&p["name"]))
        .then_some(entries)
        .ok_or(PRIORITY_HELP)
}

pub(super) fn ranking(ctx: &Ctx) -> Result<Value, &'static str> {
    let config = read_config(ctx, FILE).ok_or(
        "work/ranking.yaml could not be read. Run careerbrew data show work/ranking.yaml --keys. Using caller order."
    )?;
    if !config.is_null() && !config.is_object() {
        return Err(RANK_HELP);
    }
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

/// One encrypted row per confirmed start, keyed `project#number`.
const STARTS: &str = "work/allowance.yaml";
const BAD_STARTS: &str =
    "Check work/allowance.yaml with careerbrew data show work/allowance.yaml --keys before retrying.";
/// The plan's own issues in careerbrew. Their work is the rebuild (#3158).
const REBUILD_ISSUES: std::ops::RangeInclusive<u64> = 3158..=3171;

fn date(value: &Value) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(value.as_str()?, "%Y-%m-%d").ok()
}

/// A damaged row fails the whole read: a lost start would free a slot twice.
fn starts(ctx: &Ctx) -> Result<serde_json::Map<String, Value>, &'static str> {
    let saved = read_config(ctx, STARTS).ok_or(BAD_STARTS)?;
    if saved.is_null() && !ctx.root.join(STARTS).exists() {
        return Ok(Default::default());
    }
    let rows = saved.as_object().ok_or(BAD_STARTS)?;
    rows.values()
        .all(|row| {
            matches!(row["kind"].as_str(), Some("goal" | "upkeep"))
                && date(&row["started"]).is_some()
                && row["emergency"].is_boolean()
                && row["rebuild"].is_boolean()
                && row.get("finished").is_none_or(|day| date(day).is_some())
        })
        .then(|| rows.clone())
        .ok_or(BAD_STARTS)
}

fn week(rows: &serde_json::Map<String, Value>, today: NaiveDate) -> Week {
    let mut week = Week { goal: 0, upkeep: 0 };
    for row in rows.values() {
        if row["emergency"] == true
            || date(&row["started"]).is_none_or(|day| day.iso_week() != today.iso_week())
        {
            continue;
        }
        if row["kind"] == "goal" {
            week.goal += 1;
        } else {
            week.upkeep += 1;
        }
    }
    week
}

/// Goal share of the tasks finished in the window, with and without the rebuild.
/// `None` when nothing was ever recorded, so an unused feature stays quiet.
pub(super) fn goal_share(
    ctx: &Ctx,
    since: NaiveDate,
    today: NaiveDate,
) -> Option<Result<(f64, f64), &'static str>> {
    if !ctx.root.join(STARTS).exists() {
        return None;
    }
    let share = || -> Result<(f64, f64), &'static str> {
        let mut all = (0_u32, 0_u32);
        let mut other = (0_u32, 0_u32);
        for row in starts(ctx)?.values() {
            if date(&row["finished"]).is_none_or(|day| !(since..=today).contains(&day)) {
                continue;
            }
            let goal = u32::from(row["kind"] == "goal");
            all = (all.0 + goal, all.1 + 1);
            if row["rebuild"] == false {
                other = (other.0 + goal, other.1 + 1);
            }
        }
        if other.1 < 10 {
            return Err("fewer than 10 finished tasks outside the rebuild in this window");
        }
        let percent = |(goal, all): (u32, u32)| f64::from(goal) * 100.0 / f64::from(all);
        Ok((percent(all), percent(other)))
    };
    Some(share())
}

/// `project#number` as given to `--started` and `--finished`.
fn task_key(value: &str) -> Result<(&str, u64), String> {
    value
        .rsplit_once('#')
        .and_then(|(name, number)| Some((name, number.parse().ok().filter(|n| *n > 0)?)))
        .filter(|(name, _)| !name.trim().is_empty())
        .ok_or_else(|| "name the task as PROJECT#NUMBER".into())
}

fn change_starts(
    ctx: &Ctx,
    change: impl FnOnce(&mut serde_json::Map<String, Value>) -> Result<Value, String>,
) -> Result<Value, String> {
    let path = ctx.root.join(STARTS);
    let bad = || BAD_STARTS.to_owned();
    std::fs::create_dir_all(ctx.root.join("work")).map_err(|_| bad())?;
    careerbrew_vault::lock::with_lock(&path, || -> Result<Value, String> {
        let mut rows = starts(ctx)?;
        let before = rows.clone();
        let report = change(&mut rows)?;
        if rows != before {
            let vault = careerbrew_vault::transfer::Context::from_env().map_err(|_| bad())?;
            vault
                .store()
                .write_yaml(
                    &path,
                    &careerbrew_setup::value::to_canon(&Value::Object(rows)),
                )
                .map_err(|_| bad())?;
        }
        Ok(report)
    })
    .map_err(|_| bad())?
}

fn receipt(key: &str, row: &Value, recorded: bool) -> Value {
    json!({"task":key,"kind":row["kind"],"started":row["started"],
        "finished":row["finished"],"recorded":recorded})
}

fn finish(ctx: &Ctx, task: &str) -> Result<Value, String> {
    let (name, number) = task_key(task)?;
    let key = format!("{name}#{number}");
    let today = careerbrew_teacher::today(&ctx.root);
    // An owner correction made after the start decides the kind.
    let labels = super::work_label::for_rank(ctx, &mut Vec::new());
    let label = &labels[name][number.to_string()];
    let owner = match ranking(ctx) {
        Ok(config) if label["owner"] == true => Some(
            if super::work_label::linked(label, &config["projects"][name]) {
                "goal"
            } else {
                "upkeep"
            },
        ),
        _ => None,
    };
    change_starts(ctx, |rows| {
        let row = rows
            .get_mut(&key)
            .ok_or("this task has no confirmed start. Nothing recorded.")?;
        let new = row.get("finished").is_none();
        if new {
            row["finished"] = json!(today.to_string());
            if let Some(kind) = owner {
                row["kind"] = json!(kind);
            }
        }
        Ok(receipt(&key, row, new))
    })
}

fn rebuild(project: &str, number: u64, task: &Value) -> bool {
    task["rebuild"] == true
        || (project == "careerbrew" && REBUILD_ISSUES.contains(&number))
        || task["labels"].as_array().is_some_and(|labels| {
            labels
                .iter()
                .any(|label| label == "work-revamp" || label["name"] == "work-revamp")
        })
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

pub(super) fn snapshot(ctx: &Ctx, path: Option<&str>) -> Result<Vec<Value>, String> {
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
    // A receipt retry accepts the original arguments, even if the caller
    // already removed the snapshot. Only a new start reads the file.
    let path = args.text("tasks");
    let limit = args.int("limit").unwrap_or(5);
    let confirmed = match (args.text("started"), args.text("finished")) {
        (Some(_), Some(_)) => return Err("use --started or --finished, not both".into()),
        (_, Some(task)) => return finish(ctx, task),
        (task, _) => task.map(task_key).transpose()?,
    };
    // A retry spends nothing and needs no task snapshot.
    if let Some((name, number)) = confirmed {
        let key = format!("{name}#{number}");
        if let Some(row) = starts(ctx)?.get(&key) {
            return Ok(receipt(&key, row, false));
        }
    }
    let limit = usize::try_from(limit)
        .ok()
        .filter(|n| *n > 0)
        .ok_or("set --limit to a positive integer")?;
    let batches = snapshot(ctx, path)?;
    let mut warnings = Vec::new();
    let projects = membership(ctx)
        .map_err(|message| warnings.push(message.to_owned()))
        .ok();
    if confirmed.is_some() && projects.is_none() {
        return Err("project_priority could not be read. No start recorded.".into());
    }
    if projects.as_ref().is_some_and(Vec::is_empty) {
        if confirmed.is_some() {
            return Err("project_priority is empty. No start recorded.".into());
        }
        return Ok(json!({
            "tasks": [], "warnings": [], "failed_projects": [],
            "notice": "project_priority is empty: every project is excluded"
        }));
    }
    let settings = ranking(ctx);
    if let Err(message) = &settings {
        warnings.push(message.to_string());
    }
    let repair = (!warnings.is_empty()).then(|| warnings.join(" "));
    let labels = if projects.is_some() {
        super::work_label::for_rank(ctx, &mut warnings)
    } else {
        Value::Null
    };
    let record = starts(ctx);
    if let Err(message) = &record {
        warnings.push(format!("No ordinary upkeep until repaired. {message}"));
    }
    let config = settings.unwrap_or_default();
    check_names(&config, projects.as_deref(), &mut warnings);
    let ranked = repair.is_none() && config["enabled"] != false;
    // A goal project needs a successful batch, even if its task list is empty.
    let mut unread: BTreeSet<_> = projects
        .iter()
        .flatten()
        .filter_map(|entry| entry["name"].as_str())
        .filter(|name| config["projects"][*name]["kind"] == "goal")
        .collect();
    let mut incomplete = None;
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
        let goal = config["projects"][name]["kind"] == "goal";
        let Some(tasks) = batch["tasks"]
            .as_array()
            .filter(|_| batch["error"].is_null() || batch["error"] == false)
        else {
            failed.push(name);
            if goal {
                incomplete.get_or_insert_with(|| {
                    format!("Project {name} could not be read. Please read it again.")
                });
            }
            warnings.push(format!(
                "{name}: retry the project read and supply a tasks array"
            ));
            continue;
        };
        unread.remove(name);
        for (row, task) in tasks.iter().enumerate() {
            let location = format!("{name} task {}", row + 1);
            let Some(number) = task["number"].as_u64().filter(|n| *n > 0) else {
                if goal {
                    incomplete.get_or_insert_with(|| {
                        format!(
                            "{location} could not be read. Correct its number and read it again."
                        )
                    });
                }
                warnings.push(format!("{location}: supply a positive integer number"));
                continue;
            };
            let receipt = record
                .as_ref()
                .ok()
                .and_then(|rows| rows.get(&format!("{name}#{number}")));
            if receipt.is_some_and(|row| row.get("finished").is_some()) {
                continue;
            }
            let label = &labels[name][number.to_string()];
            let availability = eligible(task);
            if let Err(key) = availability {
                warnings.push(format!(
                    "{name} task #{number}: invalid {key}. Check availability before retrying."
                ));
                if goal {
                    incomplete.get_or_insert_with(||format!("{name} task #{number} could not be read. Check {key} and read it again."));
                }
            }
            if availability != Ok(true) {
                unavailable.insert((name, number));
                continue;
            }
            let position = *positions.entry((name, number)).or_insert_with(|| {
                queue.push(Candidate {
                    project: name,
                    rank,
                    number,
                    goal: false,
                    worker: label["worker"].as_str(),
                    emergency: None,
                    rebuild: false,
                    started: receipt.is_some(),
                });
                queue.len() - 1
            });
            let candidate = &mut queue[position];
            candidate.rebuild |= rebuild(name, number, task);
            candidate.goal |= goal
                && if label.is_null() {
                    nonempty(&task["goal_link"])
                } else {
                    super::work_label::linked(label, &config["projects"][name])
                };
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
    let today = careerbrew_teacher::today(&ctx.root);
    if let Some((name, number)) = confirmed {
        let task = queue
            .iter()
            .find(|t| t.project == name && t.number == number)
            .ok_or("this task is not available in the snapshot. No start recorded.")?;
        let key = format!("{name}#{number}");
        return change_starts(ctx, |rows| {
            let new = !rows.contains_key(&key);
            if new
                && ranked
                && !task.goal
                && task.emergency.is_none()
                && !week(rows, today).upkeep_allowed()
            {
                return Err(
                    "The weekly upkeep place is taken. Rank again before starting another worker."
                        .into(),
                );
            }
            let row = rows.entry(key.clone()).or_insert_with(|| {
                json!({"kind":if task.goal {"goal"} else {"upkeep"},
                    "emergency":task.emergency.is_some(),"rebuild":task.rebuild,
                    "started":today.to_string()})
            });
            Ok(receipt(&key, row, new))
        });
    }
    let week = record.ok().map(|rows| week(&rows, today));
    let (tasks, empty) = select(queue, limit, ranked, week);
    let notice = match (repair, empty) {
        (Some(message), _) => Some(message),
        (_, Some(_)) if incomplete.is_some() => incomplete,
        (_, Some(_)) if !unread.is_empty() => unread.first().map(|name|
            format!("Project {name} was missing from the input. Please read it again.")),
        _ if tasks.is_empty() && !warnings.is_empty() =>
            Some("Check warnings before retrying the plan.".to_owned()),
        (_, Some(_)) if config.is_null() => Some(
            "Only upkeep is configured. Run careerbrew data edit work/ranking.yaml to add project goals.".to_owned()
        ),
        (_, None) => None,
        (_, Some(message)) => Some(message.to_owned()),
    };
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
